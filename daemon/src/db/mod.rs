//! SQLite persistence for leases, their audit trail, and job history.

mod models;
pub mod repo;
#[rustfmt::skip]
mod schema;
#[cfg(test)]
pub(crate) mod test_support;

use std::{fs, path::Path};

use anyhow::{Context, anyhow};
use diesel::{
    Connection, QueryResult,
    connection::SimpleConnection,
    r2d2::{ConnectionManager, CustomizeConnection, HandleError, LoggingErrorHandler, Pool},
    sqlite::SqliteConnection,
};
use diesel_migrations::{EmbeddedMigrations, MigrationHarness, embed_migrations};

const MIGRATIONS: EmbeddedMigrations = embed_migrations!("migrations");

// SQLite allows one writer at a time, so more connections only add lock contention.
const MAX_CONNECTIONS: u32 = 4;
const BUSY_TIMEOUT_MS: u32 = 5_000;

/// Pool of connections to the daemon's database.
pub type DbPool = Pool<ConnectionManager<SqliteConnection>>;

/// Opens the database at `path`, creating the file and its directory when missing, and
/// applies every pending migration.
///
/// # Errors
///
/// Returns an error when the directory cannot be created, the path is not UTF-8, the pool
/// cannot connect, or a migration fails.
pub fn open_pool(path: &Path) -> anyhow::Result<DbPool> {
    open_pool_with(path, Box::new(LoggingErrorHandler))
}

/// [`open_pool`], with the pool's connection errors going to `errors`.
fn open_pool_with(
    path: &Path,
    errors: Box<dyn HandleError<diesel::r2d2::Error>>,
) -> anyhow::Result<DbPool> {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent)
            .with_context(|| format!("creating database directory {}", parent.display()))?;
    }
    let url = path.to_str().context("database path is not valid UTF-8")?;
    // WAL is stored in the file, and switching a new file to it fails at once, without the
    // busy timeout, while another connection has it open. One connection switches it before
    // the pool opens all of its connections together.
    let mut first = SqliteConnection::establish(url)
        .with_context(|| format!("opening database {}", path.display()))?;
    configure(&mut first).with_context(|| format!("configuring database {}", path.display()))?;
    drop(first);
    let pool = Pool::builder()
        .max_size(MAX_CONNECTIONS)
        .error_handler(errors)
        .connection_customizer(Box::new(ConnectionSetup))
        .build(ConnectionManager::new(url))
        .with_context(|| format!("opening database {}", path.display()))?;
    let mut conn = pool.get()?;
    run_migrations(&mut conn)?;
    drop(conn);
    Ok(pool)
}

/// Applies every migration the database has not seen yet.
///
/// # Errors
///
/// Returns an error when a migration fails; that migration's changes are rolled back.
pub fn run_migrations(conn: &mut SqliteConnection) -> anyhow::Result<()> {
    conn.run_pending_migrations(MIGRATIONS)
        .map_err(|error| anyhow!(error))?;
    Ok(())
}

/// Sets the pragmas every connection needs.
///
/// WAL lets readers continue while another pooled connection writes, and `synchronous =
/// NORMAL` is crash-safe under WAL. SQLite leaves foreign keys off per connection unless
/// asked, which would silently skip the cascades the migrations declare. The busy timeout
/// comes first, so the other pragmas wait for a connection that holds the file's lock.
pub(crate) fn configure(conn: &mut SqliteConnection) -> QueryResult<()> {
    conn.batch_execute(&format!(
        "PRAGMA busy_timeout = {BUSY_TIMEOUT_MS}; PRAGMA journal_mode = WAL; \
         PRAGMA synchronous = NORMAL; PRAGMA foreign_keys = ON;"
    ))
}

#[derive(Debug)]
struct ConnectionSetup;

impl CustomizeConnection<SqliteConnection, diesel::r2d2::Error> for ConnectionSetup {
    fn on_acquire(&self, conn: &mut SqliteConnection) -> Result<(), diesel::r2d2::Error> {
        configure(conn).map_err(diesel::r2d2::Error::QueryError)
    }
}

