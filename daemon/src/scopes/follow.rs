//! Following a command the PreToolUse hook reported into its lease's scope.

use std::time::Duration;

use allot_core::binding::REBIND_WINDOW_MS;
use allot_shared::types::{Holder, JobProfile, LeaseId, LeaseIsolation};

use crate::{
    scopes::{ScopeError, host::ProcInfo, is_protected_name},
    state::AppState,
};

/// Starts the scope of lease `id`, granted at `granted_at_ms`, if it has none and moves the
/// command `holder` is about to start into it, in the background. Called before the bind
/// request answers, so the holder's children are noted before the hook exits and Claude Code
/// starts the command's shell. Does nothing when scopes are off in the config or unavailable
/// on this machine.
pub(crate) fn follow_command(
    state: &AppState,
    id: LeaseId,
    granted_at_ms: i64,
    holder: &Holder,
    profile: JobProfile,
) {
    let config = state.settings().config.linux.clone();
    // Every way out below leaves this command outside the lease's scope, where its memory is
    // not seen, even if the lease has a scope for an earlier one.
    if !config.scopes {
        state.memory.doubt(id);
        return;
    }
    let Some(mut watch) = state.scopes.watch(id, holder.pid) else {
        return;
    };
    let state = state.clone();
    tokio::spawn(async move {
        let scoped = async {
            let isolation = state
                .scopes
                .ensure(id, granted_at_ms, &profile, &config)
                .await?;
            record(&state, id, isolation).await;
            Ok::<(), ScopeError>(())
        };
        let window = Duration::from_millis(u64::try_from(REBIND_WINDOW_MS).unwrap_or_default());
        let (scoped, shell) = tokio::join!(scoped, state.scopes.find_shell(&mut watch, window));
        if let Err(error) = scoped {
            tracing::warn!(
                lease = id.0,
                "no scope, following the process tree: {error}"
            );
            state.memory.doubt(id);
            return;
        }
        let Some(shell) = shell else {
            tracing::info!(lease = id.0, "no command shell appeared for the scope");
            state.memory.doubt(id);
            return;
        };
        let holders = state.holder_pids();
        let protected =
            |pid: u32, info: &ProcInfo| holders.contains(&pid) || is_protected_name(&info.comm);
        match state.scopes.settle(id, shell, &protected).await {
            Ok(moved) => tracing::info!(lease = id.0, pid = shell, moved, "command scoped"),
            Err(error) => {
                tracing::warn!(
                    lease = id.0,
                    pid = shell,
                    "scoping the command failed: {error}"
                );
                state.memory.doubt(id);
            }
        }
    });
}

/// Shows the lease as isolated in its cgroup, unless it ended meanwhile.
async fn record(state: &AppState, id: LeaseId, isolation: LeaseIsolation) {
    let mut ledger = state.ledger.lock().await;
    // A lease that ended meanwhile is left alone; the next sample releases its scope.
    let _ = ledger.set_isolation(id, isolation);
}

#[cfg(test)]
mod tests {
    use std::{sync::Arc, time::Instant};

    use allot_core::memory::LeaseReading;
    use allot_shared::{
        config::Config,
        types::{Lease, LeaseState, SessionKey},
    };
    use tempfile::TempDir;

    use super::*;
    use crate::{
        db::{open_pool, repo, test_support::sample_draft},
        scopes::{Scopes, fake::Fake},
        state::{Service, Shared},
        updates::UpdateOptions,
    };

    const HOLDER: u32 = 100;
    const SHELL: u32 = 200;

    /// A lease's command followed on a fake machine, where `refuse` says what the user manager
    /// turns down, and whether the lease's peak still reads complete once the command was
    /// handled.
    async fn follows(refuse: impl FnOnce(&Fake)) -> bool {
        let fake = Fake::new();
        fake.add(HOLDER, 1, "claude", 90);
        refuse(&fake);
        let dir = TempDir::new().unwrap();
        let pool = open_pool(&dir.path().join("allot.db")).unwrap();
        let lease = {
            let mut conn = pool.get().unwrap();
            let lease = repo::insert_lease(&mut conn, &sample_draft("s1", 0)).unwrap();
            Lease {
                state: LeaseState::Active,
                ..lease
            }
        };
        let service = Service {
            config_path: None,
            listening_port: 0,
            stop_file: None,
            token_file: None,
            updates: UpdateOptions::inert(dir.path()),
        };
        let scopes = Scopes::with(
            Arc::new(fake.clone()),
            Arc::new(fake.clone()),
            "test".into(),
        );
        let state = Arc::new(Shared::new(
            Config::default(),
            "token".into(),
            pool,
            scopes,
            service,
        ));
        let holder = Holder {
            session: SessionKey("s1".into()),
            pid: HOLDER,
            pid_start_time: 1,
        };

        follow_command(&state, lease.id, 0, &holder, lease.profile);
        // The command's shell starts once the hook has reported it.
        fake.add(SHELL, HOLDER, "zsh", SHELL);

        let reading = LeaseReading {
            current_mb: 500,
            peak_mb: 500,
            incomplete: false,
            members: None,
        };
        let leases = std::slice::from_ref(&lease);
        let deadline = Instant::now() + Duration::from_millis(1_000);
        loop {
            state
                .memory
                .sample(leases, &[], vec![(lease.id, reading.clone())]);
            let complete = state.memory.get(lease.id).unwrap().complete;
            if !complete || Instant::now() >= deadline {
                return complete;
            }
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
    }

    #[tokio::test]
    async fn test_follow_command_leaves_the_peak_complete_when_the_command_moves() {
        assert!(follows(|_| {}).await);
    }

    #[tokio::test]
    async fn test_follow_command_leaves_the_peak_incomplete_without_a_scope_or_a_move() {
        assert!(!follows(|fake| fake.machine().fail_start = true).await);
        assert!(!follows(|fake| fake.machine().fail_attach = true).await);
    }
}
