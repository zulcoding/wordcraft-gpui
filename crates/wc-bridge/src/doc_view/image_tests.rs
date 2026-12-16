//! Batch 18 image-insert tests: a real PNG file inserted
//! through the bridge API the toolbar uses (engine
//! `insert.picture` probes magic bytes), scene slot +
//! unsupported-detector honesty, undo, .docx save/reopen
//! round-trip, and refusals (missing, directory,
//! non-image, oversize) that change nothing.

use super::*;
use crate::page_scene::SlotKind;
use wordcraft_engine::doc::Document;

/// A real 1×1 PNG (68 bytes).
const PNG_1X1: [u8; 68] = [
    137, 80, 78, 71, 13, 10, 26, 10, 0, 0, 0, 13, 73, 72, 68, 82, 0, 0, 0, 1, 0, 0, 0, 1, 8, 4, 0,
    0, 0, 181, 28, 12, 2, 0, 0, 0, 11, 73, 68, 65, 84, 120, 218, 99, 252, 95, 15, 0, 3, 3, 2, 0,
    239, 162, 167, 91, 0, 0, 0, 0, 73, 69, 78, 68, 174, 66, 96, 130,
];

fn view(text: &str) -> DocumentView {
    let mut v = DocumentView::from_session(Session::new(Document::from_text(text)), "img".into());
    v.nav("caret.docStart", false).unwrap();
    v
}

fn image_slots(v: &mut DocumentView) -> usize {
    v.scene(0)
        .expect("scene")
        .raster_slots()
        .filter(|s| s.kind == SlotKind::Image)
        .count()
}

#[test]
fn insert_image_file_undo_and_docx_round_trip() {
    let dir = std::env::temp_dir().join(format!("wc-image-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let png = dir.join("pixel.png");
    std::fs::write(&png, PNG_1X1).unwrap();

    let mut v = view("Before after.");
    v.set_paragraph_selection_bytes(7, 7);
    assert_eq!(image_slots(&mut v), 0, "no image yet");
    assert!(!v.dirty() && !v.can_undo());

    v.insert_image(&png).unwrap();
    assert!(v.dirty() && v.can_undo(), "insert is an undoable edit");
    assert_eq!(image_slots(&mut v), 1, "image paints as a raster slot");
    let scan = v.unsupported_elements();
    assert!(
        scan.counts
            .iter()
            .any(|(label, n)| label == "images" && *n >= 1),
        "detector honestly reports the image: {scan:?}"
    );

    // Undo removes it, redo brings it back.
    v.undo().unwrap();
    assert_eq!(image_slots(&mut v), 0, "undo removes the picture");
    v.redo().unwrap();
    assert_eq!(image_slots(&mut v), 1, "redo restores the picture");

    // .docx round-trip: the media survives save/reopen.
    let target = dir.join("with-image.docx");
    v.save_to(&target).unwrap();
    let mut reopened = DocumentView::open_path(&target).unwrap();
    assert_eq!(image_slots(&mut reopened), 1, "image survives reopen");
    assert!(reopened.paragraph_text().contains("Before"));

    std::fs::remove_dir_all(&dir).ok();
}

#[test]
fn insert_image_refusals_change_nothing() {
    let dir = std::env::temp_dir().join(format!("wc-image-refuse-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let not_image = dir.join("fake.png");
    std::fs::write(&not_image, b"this is not a picture at all").unwrap();
    let oversize = dir.join("huge.png");
    let f = std::fs::File::create(&oversize).unwrap();
    f.set_len((200 << 20) + 1).unwrap();
    drop(f);

    let mut v = view("Plain text here.");
    let content = v.content_revision();
    for bad in [dir.join("missing.png"), dir.clone(), not_image, oversize] {
        assert!(v.insert_image(&bad).is_err(), "{} refused", bad.display());
    }
    assert_eq!(v.content_revision(), content, "refusal bumps nothing");
    assert!(!v.dirty() && !v.can_undo(), "refusal dirties nothing");
    assert_eq!(image_slots(&mut v), 0, "nothing was inserted");

    std::fs::remove_dir_all(&dir).ok();
}
