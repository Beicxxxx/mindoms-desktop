//! Mindoms desktop process.
//!
//! Placeholder: logs a line and exits. The real desktop will be drawn with `mindoms-ui`.

fn main() {
    mindoms_common::logging::init("mindoms-desktop");
    tracing::info!(
        "{} desktop {} started (placeholder, exiting)",
        mindoms_common::PRODUCT_NAME,
        mindoms_common::VERSION
    );
}
