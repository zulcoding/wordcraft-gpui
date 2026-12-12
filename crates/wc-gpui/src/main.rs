//! wc-gpui: native GPUI frontend (experimental alpha).
//! #8 painter + #9 read-only shell; editing/IME in #10-#11.
//! Usage: wordcraft-gpui [document.docx] (default: sample document)

mod app;
mod painter;

fn main() {
    app::run(std::env::args().nth(1).map(std::path::PathBuf::from));
}
