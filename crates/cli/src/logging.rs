//! Logging to a file: stdout and stderr belong to the user interface.

use std::path::Path;

use miette::{IntoDiagnostic, WrapErr};
use tracing_appender::non_blocking::WorkerGuard;
use tracing_subscriber::EnvFilter;

/// Starts logging into daily files in `dir`. The level is controlled by the
/// `<APP>_LOG` environment variable (default `info`).
///
/// The returned guard flushes pending lines on drop and must be kept alive.
pub fn init(dir: &Path) -> miette::Result<WorkerGuard> {
    std::fs::create_dir_all(dir)
        .into_diagnostic()
        .wrap_err_with(|| format!("failed to create the log directory {}", dir.display()))?;

    let appender = tracing_appender::rolling::daily(dir, format!("{}.log", meta::APP_NAME));
    let (writer, guard) = tracing_appender::non_blocking(appender);
    let filter =
        EnvFilter::try_from_env(meta::env_var("LOG")).unwrap_or_else(|_| EnvFilter::new("info"));

    tracing_subscriber::fmt().with_env_filter(filter).with_writer(writer).with_ansi(false).init();
    Ok(guard)
}
