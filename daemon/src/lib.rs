//! The allot daemon: system sampling, the lease ledger, their persistence, and the
//! HTTP API that serves them, with a D-Bus interface for the GNOME extension on Linux.

mod answers;
mod automatic;
#[cfg(target_os = "linux")]
pub mod bus;
pub mod db;
mod error;
pub mod logfile;
mod maintenance;
mod memory;
mod routes;
mod sampling;
pub mod scopes;
mod settings;
pub mod startup;
mod state;
mod ui;
mod updates;

use std::{future::Future, path::PathBuf, sync::Arc, time::Duration};

use allot_shared::{
    api::LeaseQuery,
    config::Config,
    types::{LeaseId, LeaseState},
};
use tokio::{net::TcpListener, sync::watch};

use crate::{
    db::{DbPool, repo},
    state::{Service, Shared, now_ms},
};
pub use crate::{
    maintenance::Maintenance,
    sampling::SamplerFactory,
    scopes::Scopes,
    updates::{LaunchError, UpdateOptions, UpdateRun},
};

/// What the daemon needs to serve, prepared by `main` or by a test.
pub struct DaemonOptions {
    /// The loaded configuration.
    pub config: Config,
    /// The bearer token clients must send.
    pub token: String,
    /// The file `token` came from. A request with another token reads it again, so a token
    /// file replaced while allotd runs holds the token from then on; `None` keeps `token`.
    pub token_file: Option<PathBuf>,
    /// The opened, migrated database.
    pub pool: DbPool,
    /// Builds the sampler on the sampling thread.
    pub sampler: SamplerFactory,
    /// Time between samples; one second in production, since the rolling windows count
    /// samples.
    pub sample_interval: Duration,
    /// Config reloading and pruning.
    pub maintenance: Maintenance,
    /// Cgroup scopes for Linux leases; [`Scopes::disabled`] follows process trees only.
    pub scopes: Scopes,
    /// Where a panel's Stop service writes the stop record; `None` refuses such a stop.
    pub stop_file: Option<PathBuf>,
    /// The daily check for a newer release and the update a panel starts;
    /// [`UpdateOptions::inert`] reaches no network and starts nothing.
    pub updates: UpdateOptions,
    /// The bus the GNOME extension's interface is offered on.
    #[cfg(target_os = "linux")]
    pub bus: bus::PanelBus,
}

/// Serves the API on `listener` until `shutdown` resolves or a client calls
/// `POST /shutdown`.
///
/// Leases left queued or active by a previous run are tracked again first, in their order;
/// the first sample then expires those whose holder is gone.
///
/// # Errors
///
/// Fails when the database cannot be read, the sampling thread cannot start, or the server
/// stops with an I/O error.
pub async fn serve(
    listener: TcpListener,
    options: DaemonOptions,
    shutdown: impl Future<Output = ()> + Send + 'static,
) -> anyhow::Result<()> {
    let service = Service {
        config_path: options.maintenance.config_path.clone(),
        listening_port: listener.local_addr()?.port(),
        stop_file: options.stop_file,
        token_file: options.token_file,
        updates: options.updates,
    };
    let state = Arc::new(Shared::new(
        options.config,
        options.token,
        options.pool,
        options.scopes,
        service,
    ));
    restore_leftovers(&state).await?;
    adopt_scopes(&state).await;
    let (tracking, tracked) = watch::channel(sampling::Tracked::initial(&state));
    let samples = sampling::spawn_sampler(options.sampler, options.sample_interval, tracked)?;
    let sampling = tokio::spawn(sampling::run(state.clone(), samples, tracking));
    let upkeep = tokio::spawn(maintenance::run(state.clone(), options.maintenance));
    let updating = tokio::spawn(updates::run(state.clone()));

    let mut requested = state.shutdown.subscribe();
    let stopping = state.clone();
    let stop = async move {
        tokio::select! {
            () = shutdown => {}
            _ = requested.wait_for(|stop| *stop) => {}
        }
        // Open acquire waits answer once this is set; graceful shutdown would otherwise wait
        // them out, for up to their full timeout.
        stopping.shutdown.send_replace(true);
    };

    // Beside the HTTP API rather than before it: a slow session bus must not keep the bound
    // port from answering.
    #[cfg(target_os = "linux")]
    let offering = tokio::spawn(bus::offer(state.clone(), options.bus));

    tracing::info!("listening on {}", listener.local_addr()?);
    let served = axum::serve(listener, routes::router(state))
        .with_graceful_shutdown(stop)
        .await;
    #[cfg(target_os = "linux")]
    {
        // An offer still connecting is dropped; a finished one closes and waits for its calls.
        offering.abort();
        if let Ok(Some(offered)) = offering.await {
            offered.close().await;
        }
    }
    sampling.abort();
    upkeep.abort();
    updating.abort();
    tracing::info!("stopped");
    Ok(served?)
}

