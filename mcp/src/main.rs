//! `allot-mcp`: the stdio MCP server one Claude session talks to. It acts for its parent
//! `claude`, keeps the leases it acquires alive, and releases them when stdin closes.
//! Diagnostics go to stderr; stdout carries the protocol.

mod daemon;
mod held;
mod identity;
mod params;
mod server;
mod summary;
#[cfg(test)]
mod test_support;

use std::sync::Arc;

use allot_client::Client;
use allot_shared::{config::Config, paths::Paths};
use clap::Parser;
use rmcp::{ServiceExt, transport::stdio};

use crate::{
    held::{HeldLeases, heartbeat_loop, release_all},
    server::AllotServer,
};

/// Stdio MCP server exposing system snapshots and heavy-job leases to one Claude session.
#[derive(Debug, Parser)]
#[command(version)]
struct Args {}

#[tokio::main]
async fn main() -> anyhow::Result<()> {
    Args::parse();
    let holder = identity::current_holder()?;
    let client = Arc::new(Client::discover(true)?);
    let held = Arc::new(HeldLeases::default());

    // Registration may start allotd, which takes seconds; the session must not wait for it.
    let registering = {
        let (client, holder) = (client.clone(), holder.clone());
        tokio::spawn(async move { daemon::register(&*client, &holder).await })
    };
    let heartbeat = {
        let (client, session, held) = (client.clone(), holder.session.clone(), held.clone());
        tokio::spawn(async move { heartbeat_loop(&*client, &session, &held).await })
    };

    // Claude starts the server in the session's project directory.
    let cwd = std::env::current_dir()
        .map(|dir| dir.display().to_string())
        .unwrap_or_default();
    let server = AllotServer::new(client.clone(), holder.clone(), held.clone(), cwd)
        .with_automatic_leases(automatic_leases());
    let outcome = match server.serve(stdio()).await {
        Ok(service) => service
            .waiting()
            .await
            .map(drop)
            .map_err(anyhow::Error::from),
        Err(error) => Err(error.into()),
    };

    heartbeat.abort();
    registering.abort();
    release_all(&*client, &holder.session, &held).await;
    outcome
}

/// Whether `hook.automatic_leases` is on. A config that is missing or cannot be read counts as
/// off: the session is then told nothing new and leases as before.
fn automatic_leases() -> bool {
    Paths::from_env()
        .ok()
        .and_then(|paths| Config::load(&paths.config_file()).ok())
        .is_some_and(|config| config.hook.automatic_leases)
}
