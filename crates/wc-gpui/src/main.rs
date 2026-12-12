//! wc-gpui: native GPUI frontend shell.
//!
//! Step 0 scope: workspace wiring only. The window shell, virtual
//! viewport, and painter land in issues #8-#9; editing/IME in #10-#11.

fn main() {
    println!(
        "wordcraft-gpui pre-alpha (engine {}) — shell lands in Step 2",
        wc_bridge::ENGINE_REV
    );
}
