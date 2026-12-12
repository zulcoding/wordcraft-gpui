//! wc-bridge: pure-Rust adapter over `wordcraft-engine`.
//!
//! The engine is the single source of truth for parsing, layout,
//! hit-testing, undo/redo, and OOXML serialization. This crate will
//! translate engine state into a `PageScene` for the GPUI frontend and
//! own atomic file I/O. It must never depend on GPUI (headless-testable).
//!
//! Step 0 scope: workspace wiring only. PageScene extraction is issue #7,
//! the FontBridge classifier is issue #5.

/// Pinned upstream engine revision this frontend is built against.
pub const ENGINE_REV: &str = "286aa144262585486645b852ae64dd36ece6478b";

/// The upstream session type the bridge owns on the main thread
/// (`!Sync`; see design plan). PageScene extraction lands in issue #7.
pub type EngineSession = wordcraft_engine::Session;

#[cfg(test)]
mod tests {
    #[test]
    fn engine_rev_is_full_sha() {
        assert_eq!(super::ENGINE_REV.len(), 40);
    }
}
