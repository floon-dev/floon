//! `floon-relay`: the relay as a program, for a server of its own.

use std::{net::SocketAddr, path::PathBuf, sync::Arc};

use clap::Parser;
use tokio::net::TcpListener;

/// The relay between floons and their devices.
#[derive(Debug, Parser)]
#[command(name = "floon-relay", version)]
struct Args {
    /// Where to listen. Put a reverse proxy in front for TLS (wss://).
    #[arg(long, default_value = "127.0.0.1:8080")]
    listen: SocketAddr,
    /// Take the sender's address from the proxy's `X-Forwarded-For`.
    #[arg(long)]
    behind_proxy: bool,
    /// Connections from one address at most.
    #[arg(long, default_value_t = 64)]
    max_per_address: usize,
    /// Connections at most.
    #[arg(long, default_value_t = 10_000)]
    max_connections: usize,
    /// A host the relay is reached at, as clients dial it (`relay.example`,
    /// `relay.example:8443`); repeat for more. A relay others use must name
    /// its hosts: a hello then proves a key only here.
    #[arg(long = "host")]
    hosts: Vec<String>,
    /// The key file of a Google service account that may send through the
    /// app's Firebase project: the relay then sends floons' push
    /// notifications to Android phones.
    #[arg(long)]
    fcm_key: Option<PathBuf>,
}

#[tokio::main]
async fn main() -> std::io::Result<()> {
    tracing_subscriber::fmt()
        .with_env_filter(
            tracing_subscriber::EnvFilter::try_from_default_env().unwrap_or_else(|_| "info".into()),
        )
        .init();
    let args = Args::parse();
    let fcm = match &args.fcm_key {
        Some(path) => Some(Arc::new(relay::Fcm::load(path).map_err(|err| {
            std::io::Error::new(err.kind(), format!("{}: {err}", path.display()))
        })?)),
        None => None,
    };
    let listener = TcpListener::bind(args.listen).await?;
    tracing::info!(listen = %args.listen, "relay running");
    let config = relay::Config {
        behind_proxy: args.behind_proxy,
        max_per_address: args.max_per_address,
        max_connections: args.max_connections,
        hosts: args.hosts,
        fcm,
    };
    if config.fcm.is_none() {
        tracing::info!("no Firebase key: no push notifications");
    }
    tokio::select! {
        () = relay::serve(listener, config) => {}
        _ = tokio::signal::ctrl_c() => tracing::info!("stopped"),
    }
    Ok(())
}
