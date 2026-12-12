//! wc-gpui: native GPUI frontend shell.
//!
//! #8 painter landed; window shell is issue #9, editing/IME #10-#11.

#[allow(dead_code)] // wired into the shell in #9
mod painter;

fn main() {
    let _ = std::any::type_name::<gpui::App>();
    println!(
        "wordcraft-gpui pre-alpha (engine {}) — shell lands in #9",
        wc_bridge::ENGINE_REV
    );
}