#[cfg(test)]
mod tests {
    use std::sync::{
        Arc,
        atomic::{AtomicUsize, Ordering},
    };

    use diesel::{
        QueryableByName, RunQueryDsl, sql_query,
        sql_types::{BigInt, Nullable, Text},
    };
    use tempfile::TempDir;

    use allot_shared::{
        types::{
            AutomaticCall, BoundProcess, EndCause, LeaseBinding, LeaseId, LeaseResize, LeaseState,
            ResizeCause, ResizeHold, SessionKey,
        },
        ui::NoticeKind,
    };

    use super::*;
    use crate::db::{
        repo::{self, LeaseDraft},
        test_support::sample_draft,
    };

    const TABLES: [&str; 7] = [
        "job_runs",
        "lease_bindings",
        "lease_events",
        "lease_resizes",
        "leases",
        "meta",
        "notices",
    ];
    // End causes, lease bindings, and the meta table.
    const V0_2_MIGRATIONS: usize = 3;
    // Migrations after v0.2's, reverted first to reach the schema before it.
    const LATER_MIGRATIONS: usize = 12;

    #[derive(QueryableByName)]
    struct TableName {
        #[diesel(sql_type = Text)]
        name: String,
    }

    #[derive(QueryableByName)]
    struct JournalMode {
        #[diesel(sql_type = Text)]
        journal_mode: String,
    }

    #[derive(QueryableByName)]
    struct ForeignKeys {
        #[diesel(sql_type = BigInt)]
        foreign_keys: i64,
    }

    fn table_names(conn: &mut SqliteConnection) -> Vec<String> {
        sql_query(
            "SELECT name FROM sqlite_master WHERE type = 'table' \
             AND name NOT LIKE 'sqlite_%' AND name != '__diesel_schema_migrations' ORDER BY name",
        )
        .load::<TableName>(conn)
        .unwrap()
        .into_iter()
        .map(|row| row.name)
        .collect()
    }

    #[test]
    fn test_open_pool_missing_directory_creates_database_with_every_table() {
        let dir = TempDir::new().unwrap();
        let path = dir.path().join("nested").join("allot.db");
        let pool = open_pool(&path).unwrap();
        assert!(path.is_file());
        assert_eq!(table_names(&mut pool.get().unwrap()), TABLES);
    }

    /// Counts the pool's connection errors.
    #[derive(Debug)]
    struct CountedErrors(Arc<AtomicUsize>);

    impl HandleError<diesel::r2d2::Error> for CountedErrors {
        fn handle_error(&self, _error: diesel::r2d2::Error) {
            self.0.fetch_add(1, Ordering::SeqCst);
        }
    }

    #[test]
    fn test_open_pool_fresh_database_opens_every_connection_without_lock_errors() {
        // The race between the pool's first connections only shows up now and then.
        for _ in 0..20 {
            let dir = TempDir::new().unwrap();
            let errors = Arc::new(AtomicUsize::new(0));
            let path = dir.path().join("allot.db");
            open_pool_with(&path, Box::new(CountedErrors(errors.clone()))).unwrap();
            assert_eq!(errors.load(Ordering::SeqCst), 0);
        }
    }

    #[test]
    fn test_migrations_revert_and_rerun_cleanly() {
        let dir = TempDir::new().unwrap();
        let pool = open_pool(&dir.path().join("allot.db")).unwrap();
        let mut conn = pool.get().unwrap();
        conn.revert_all_migrations(MIGRATIONS).unwrap();
        assert!(table_names(&mut conn).is_empty());
        run_migrations(&mut conn).unwrap();
        assert_eq!(table_names(&mut conn), TABLES);
    }

    #[test]
    fn test_open_pool_connections_use_wal_and_foreign_keys() {
        let dir = TempDir::new().unwrap();
        let pool = open_pool(&dir.path().join("allot.db")).unwrap();
        let mut conn = pool.get().unwrap();
        let mode = sql_query("PRAGMA journal_mode").get_result::<JournalMode>(&mut conn);
        assert_eq!(mode.unwrap().journal_mode, "wal");
        let keys = sql_query("PRAGMA foreign_keys").get_result::<ForeignKeys>(&mut conn);
        assert_eq!(keys.unwrap().foreign_keys, 1);
    }

