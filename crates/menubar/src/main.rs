//! Mindoms menu bar process.
//!
//! Placeholder: logs a line and exits. The real menu bar will be drawn with `mindoms-ui`.

fn main() {
    mindoms_common::logging::init("mindoms-menubar");
    tracing::info!(
        "{} menu bar {} started (placeholder, exiting)",
        mindoms_common::PRODUCT_NAME,
        mindoms_common::VERSION
    );
}
