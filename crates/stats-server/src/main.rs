//! `floon-stats`: takes the reports of floon's apps and keeps sums of them,
//! by day. No report is kept, and no address of who sent it.

mod limits;
mod listed;
mod numbers;
mod page;
mod server;

use std::{net::SocketAddr, path::PathBuf, sync::Arc};

use clap::Parser;
use tokio::net::TcpListener;

/// Counts installs and opens of floon's apps.
#[derive(Debug, Parser)]
#[command(name = "floon-stats", version)]
struct Args {
    /// Where to listen. Put a reverse proxy in front for TLS.
    #[arg(long, default_value = "127.0.0.1:8090")]
    listen: SocketAddr,
    /// Take the sender's address from the proxy's `X-Forwarded-For`. It is
    /// used to limit how much one may send, and never kept.
    #[arg(long)]
    behind_proxy: bool,
    /// The database file with the sums.
    #[arg(long)]
    data: PathBuf,
    /// A file with the password of the dashboard; without one nobody gets in.
    #[arg(long)]
    password_file: Option<PathBuf>,
    /// Where GitHub lists the files of the public plugin list.
    #[arg(long, default_value = "https://api.github.com/repos/floon-dev/plugins/contents/plugins")]
    plugins: String,
}

#[tokio::main]
async fn main() -> std::io::Result<()> {
    tracing_subscriber::fmt()
        .with_env_filter(
            tracing_subscriber::EnvFilter::try_from_default_env().unwrap_or_else(|_| "info".into()),
        )
        .init();
    let args = Args::parse();
    let password = match &args.password_file {
        Some(path) => {
            let password = std::fs::read_to_string(path)?.trim().to_owned();
            if password.is_empty() {
                return Err(std::io::Error::other(format!("{} is empty", path.display())));
            }
            Some(password)
        }
        None => None,
    };
    let numbers = numbers::Numbers::open(&args.data).map_err(std::io::Error::other)?;
    let listener = TcpListener::bind(args.listen).await?;
    tracing::info!(listen = %args.listen, "counting");
    let server = Arc::new(server::Server {
        numbers,
        listed: listed::Listed::new(args.plugins),
        limits: limits::Limits::default(),
        guesses: limits::Limits::default(),
        behind_proxy: args.behind_proxy,
        password,
    });
    tokio::select! {
        () = server::serve(listener, Arc::clone(&server)) => {}
        () = server.limits.forget_hourly() => {}
        () = server.guesses.forget_hourly() => {}
        () = asked_to_end() => tracing::info!("stopped"),
    }
    Ok(())
}

async fn asked_to_end() {
    #[cfg(unix)]
    if let Ok(mut terminate) =
        tokio::signal::unix::signal(tokio::signal::unix::SignalKind::terminate())
    {
        tokio::select! {
            _ = terminate.recv() => {}
            _ = tokio::signal::ctrl_c() => {}
        }
        return;
    }
    let _ = tokio::signal::ctrl_c().await;
}