/// Takes back the scopes a previous run started for the leases still active, so their
/// commands stay isolated, and releases the rest.
async fn adopt_scopes(state: &Shared) {
    let mut ledger = state.ledger.lock().await;
    let active: Vec<(LeaseId, i64)> = ledger
        .leases()
        .iter()
        .filter(|lease| lease.state == LeaseState::Active)
        .map(|lease| {
            let granted_at_ms = lease.granted_at_ms.unwrap_or(lease.requested_at_ms);
            (lease.id, granted_at_ms)
        })
        .collect();
    for (id, isolation) in state.scopes.adopt(&active).await {
        tracing::info!(lease = id.0, "took back the lease's scope");
        // The lease was just restored as active, so it is tracked.
        let _ = ledger.set_isolation(id, isolation);
    }
}

/// Puts the leases a previous run left queued or active back into the ledger, oldest first,
/// with their holders registered so their usage is attributed again.
async fn restore_leftovers(state: &Shared) -> anyhow::Result<()> {
    let leftovers = state
        .with_db(|conn| {
            let mut leftovers = Vec::new();
            for leftover_state in [LeaseState::Queued, LeaseState::Active] {
                let query = LeaseQuery {
                    session: None,
                    state: Some(leftover_state),
                };
                leftovers.extend(repo::list_leases(conn, &query)?);
            }
            leftovers.sort_by_key(|lease| lease.id);
            Ok(leftovers)
        })
        .await?;
    if leftovers.is_empty() {
        return Ok(());
    }

    let now = now_ms();
    let mut ledger = state.ledger.lock().await;
    let mut deadlines = Vec::with_capacity(leftovers.len());
    for lease in leftovers {
        state.register(lease.holder.clone());
        let restored = ledger.restore(lease, now)?;
        // What it held before this run is unknown, so its peak can never be complete.
        if restored.state == LeaseState::Active {
            state.memory.doubt(restored.id);
        }
        deadlines.push((restored.id, restored.expires_at_ms));
    }
    let count = deadlines.len();
    state
        .with_db(move |conn| {
            for (id, expires_at_ms) in deadlines {
                repo::restore_lease(conn, id, expires_at_ms, now)?;
            }
            Ok(())
        })
        .await?;
    tracing::info!("restored {count} lease(s) left over from the previous run");
    Ok(())
}

#[cfg(test)]
mod tests {
    use allot_core::memory::LeaseReading;
    use allot_shared::config::Config;
    use tempfile::TempDir;

    use super::*;
    use crate::db::test_support::sample_draft;

    #[tokio::test]
    async fn test_restored_lease_never_reads_a_complete_peak() {
        let dir = TempDir::new().unwrap();
        let pool = db::open_pool(&dir.path().join("allot.db")).unwrap();
        let id = {
            let mut conn = pool.get().unwrap();
            let lease = repo::insert_lease(&mut conn, &sample_draft("s1", 0)).unwrap();
            repo::transition_lease(&mut conn, lease.id, LeaseState::Active, 10, "granted").unwrap();
            lease.id
        };
        let service = Service {
            config_path: None,
            listening_port: 0,
            stop_file: None,
            token_file: None,
            updates: UpdateOptions::inert(dir.path()),
        };
        let state = Shared::new(
            Config::default(),
            "token".into(),
            pool,
            Scopes::disabled(),
            service,
        );

        restore_leftovers(&state).await.unwrap();

        // Even a reading that missed nothing since the restart cannot complete the peak.
        let reading = LeaseReading {
            current_mb: 500,
            peak_mb: 500,
            incomplete: false,
            members: None,
        };
        let ledger = state.ledger.lock().await;
        state
            .memory
            .sample(ledger.leases(), &[], vec![(id, reading)]);
        let memory = state.memory.get(id).unwrap();
        assert!(!memory.complete, "{memory:?}");
    }
}