    #[test]
    fn test_open_pool_existing_database_keeps_stored_leases() {
        let dir = TempDir::new().unwrap();
        let path = dir.path().join("allot.db");
        let pool = open_pool(&path).unwrap();
        let lease = repo::insert_lease(&mut pool.get().unwrap(), &sample_draft("s1", 1_000));
        let lease = lease.unwrap();
        drop(pool);

        let reopened = open_pool(&path).unwrap();
        let stored = repo::get_lease(&mut reopened.get().unwrap(), lease.id).unwrap();
        assert_eq!(stored, Some(lease));
    }

    #[test]
    fn test_v0_2_migrations_fill_in_causes_sessions_and_the_first_session() {
        let dir = TempDir::new().unwrap();
        let pool = open_pool(&dir.path().join("allot.db")).unwrap();
        let mut conn = pool.get().unwrap();
        for _ in 0..LATER_MIGRATIONS + V0_2_MIGRATIONS {
            conn.revert_last_migration(MIGRATIONS).unwrap();
        }
        sql_query(
            "INSERT INTO leases (id, session_id, holder_pid, holder_pid_start_time, kind, state, \
             class, cores, ram_mb, gpu_pct, vram_mb, est_secs, label, requested_at_ms, \
             granted_at_ms, ended_at_ms, expires_at_ms) VALUES \
             (1, 's1', 1, 1, 'normal', 'released', NULL, 1, 1, 0, 0, 1, 'a', 4000, 4100, 4200, 9), \
             (2, 's2', 1, 1, 'normal', 'expired', NULL, 1, 1, 0, 0, 1, 'b', 5000, NULL, 5100, 9), \
             (3, 's3', 1, 1, 'normal', 'active', NULL, 1, 1, 0, 0, 1, 'c', 6000, 6100, NULL, 9)",
        )
        .execute(&mut conn)
        .unwrap();
        sql_query(
            "INSERT INTO job_runs (lease_id, fingerprint, command, cwd, declared_cores, \
             declared_ram_mb, declared_gpu_pct, declared_vram_mb, declared_est_secs, peak_cores, \
             avg_cores, peak_ram_mb, avg_ram_mb, peak_gpu_pct, avg_gpu_pct, peak_vram_mb, \
             avg_vram_mb, started_at_ms, ended_at_ms) VALUES \
             (1, 'f', 'a', '', 1, 1, 0, 0, 1, 1, 1, 1, 1, 0, 0, 0, 0, 4100, 4200), \
             (NULL, 'g', 'old', '', 1, 1, 0, 0, 1, 1, 1, 1, 1, 0, 0, 0, 0, 3000, 3500)",
        )
        .execute(&mut conn)
        .unwrap();
        run_migrations(&mut conn).unwrap();

        let causes: Vec<Option<EndCause>> = [1, 2, 3]
            .into_iter()
            .map(|id| {
                repo::get_lease(&mut conn, LeaseId(id))
                    .unwrap()
                    .unwrap()
                    .end_cause
            })
            .collect();
        assert_eq!(
            causes,
            [Some(EndCause::Released), Some(EndCause::Expired), None]
        );
        let runs: Vec<(Option<SessionKey>, Option<EndCause>)> =
            repo::latest_job_runs(&mut conn, 10)
                .unwrap()
                .into_iter()
                .map(|run| (run.session, run.end_cause))
                .collect();
        assert_eq!(
            runs,
            [
                (Some(SessionKey("s1".into())), Some(EndCause::Released)),
                (None, Some(EndCause::Released)),
            ]
        );
        assert_eq!(repo::first_session_at_ms(&mut conn).unwrap(), Some(3_000));
    }

