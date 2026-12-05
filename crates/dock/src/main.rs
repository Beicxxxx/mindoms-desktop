//! Mindoms Dock process.
//!
//! Placeholder: logs a line and exits. The real Dock will be drawn with `mindoms-ui`.

fn main() {
    mindoms_common::logging::init("mindoms-dock");
    tracing::info!(
        "{} Dock {} started (placeholder, exiting)",
        mindoms_common::PRODUCT_NAME,
        mindoms_common::VERSION
    );
}
