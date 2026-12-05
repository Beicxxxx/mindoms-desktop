//! Logging setup shared by all components.

use tracing_subscriber::EnvFilter;

/// Initialise logging to stderr.
///
/// The filter comes from the `MINDOMS_LOG` environment variable and defaults to `info`.
/// Calling this more than once is harmless: later calls do nothing.
pub fn init(process_name: &str) {
    let filter = EnvFilter::try_from_env("MINDOMS_LOG").unwrap_or_else(|_| EnvFilter::new("info"));
    let _ = tracing_subscriber::fmt()
        .with_env_filter(filter)
        .with_target(false)
        .try_init();
    tracing::debug!(process = process_name, "logging initialised");
}