    #[test]
    fn test_ram_sizing_migration_leaves_older_leases_and_resizes_without_ram_values() {
        let dir = TempDir::new().unwrap();
        let pool = open_pool(&dir.path().join("allot.db")).unwrap();
        let mut conn = pool.get().unwrap();
        // The automatic agent and call columns, the asked RAM columns, the lease peak column, then
        // the RAM columns.
        for _ in 0..5 {
            conn.revert_last_migration(MIGRATIONS).unwrap();
        }
        sql_query(
            "INSERT INTO leases (id, session_id, holder_pid, holder_pid_start_time, kind, state, \
             cores, ram_mb, gpu_pct, vram_mb, est_secs, label, requested_at_ms, granted_at_ms, \
             expires_at_ms, asked_cores, min_cores) VALUES \
             (1, 's1', 1, 1, 'normal', 'active', 2, 1024, 0, 0, 1, 'a', 1000, 1100, 9000, 4, 2)",
        )
        .execute(&mut conn)
        .unwrap();
        sql_query(
            "INSERT INTO lease_resizes (lease_id, at_ms, from_cores, to_cores, cause) \
             VALUES (1, 2000, 4, 2, 'measured_below')",
        )
        .execute(&mut conn)
        .unwrap();
        run_migrations(&mut conn).unwrap();

        let lease = repo::get_lease(&mut conn, LeaseId(1)).unwrap().unwrap();
        assert_eq!((lease.profile.ram_mb, lease.min_ram_mb), (1_024, None));
        assert_eq!(lease.asked_ram_mb, None);
        assert_eq!(lease.asked_profile().ram_mb, 1_024);
        let resize = lease.resizes[0];
        assert_eq!((resize.from_cores, resize.to_cores), (4.0, 2.0));
        assert_eq!(
            (resize.from_ram_mb, resize.to_ram_mb, resize.measured_ram_mb),
            (None, None, None)
        );
    }

    #[test]
    fn test_automatic_call_migration_leaves_older_leases_explicit() {
        let dir = TempDir::new().unwrap();
        let pool = open_pool(&dir.path().join("allot.db")).unwrap();
        let mut conn = pool.get().unwrap();
        for _ in 0..2 {
            conn.revert_last_migration(MIGRATIONS).unwrap();
        }
        sql_query(
            "INSERT INTO leases (id, session_id, holder_pid, holder_pid_start_time, kind, state, \
             cores, ram_mb, gpu_pct, vram_mb, est_secs, label, requested_at_ms, granted_at_ms, \
             expires_at_ms) VALUES \
             (1, 's1', 1, 1, 'normal', 'active', 2, 1024, 0, 0, 1, 'a', 1000, 1100, 9000)",
        )
        .execute(&mut conn)
        .unwrap();
        run_migrations(&mut conn).unwrap();

        let lease = repo::get_lease(&mut conn, LeaseId(1)).unwrap().unwrap();
        assert_eq!(lease.automatic, None);
    }

    #[test]
    fn test_automatic_call_is_stored_and_a_revert_and_rerun_forgets_it() {
        let dir = TempDir::new().unwrap();
        let pool = open_pool(&dir.path().join("allot.db")).unwrap();
        let mut conn = pool.get().unwrap();
        let draft = LeaseDraft {
            automatic: Some(AutomaticCall::new("toolu_a")),
            ..sample_draft("s1", 1_000)
        };
        let id = repo::insert_lease(&mut conn, &draft).unwrap().id;
        let explicit = repo::insert_lease(&mut conn, &sample_draft("s1", 2_000))
            .unwrap()
            .id;
        let call = repo::get_lease(&mut conn, id).unwrap().unwrap().automatic;
        assert_eq!(call, Some(AutomaticCall::new("toolu_a")));
        let plain = repo::get_lease(&mut conn, explicit).unwrap().unwrap();
        assert_eq!(plain.automatic, None);

        for _ in 0..2 {
            conn.revert_last_migration(MIGRATIONS).unwrap();
        }
        run_migrations(&mut conn).unwrap();
        let after = repo::get_lease(&mut conn, id).unwrap().unwrap();
        assert_eq!(after.automatic, None);
        assert_eq!(after.label, "cargo build --release");
    }

