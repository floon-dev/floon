//! `floon-relay`: the relay as a program, for a server of its own.

use std::net::SocketAddr;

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
}

#[tokio::main]
async fn main() -> std::io::Result<()> {
    tracing_subscriber::fmt()
        .with_env_filter(
            tracing_subscriber::EnvFilter::try_from_default_env().unwrap_or_else(|_| "info".into()),
        )
        .init();
    let args = Args::parse();
    let listener = TcpListener::bind(args.listen).await?;
    tracing::info!(listen = %args.listen, "relay running");
    let config =
        relay::Config { behind_proxy: args.behind_proxy, max_per_address: args.max_per_address };
    tokio::select! {
        () = relay::serve(listener, config) => {}
        _ = tokio::signal::ctrl_c() => tracing::info!("stopped"),
    }
    Ok(())
}
