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

/// Dot PR #35 P2: two distinct picture paths differing
/// only in a non-UTF-8 byte collapse onto the same
/// lossy string — inserting through that string could
/// open the wrong file (or a third file literally named
/// with the replacement character). Both are refused
/// before any command runs, with no mutation; the same
/// bytes under a UTF-8 name insert fine.
#[cfg(unix)]
#[test]
fn insert_image_non_utf8_distinct_paths_refused_without_mutation() {
    use std::os::unix::ffi::OsStrExt;

    let dir = std::env::temp_dir().join(format!("wc-image-nonutf8-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let a = dir.join(std::ffi::OsStr::from_bytes(b"pic-\xff.png"));
    let b = dir.join(std::ffi::OsStr::from_bytes(b"pic-\xfe.png"));
    assert_ne!(a, b, "distinct paths on disk");
    assert_eq!(
        a.to_string_lossy(),
        b.to_string_lossy(),
        "…that a lossy conversion would collapse into one"
    );
    std::fs::write(&a, PNG_1X1).unwrap();
    std::fs::write(&b, PNG_1X1).unwrap();

    let mut v = view("Plain text here.");
    let content = v.content_revision();
    let paint = v.paint_generation();
    for bad in [&a, &b] {
        let err = v.insert_image(bad).unwrap_err();
        assert!(err.contains("non-UTF-8"), "honest refusal: {err}");
    }
    assert_eq!(v.content_revision(), content, "refusal bumps nothing");
    assert_eq!(v.paint_generation(), paint, "refusal repaints nothing");
    assert!(!v.dirty() && !v.can_undo(), "refusal dirties nothing");
    assert_eq!(image_slots(&mut v), 0, "nothing was inserted");

    // Positive control: identical bytes, UTF-8 name.
    let good = dir.join("pic.png");
    std::fs::write(&good, PNG_1X1).unwrap();
    v.insert_image(&good).unwrap();
    assert_eq!(image_slots(&mut v), 1, "UTF-8 path inserts");

    std::fs::remove_dir_all(&dir).ok();
}