    #[test]
    fn test_automatic_call_task_without_a_call_is_refused_on_read() {
        let dir = TempDir::new().unwrap();
        let pool = open_pool(&dir.path().join("allot.db")).unwrap();
        let mut conn = pool.get().unwrap();
        let id = repo::insert_lease(&mut conn, &sample_draft("s1", 1_000))
            .unwrap()
            .id;
        sql_query("UPDATE leases SET auto_task_id = 'task_1'")
            .execute(&mut conn)
            .unwrap();
        let error = repo::get_lease(&mut conn, id).unwrap_err();
        assert!(format!("{error:#}").contains("auto_task_id"), "{error:#}");

        sql_query("UPDATE leases SET auto_tool_use_id = 'toolu_a'")
            .execute(&mut conn)
            .unwrap();
        let call = repo::get_lease(&mut conn, id).unwrap().unwrap().automatic;
        assert_eq!(
            call,
            Some(AutomaticCall {
                tool_use_id: "toolu_a".into(),
                background_task_id: Some("task_1".into()),
                agent_id: None,
            })
        );
    }

    #[test]
    fn test_automatic_agent_is_stored_and_a_revert_keeps_the_call() {
        let dir = TempDir::new().unwrap();
        let pool = open_pool(&dir.path().join("allot.db")).unwrap();
        let mut conn = pool.get().unwrap();
        let call = AutomaticCall {
            agent_id: Some("agent_1".into()),
            ..AutomaticCall::new("toolu_a")
        };
        let draft = LeaseDraft {
            automatic: Some(call.clone()),
            ..sample_draft("s1", 1_000)
        };
        let id = repo::insert_lease(&mut conn, &draft).unwrap().id;
        let stored = repo::get_lease(&mut conn, id).unwrap().unwrap().automatic;
        assert_eq!(stored, Some(call));

        conn.revert_last_migration(MIGRATIONS).unwrap();
        run_migrations(&mut conn).unwrap();
        let after = repo::get_lease(&mut conn, id).unwrap().unwrap().automatic;
        assert_eq!(after, Some(AutomaticCall::new("toolu_a")));
    }

    #[test]
    fn test_automatic_agent_without_a_call_is_refused_on_read() {
        let dir = TempDir::new().unwrap();
        let pool = open_pool(&dir.path().join("allot.db")).unwrap();
        let mut conn = pool.get().unwrap();
        let id = repo::insert_lease(&mut conn, &sample_draft("s1", 1_000))
            .unwrap()
            .id;
        sql_query("UPDATE leases SET auto_agent_id = 'agent_1'")
            .execute(&mut conn)
            .unwrap();
        let error = repo::get_lease(&mut conn, id).unwrap_err();
        assert!(format!("{error:#}").contains("auto_agent_id"), "{error:#}");
    }

    #[test]
    fn test_binding_list_migration_keeps_each_stored_binding() {
        let dir = TempDir::new().unwrap();
        let pool = open_pool(&dir.path().join("allot.db")).unwrap();
        let mut conn = pool.get().unwrap();
        // The automatic agent and call, asked RAM, lease peak and RAM columns, the hold column, the
        // resize table, the notices table, the guard column, then the binding table.
        for _ in 0..10 {
            conn.revert_last_migration(MIGRATIONS).unwrap();
        }
        sql_query(
            "INSERT INTO leases (id, session_id, holder_pid, holder_pid_start_time, kind, state,              class, cores, ram_mb, gpu_pct, vram_mb, est_secs, label, requested_at_ms,              granted_at_ms, expires_at_ms, bind_tool_use_id, bound_at_ms, bound_pid,              bound_pid_start_time) VALUES              (1, 's1', 1, 1, 'normal', 'active', NULL, 1, 1, 0, 0, 1, 'a', 4000, 4100, 9,               'toolu_a', 4200, 30112, 1793000013),              (2, 's1', 1, 1, 'normal', 'active', NULL, 1, 1, 0, 0, 1, 'b', 5000, 5100, 9,               'toolu_b', 5200, NULL, NULL),              (3, 's1', 1, 1, 'normal', 'active', NULL, 1, 1, 0, 0, 1, 'c', 6000, 6100, 9,               NULL, NULL, NULL, NULL)",
        )
        .execute(&mut conn)
        .unwrap();
        run_migrations(&mut conn).unwrap();

        let mut bindings = |id| {
            repo::get_lease(&mut conn, LeaseId(id))
                .unwrap()
                .unwrap()
                .bindings
        };
        assert_eq!(
            bindings(1),
            [LeaseBinding {
                tool_use_id: "toolu_a".into(),
                bound_at_ms: 4_200,
                root: Some(BoundProcess {
                    pid: 30_112,
                    start_time: 1_793_000_013,
                }),
                guard: false,
                ended: false,
            }]
        );
        assert_eq!(
            bindings(2),
            [LeaseBinding {
                tool_use_id: "toolu_b".into(),
                bound_at_ms: 5_200,
                root: None,
                guard: false,
                ended: false,
            }]
        );
        assert!(bindings(3).is_empty());
    }

    #[test]
    fn test_guard_migration_reverted_drops_guard_bindings_only() {
        let dir = TempDir::new().unwrap();
        let pool = open_pool(&dir.path().join("allot.db")).unwrap();
        let mut conn = pool.get().unwrap();
        let id = repo::insert_lease(&mut conn, &sample_draft("s1", 1_000))
            .unwrap()
            .id;
        let call = LeaseBinding {
            tool_use_id: "toolu_a".into(),
            bound_at_ms: 4_200,
            root: None,
            guard: false,
            ended: false,
        };
        let guard = LeaseBinding::guard(
            BoundProcess {
                pid: 30_200,
                start_time: 1_793_000_014,
            },
            4_300,
        );
        repo::set_bindings(&mut conn, id, &[call.clone(), guard]).unwrap();
        // The automatic agent and call, asked RAM, lease peak and RAM columns, the hold column, the
        // resize table, the notices table, then the guard column.
        for _ in 0..9 {
            conn.revert_last_migration(MIGRATIONS).unwrap();
        }
        run_migrations(&mut conn).unwrap();
        let bindings = repo::get_lease(&mut conn, id).unwrap().unwrap().bindings;
        assert_eq!(bindings, [call]);
    }

    #[derive(QueryableByName)]
    struct Notified {
        #[diesel(sql_type = BigInt)]
        id: i64,
        #[diesel(sql_type = Nullable<BigInt>)]
        notified_at_ms: Option<i64>,
    }

    #[test]
    fn test_notices_migration_moves_kill_and_removal_deliveries_both_ways() {
        let dir = TempDir::new().unwrap();
        let pool = open_pool(&dir.path().join("allot.db")).unwrap();
        let mut conn = pool.get().unwrap();
        // The automatic agent and call, asked RAM, lease peak and RAM columns, the hold column, the
        // resize table, then the notices table.
        for _ in 0..8 {
            conn.revert_last_migration(MIGRATIONS).unwrap();
        }
        sql_query(
            "INSERT INTO leases (id, session_id, holder_pid, holder_pid_start_time, kind, state, \
             class, cores, ram_mb, gpu_pct, vram_mb, est_secs, label, requested_at_ms, \
             granted_at_ms, ended_at_ms, expires_at_ms, end_cause, notified_at_ms) VALUES \
             (1, 's1', 1, 1, 'normal', 'expired', NULL, 1, 1, 0, 0, 1, 'a', 4000, 4100, 4200, 9, \
              'killed', 4300), \
             (2, 's1', 1, 1, 'normal', 'expired', NULL, 1, 1, 0, 0, 1, 'b', 5000, NULL, 5100, 9, \
              'removed', NULL), \
             (3, 's2', 1, 1, 'normal', 'released', NULL, 1, 1, 0, 0, 1, 'c', 6000, 6100, 6200, 9, \
              'released', NULL)",
        )
        .execute(&mut conn)
        .unwrap();
        run_migrations(&mut conn).unwrap();

        let session = SessionKey("s1".into());
        let pending = repo::undelivered_notices(&mut conn, &session).unwrap();
        assert_eq!(pending.len(), 1);
        assert_eq!(
            (
                pending[0].lease_id,
                pending[0].cause,
                pending[0].ended_at_ms
            ),
            (LeaseId(2), EndCause::Removed, 5_100)
        );
        let recent = repo::recent_session_notices(&mut conn, 10).unwrap();
        assert_eq!(recent.len(), 2);
        assert_eq!(recent[1].delivered_at_ms, Some(4_300));
        repo::mark_notice_delivered(&mut conn, LeaseId(2), 7_000).unwrap();

        for _ in 0..8 {
            conn.revert_last_migration(MIGRATIONS).unwrap();
        }
        let notified = sql_query("SELECT id, notified_at_ms FROM leases ORDER BY id")
            .load::<Notified>(&mut conn)
            .unwrap()
            .into_iter()
            .map(|row| (row.id, row.notified_at_ms))
            .collect::<Vec<_>>();
        assert_eq!(notified, [(1, Some(4_300)), (2, Some(7_000)), (3, None)]);
    }

    #[derive(QueryableByName)]
    struct NoticeKindRow {
        #[diesel(sql_type = Text)]
        kind: String,
    }

    #[test]
    fn test_resize_migration_reverted_drops_resizes_and_resized_notices_only() {
        let dir = TempDir::new().unwrap();
        let pool = open_pool(&dir.path().join("allot.db")).unwrap();
        let mut conn = pool.get().unwrap();
        let id = repo::insert_lease(&mut conn, &sample_draft("s1", 1_000))
            .unwrap()
            .id;
        repo::transition_lease(&mut conn, id, LeaseState::Active, 2_000, "granted").unwrap();
        let resize = LeaseResize {
            at_ms: 320_000,
            from_cores: 8.0,
            to_cores: 3.5,
            cause: ResizeCause::MeasuredBelow,
            measured_cores: Some(2.8),
            from_ram_mb: None,
            to_ram_mb: None,
            measured_ram_mb: None,
        };
        repo::resize_lease(&mut conn, id, &resize).unwrap();
        repo::end_lease(&mut conn, id, EndCause::Killed, 400_000, "killed").unwrap();

        // The automatic agent and call, asked RAM, lease peak and RAM columns, the hold column,
        // then the resize table.
        for _ in 0..7 {
            conn.revert_last_migration(MIGRATIONS).unwrap();
        }
        let kinds: Vec<String> = sql_query("SELECT kind FROM notices ORDER BY id")
            .load::<NoticeKindRow>(&mut conn)
            .unwrap()
            .into_iter()
            .map(|row| row.kind)
            .collect();
        assert_eq!(kinds, ["killed"]);
        assert!(!table_names(&mut conn).contains(&"lease_resizes".to_owned()));

        run_migrations(&mut conn).unwrap();
        let lease = repo::get_lease(&mut conn, id).unwrap().unwrap();
        assert_eq!(lease.profile.cores, 3.5);
        assert!(lease.resizes.is_empty());
        let notices = repo::recent_session_notices(&mut conn, 10).unwrap();
        assert_eq!(notices.len(), 1);
        assert_eq!(notices[0].kind, NoticeKind::Killed);
        assert_eq!(notices[0].resize, None);
    }

    #[test]
    fn test_hold_migration_reverted_drops_the_hold_and_keeps_the_lease() {
        let dir = TempDir::new().unwrap();
        let pool = open_pool(&dir.path().join("allot.db")).unwrap();
        let mut conn = pool.get().unwrap();
        let id = repo::insert_lease(&mut conn, &sample_draft("s1", 1_000))
            .unwrap()
            .id;
        repo::transition_lease(&mut conn, id, LeaseState::Active, 2_000, "granted").unwrap();
        repo::answer_resize(&mut conn, id, None, ResizeHold::Held, 3_000, false).unwrap();

        // The automatic agent and call, asked RAM, lease peak and RAM columns, then the hold
        // column.
        for _ in 0..6 {
            conn.revert_last_migration(MIGRATIONS).unwrap();
        }
        run_migrations(&mut conn).unwrap();

        let lease = repo::get_lease(&mut conn, id).unwrap().unwrap();
        assert_eq!((lease.state, lease.resize_hold), (LeaseState::Active, None));
    }
}
