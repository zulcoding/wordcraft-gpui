//! Heading-style and list tests (Batch 10). All assertions go
//! through the bridge API the GPUI shell uses on real engine
//! documents — no mocks. Active-state accessors
//! (`para_style` / `list_kind` / `list_level`) are asserted
//! after every step, including undo/redo and save/reopen, so a
//! toolbar button can never claim a state the document is not
//! in.

use super::*;
use wordcraft_engine::doc::Document;

fn view(text: &str) -> DocumentView {
    DocumentView::from_session(Session::new(Document::from_text(text)), "styles".into())
}

fn nav(v: &mut DocumentView, id: &str, extend: bool) {
    v.nav(id, extend).unwrap();
}

/// Caret x at the paragraph start: the geometry every
/// style/list step must move (or restore) — asserted on
/// undo/redo/outdent too, not only on the forward step
/// (Dot PR #27 P3).
fn home_x(v: &mut DocumentView) -> f32 {
    nav(v, "caret.home", false);
    v.caret_rect().unwrap().1.x
}

fn assert_x(v: &mut DocumentView, expected: f32, what: &str) {
    let x = home_x(v);
    assert!(
        (x - expected).abs() < 1.0,
        "{what}: caret x {x}, expected {expected}"
    );
}

const THREE: &str = "alpha beta gamma\ndelta epsilon zeta\neta theta iota";

// --- Headings H1–H3 + Normal ---

#[test]
fn heading_set_active_reapply_and_normal() {
    let mut v = view(THREE);
    nav(&mut v, "caret.docStart", false);
    assert_eq!(v.para_style(), ParaStyle::Normal, "default");
    let normal_h = v.caret_rect().unwrap().1.h;

    for style in [
        ParaStyle::Heading1,
        ParaStyle::Heading2,
        ParaStyle::Heading3,
    ] {
        v.set_para_style(style).unwrap();
        assert_eq!(v.para_style(), style);
        assert!(v.dirty());
        // Re-applying the active style keeps it (explicit set,
        // not a toggle back to Normal).
        v.set_para_style(style).unwrap();
        assert_eq!(v.para_style(), style, "re-apply {style:?}");
        assert_eq!(v.paragraph_text(), "alpha beta gamma", "text untouched");
    }
    // Heading 1 really renders larger than Normal.
    v.set_para_style(ParaStyle::Heading1).unwrap();
    nav(&mut v, "caret.home", false);
    let h1_h = v.caret_rect().unwrap().1.h;
    assert!(h1_h > normal_h, "H1 caret {h1_h} > Normal {normal_h}");

    v.set_para_style(ParaStyle::Normal).unwrap();
    assert_eq!(v.para_style(), ParaStyle::Normal);
    // Undo/redo walk the exact style steps, caret geometry
    // included (Dot PR #27 P3).
    v.undo().unwrap();
    assert_eq!(v.para_style(), ParaStyle::Heading1, "undo to H1");
    nav(&mut v, "caret.home", false);
    assert!(
        (v.caret_rect().unwrap().1.h - h1_h).abs() < 0.5,
        "undo restores H1 caret height"
    );
    v.redo().unwrap();
    assert_eq!(v.para_style(), ParaStyle::Normal, "redo to Normal");
    nav(&mut v, "caret.home", false);
    assert!(
        (v.caret_rect().unwrap().1.h - normal_h).abs() < 0.5,
        "redo restores Normal caret height"
    );
}

#[test]
fn heading_caret_paragraph_only_and_multi_paragraph() {
    let mut v = view(THREE);
    nav(&mut v, "caret.docStart", false);
    nav(&mut v, "caret.paraDown", false);
    v.set_para_style(ParaStyle::Heading2).unwrap();
    assert_eq!(v.para_style(), ParaStyle::Heading2);
    nav(&mut v, "caret.paraUp", false);
    assert_eq!(v.para_style(), ParaStyle::Normal, "paragraph one untouched");
    nav(&mut v, "caret.paraDown", false);
    nav(&mut v, "caret.paraDown", false);
    assert_eq!(
        v.para_style(),
        ParaStyle::Normal,
        "paragraph three untouched"
    );

    // Selection across paragraphs styles every one of them and
    // survives the command.
    v.select_all().unwrap();
    let selected = v.selected_text();
    v.set_para_style(ParaStyle::Heading3).unwrap();
    assert_eq!(v.selected_text(), selected, "selection survives");
    nav(&mut v, "caret.docStart", false);
    for para in 0..3 {
        assert_eq!(v.para_style(), ParaStyle::Heading3, "paragraph {para}");
        nav(&mut v, "caret.paraDown", false);
    }
    // One undo restores all three.
    v.undo().unwrap();
    nav(&mut v, "caret.docStart", false);
    assert_eq!(v.para_style(), ParaStyle::Normal);
    nav(&mut v, "caret.paraDown", false);
    assert_eq!(
        v.para_style(),
        ParaStyle::Heading2,
        "pre-existing H2 restored"
    );
    nav(&mut v, "caret.paraDown", false);
    assert_eq!(v.para_style(), ParaStyle::Normal);
}

#[test]
fn heading_selection_ending_at_next_paragraph_start() {
    let mut v = view(THREE);
    nav(&mut v, "caret.docStart", false);
    v.set_para_style(ParaStyle::Heading1).unwrap();
    // Triple-click paragraph one: selection ends at paragraph
    // two's start; active state is paragraph one's, and
    // applying a style does not touch paragraph two.
    nav(&mut v, "caret.docStart", false);
    v.select_paragraph().unwrap();
    assert_eq!(v.para_style(), ParaStyle::Heading1);
    v.set_para_style(ParaStyle::Heading2).unwrap();
    nav(&mut v, "caret.docStart", false);
    assert_eq!(v.para_style(), ParaStyle::Heading2, "paragraph one styled");
    nav(&mut v, "caret.paraDown", false);
    assert_eq!(v.para_style(), ParaStyle::Normal, "paragraph two untouched");
}

#[test]
fn heading_enter_next_style_is_normal() {
    let mut v = view("title text");
    nav(&mut v, "caret.docEnd", false);
    v.set_para_style(ParaStyle::Heading1).unwrap();
    v.new_paragraph().unwrap();
    assert_eq!(
        v.para_style(),
        ParaStyle::Normal,
        "paragraph after a heading is Normal"
    );
    v.insert_text("body").unwrap();
    assert_eq!(v.paragraph_text(), "body");
    assert_eq!(v.para_style(), ParaStyle::Normal);
}

#[test]
fn para_style_other_is_report_only() {
    let mut v = view(THREE);
    nav(&mut v, "caret.docStart", false);
    // A list item is List Paragraph: no heading/Normal button
    // may claim active.
    v.toggle_list(ListKind::Bullet).unwrap();
    assert_eq!(v.para_style(), ParaStyle::Other);
    // Applying `Other` is refused and mutates nothing: no
    // revision bump, list and style intact.
    let rev = v.revision();
    assert!(v.set_para_style(ParaStyle::Other).is_err());
    assert_eq!(v.revision(), rev);
    assert_eq!(v.para_style(), ParaStyle::Other);
    assert_eq!(v.list_kind(), Some(ListKind::Bullet));
}

#[test]
fn para_style_reports_actual_change() {
    // Batch 191: the shell gates reveal on this
    // bool, like alignment (batch 185).
    // Re-applying the standing style changes
    // nothing rendered; a real style change and
    // Normal over a list item (which clears its
    // numbering) both count.
    let mut v = view(THREE);
    nav(&mut v, "caret.docStart", false);
    assert!(
        !v.set_para_style(ParaStyle::Normal).unwrap(),
        "standing Normal is no change"
    );
    assert!(
        v.set_para_style(ParaStyle::Heading1).unwrap(),
        "Normal to Heading1 changes"
    );
    assert!(
        !v.set_para_style(ParaStyle::Heading1).unwrap(),
        "standing Heading1 is no change"
    );
    v.toggle_list(ListKind::Bullet).unwrap();
    assert_eq!(v.list_kind(), Some(ListKind::Bullet));
    assert!(
        v.set_para_style(ParaStyle::Normal).unwrap(),
        "Normal over a list item clears numbering"
    );
    assert_eq!(v.list_kind(), None, "numbering cleared");
    assert_eq!(v.para_style(), ParaStyle::Normal);
}

#[test]
fn headings_survive_save_reopen() {
    let dir = std::env::temp_dir().join(format!("wc-heading-accept-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let target = dir.join("headings.docx");
    let mut v = view("normal para\nheading one\nheading two\nheading three");
    nav(&mut v, "caret.docStart", false);
    for style in [
        ParaStyle::Normal,
        ParaStyle::Heading1,
        ParaStyle::Heading2,
        ParaStyle::Heading3,
    ] {
        v.set_para_style(style).unwrap();
        assert_eq!(v.para_style(), style);
        nav(&mut v, "caret.paraDown", false);
    }
    v.save_to(&target).unwrap();

    let mut reopened = DocumentView::open_path(&target).unwrap();
    nav(&mut reopened, "caret.docStart", false);
    for (style, text) in [
        (ParaStyle::Normal, "normal para"),
        (ParaStyle::Heading1, "heading one"),
        (ParaStyle::Heading2, "heading two"),
        (ParaStyle::Heading3, "heading three"),
    ] {
        assert_eq!(reopened.paragraph_text(), text);
        assert_eq!(reopened.para_style(), style, "{text} after reopen");
        nav(&mut reopened, "caret.paraDown", false);
    }
    std::fs::remove_dir_all(&dir).ok();
}

// --- Lists: bullet/numbered toggle, indent/outdent, Enter ---

#[test]
fn list_toggle_bullet_numbered_convert_and_off() {
    let mut v = view(THREE);
    nav(&mut v, "caret.docStart", false);
    assert_eq!(v.list_kind(), None, "default: no list");
    assert_eq!(v.list_level(), None);
    let plain_x = v.caret_rect().unwrap().1.x;

    v.toggle_list(ListKind::Bullet).unwrap();
    assert_eq!(v.list_kind(), Some(ListKind::Bullet));
    assert_eq!(v.list_level(), Some(0));
    assert!(v.dirty());
    nav(&mut v, "caret.home", false);
    let bullet_x = v.caret_rect().unwrap().1.x;
    assert!(
        bullet_x > plain_x + 10.0,
        "bullet indents text: {plain_x} -> {bullet_x}"
    );
    assert_eq!(v.paragraph_text(), "alpha beta gamma", "text untouched");

    // Applying the other kind converts in place, same level.
    v.toggle_list(ListKind::Numbered).unwrap();
    assert_eq!(v.list_kind(), Some(ListKind::Numbered));
    assert_eq!(v.list_level(), Some(0));
    let numbered_x = home_x(&mut v);
    assert!(
        numbered_x > plain_x + 10.0,
        "numbered indents text: {plain_x} -> {numbered_x}"
    );

    // Applying the active kind toggles the list off.
    v.toggle_list(ListKind::Numbered).unwrap();
    assert_eq!(v.list_kind(), None, "toggle off");
    assert_eq!(v.list_level(), None);
    assert_eq!(v.para_style(), ParaStyle::Normal, "back to Normal");
    assert_x(&mut v, plain_x, "toggle off restores plain x");

    // Undo/redo walk the exact list steps, geometry
    // included (Dot PR #27 P3).
    v.undo().unwrap();
    assert_eq!(v.list_kind(), Some(ListKind::Numbered), "undo toggle-off");
    assert_x(&mut v, numbered_x, "undo toggle-off geometry");
    v.undo().unwrap();
    assert_eq!(v.list_kind(), Some(ListKind::Bullet), "undo convert");
    assert_x(&mut v, bullet_x, "undo convert geometry");
    v.redo().unwrap();
    assert_eq!(v.list_kind(), Some(ListKind::Numbered), "redo convert");
    assert_x(&mut v, numbered_x, "redo convert geometry");
    v.redo().unwrap();
    assert_eq!(v.list_kind(), None, "redo toggle-off");
    assert_x(&mut v, plain_x, "redo toggle-off geometry");
}

#[test]
fn list_caret_paragraph_only_and_multi_paragraph() {
    let mut v = view(THREE);
    nav(&mut v, "caret.docStart", false);
    nav(&mut v, "caret.paraDown", false);
    v.toggle_list(ListKind::Numbered).unwrap();
    assert_eq!(v.list_kind(), Some(ListKind::Numbered));
    nav(&mut v, "caret.paraUp", false);
    assert_eq!(v.list_kind(), None, "paragraph one untouched");
    nav(&mut v, "caret.paraDown", false);
    nav(&mut v, "caret.paraDown", false);
    assert_eq!(v.list_kind(), None, "paragraph three untouched");

    // Selection across paragraphs lists every one of them as
    // one list; toggling again removes it from all.
    v.select_all().unwrap();
    let selected = v.selected_text();
    v.toggle_list(ListKind::Bullet).unwrap();
    assert_eq!(v.selected_text(), selected, "selection survives");
    nav(&mut v, "caret.docStart", false);
    for para in 0..3 {
        assert_eq!(v.list_kind(), Some(ListKind::Bullet), "paragraph {para}");
        assert_eq!(v.list_level(), Some(0), "paragraph {para} level");
        nav(&mut v, "caret.paraDown", false);
    }
    v.select_all().unwrap();
    v.toggle_list(ListKind::Bullet).unwrap();
    nav(&mut v, "caret.docStart", false);
    for para in 0..3 {
        assert_eq!(v.list_kind(), None, "paragraph {para} unlisted");
        nav(&mut v, "caret.paraDown", false);
    }
}

#[test]
fn list_indent_outdent_levels_and_caps() {
    let mut v = view("item one\nitem two");
    nav(&mut v, "caret.docStart", false);
    v.toggle_list(ListKind::Bullet).unwrap();
    nav(&mut v, "caret.paraDown", false);
    v.toggle_list(ListKind::Bullet).unwrap();
    assert_eq!(v.list_level(), Some(0));
    nav(&mut v, "caret.home", false);
    let level0_x = v.caret_rect().unwrap().1.x;

    v.indent().unwrap();
    assert_eq!(v.list_kind(), Some(ListKind::Bullet), "still a bullet list");
    assert_eq!(v.list_level(), Some(1));
    nav(&mut v, "caret.home", false);
    let level1_x = v.caret_rect().unwrap().1.x;
    assert!(
        level1_x > level0_x + 10.0,
        "level 1 indents further: {level0_x} -> {level1_x}"
    );
    // Paragraph one stayed at level 0.
    nav(&mut v, "caret.paraUp", false);
    assert_eq!(v.list_level(), Some(0), "paragraph one untouched");
    nav(&mut v, "caret.paraDown", false);

    v.indent().unwrap();
    assert_eq!(v.list_level(), Some(2));
    let level2_x = home_x(&mut v);
    assert!(
        level2_x > level1_x + 10.0,
        "level 2 indents further: {level1_x} -> {level2_x}"
    );
    // Outdent geometry walks back through the exact level
    // positions (Dot PR #27 P3).
    v.outdent().unwrap();
    assert_eq!(v.list_level(), Some(1));
    assert_x(&mut v, level1_x, "outdent to level 1 geometry");
    v.outdent().unwrap();
    assert_eq!(v.list_level(), Some(0));
    assert_x(&mut v, level0_x, "outdent to level 0 geometry");
    // Outdent at level 0 stays in the list at level 0 (Word
    // keeps the item; removing the list is the toggle's job).
    v.outdent().unwrap();
    assert_eq!(v.list_kind(), Some(ListKind::Bullet));
    assert_eq!(v.list_level(), Some(0));
    assert_x(&mut v, level0_x, "capped outdent geometry unchanged");

    // Indent caps at level 8.
    for _ in 0..12 {
        v.indent().unwrap();
    }
    assert_eq!(v.list_level(), Some(8), "level cap");
    let level8_x = home_x(&mut v);
    assert!(
        level8_x > level2_x + 10.0,
        "level 8 indents furthest: {level2_x} -> {level8_x}"
    );
    // Undo restores the previous level exactly: the capped
    // indents past 8 recorded no step, so one undo lands on 7.
    v.undo().unwrap();
    assert_eq!(v.list_level(), Some(7), "undo last effective indent");
    let level7_x = home_x(&mut v);
    assert!(
        level7_x < level8_x - 5.0,
        "undo indent geometry: {level8_x} -> {level7_x}"
    );
    v.redo().unwrap();
    assert_eq!(v.list_level(), Some(8), "redo indent");
    assert_x(&mut v, level8_x, "redo indent geometry");
    v.outdent().unwrap();
    assert_eq!(v.list_level(), Some(7));
    assert_x(&mut v, level7_x, "outdent from cap geometry");
    v.undo().unwrap();
    assert_eq!(v.list_level(), Some(8), "undo outdent");
    assert_x(&mut v, level8_x, "undo outdent geometry");
    v.redo().unwrap();
    assert_eq!(v.list_level(), Some(7), "redo outdent");
    assert_x(&mut v, level7_x, "redo outdent geometry");
}

#[test]
fn indent_outdent_outside_list_moves_paragraph_indent() {
    let mut v = view("plain para");
    nav(&mut v, "caret.docStart", false);
    let x0 = v.caret_rect().unwrap().1.x;
    v.indent().unwrap();
    assert_eq!(v.list_kind(), None, "indent alone makes no list");
    nav(&mut v, "caret.home", false);
    let x1 = v.caret_rect().unwrap().1.x;
    assert!(x1 > x0 + 10.0, "indented: {x0} -> {x1}");
    v.outdent().unwrap();
    nav(&mut v, "caret.home", false);
    let x2 = v.caret_rect().unwrap().1.x;
    assert!((x2 - x0).abs() < 1.0, "outdent restores: {x0} -> {x2}");
    // Undo/redo of the outdent move the geometry too
    // (Dot PR #27 P3).
    v.undo().unwrap();
    assert_x(&mut v, x1, "undo outdent geometry");
    v.redo().unwrap();
    assert_x(&mut v, x0, "redo outdent geometry");
    v.undo().unwrap();
    v.undo().unwrap();
    assert_x(&mut v, x0, "undo indent geometry");
}

#[test]
fn list_enter_continues_and_empty_item_exits() {
    let mut v = view("first item");
    nav(&mut v, "caret.docEnd", false);
    v.toggle_list(ListKind::Numbered).unwrap();
    assert_eq!(v.list_kind(), Some(ListKind::Numbered));

    // Enter at the end continues the numbered list.
    v.new_paragraph().unwrap();
    assert_eq!(v.list_kind(), Some(ListKind::Numbered), "Enter continues");
    assert_eq!(v.list_level(), Some(0));
    v.insert_text("Second item").unwrap();
    assert_eq!(v.paragraph_text(), "Second item");
    assert_eq!(v.list_kind(), Some(ListKind::Numbered));

    // Enter mid-item splits it; both halves stay in the list.
    nav(&mut v, "caret.home", false);
    for _ in 0..6 {
        nav(&mut v, "caret.right", false);
    }
    v.new_paragraph().unwrap();
    assert_eq!(v.paragraph_text(), " item");
    assert_eq!(v.list_kind(), Some(ListKind::Numbered), "split tail listed");
    nav(&mut v, "caret.paraUp", false);
    assert_eq!(v.paragraph_text(), "Second");
    assert_eq!(v.list_kind(), Some(ListKind::Numbered), "split head listed");
    nav(&mut v, "caret.paraDown", false);

    // Enter on an empty item exits the list (Word behavior).
    nav(&mut v, "caret.docEnd", false);
    v.new_paragraph().unwrap();
    assert_eq!(v.paragraph_text(), "");
    assert_eq!(v.list_kind(), Some(ListKind::Numbered), "empty item listed");
    v.new_paragraph().unwrap();
    assert_eq!(v.list_kind(), None, "Enter on empty item exits list");
    assert_eq!(v.para_style(), ParaStyle::Normal);
    v.insert_text("after list").unwrap();
    assert_eq!(v.paragraph_text(), "after list");
    assert_eq!(v.list_kind(), None);
}

#[test]
fn list_enter_continues_at_indented_level() {
    let mut v = view("outer\ninner");
    nav(&mut v, "caret.docStart", false);
    v.toggle_list(ListKind::Bullet).unwrap();
    nav(&mut v, "caret.paraDown", false);
    v.toggle_list(ListKind::Bullet).unwrap();
    v.indent().unwrap();
    assert_eq!(v.list_level(), Some(1));
    nav(&mut v, "caret.docEnd", false);
    v.new_paragraph().unwrap();
    assert_eq!(v.list_kind(), Some(ListKind::Bullet));
    assert_eq!(v.list_level(), Some(1), "Enter keeps the level");
    v.insert_text("inner two").unwrap();
    assert_eq!(v.list_level(), Some(1));
}

#[test]
fn heading_clears_list_and_list_keeps_heading() {
    // Applying a heading to a list item clears the list
    // (engine/Word behavior) — active states must agree.
    let mut v = view("item text");
    nav(&mut v, "caret.docStart", false);
    v.toggle_list(ListKind::Bullet).unwrap();
    assert_eq!(v.list_kind(), Some(ListKind::Bullet));
    v.set_para_style(ParaStyle::Heading2).unwrap();
    assert_eq!(v.para_style(), ParaStyle::Heading2);
    assert_eq!(v.list_kind(), None, "heading clears list");
    assert_eq!(v.list_level(), None);
    v.undo().unwrap();
    assert_eq!(v.list_kind(), Some(ListKind::Bullet), "undo restores list");
    assert_eq!(v.para_style(), ParaStyle::Other);
}

#[test]
fn lists_survive_save_reopen_and_undo() {
    let dir = std::env::temp_dir().join(format!("wc-list-accept-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let target = dir.join("lists.docx");
    let mut v = view("bullet one\nbullet inner\nnumbered one\nplain para");
    nav(&mut v, "caret.docStart", false);
    v.toggle_list(ListKind::Bullet).unwrap();
    nav(&mut v, "caret.paraDown", false);
    v.toggle_list(ListKind::Bullet).unwrap();
    v.indent().unwrap();
    assert_eq!(v.list_level(), Some(1));
    nav(&mut v, "caret.paraDown", false);
    v.toggle_list(ListKind::Numbered).unwrap();
    assert_eq!(v.list_kind(), Some(ListKind::Numbered));
    // Paragraph four stays plain.
    v.save_to(&target).unwrap();

    let mut reopened = DocumentView::open_path(&target).unwrap();
    nav(&mut reopened, "caret.docStart", false);
    for (kind, level, text) in [
        (Some(ListKind::Bullet), Some(0), "bullet one"),
        (Some(ListKind::Bullet), Some(1), "bullet inner"),
        (Some(ListKind::Numbered), Some(0), "numbered one"),
        (None, None, "plain para"),
    ] {
        assert_eq!(reopened.paragraph_text(), text);
        assert_eq!(reopened.list_kind(), kind, "{text} kind after reopen");
        assert_eq!(reopened.list_level(), level, "{text} level after reopen");
        nav(&mut reopened, "caret.paraDown", false);
    }

    // Undo still works on the reopened document's new edits:
    // toggle the plain paragraph into a list and back.
    nav(&mut reopened, "caret.docEnd", false);
    reopened.toggle_list(ListKind::Bullet).unwrap();
    assert_eq!(reopened.list_kind(), Some(ListKind::Bullet));
    reopened.undo().unwrap();
    assert_eq!(reopened.list_kind(), None, "undo list toggle after reopen");
    reopened.redo().unwrap();
    assert_eq!(
        reopened.list_kind(),
        Some(ListKind::Bullet),
        "redo list toggle after reopen"
    );
    std::fs::remove_dir_all(&dir).ok();
}

// --- Style-only lists (Dot PR #27 P2) ---
//
// A Word "List Number 2"-style paragraph carries no direct
// `w:numPr`: the numbering lives on its paragraph style.
// Toolbar/Tab identify it from style-resolved numbering, so
// indent/outdent/convert must act on that nested level, not
// paragraph-indent it or reset it to level 0. The fixture is
// a hand-written DOCX package (stored-zip entries) whose
// paragraphs name only the style.

/// Minimal stored (uncompressed) ZIP writer for the fixture
/// package: local headers + central directory, CRC-32.
pub(super) fn stored_zip(entries: &[(&str, &[u8])]) -> Vec<u8> {
    fn crc32(bytes: &[u8]) -> u32 {
        let mut crc = 0xFFFF_FFFFu32;
        for &b in bytes {
            crc ^= u32::from(b);
            for _ in 0..8 {
                crc = if crc & 1 != 0 {
                    (crc >> 1) ^ 0xEDB8_8320
                } else {
                    crc >> 1
                };
            }
        }
        !crc
    }
    let mut out = Vec::new();
    let mut central = Vec::new();
    for (name, bytes) in entries {
        let offset = out.len() as u32;
        let crc = crc32(bytes);
        let len = bytes.len() as u32;
        let name_len = name.len() as u16;
        // Local file header.
        out.extend_from_slice(&0x0403_4B50u32.to_le_bytes());
        out.extend_from_slice(&20u16.to_le_bytes()); // version needed
        out.extend_from_slice(&0u16.to_le_bytes()); // flags
        out.extend_from_slice(&0u16.to_le_bytes()); // stored
        out.extend_from_slice(&0u16.to_le_bytes()); // mod time
        out.extend_from_slice(&0x21u16.to_le_bytes()); // mod date 1980-01-01
        out.extend_from_slice(&crc.to_le_bytes());
        out.extend_from_slice(&len.to_le_bytes());
        out.extend_from_slice(&len.to_le_bytes());
        out.extend_from_slice(&name_len.to_le_bytes());
        out.extend_from_slice(&0u16.to_le_bytes()); // extra len
        out.extend_from_slice(name.as_bytes());
        out.extend_from_slice(bytes);
        // Central directory entry.
        central.extend_from_slice(&0x0201_4B50u32.to_le_bytes());
        central.extend_from_slice(&20u16.to_le_bytes()); // version made by
        central.extend_from_slice(&20u16.to_le_bytes()); // version needed
        central.extend_from_slice(&0u16.to_le_bytes()); // flags
        central.extend_from_slice(&0u16.to_le_bytes()); // stored
        central.extend_from_slice(&0u16.to_le_bytes()); // mod time
        central.extend_from_slice(&0x21u16.to_le_bytes()); // mod date
        central.extend_from_slice(&crc.to_le_bytes());
        central.extend_from_slice(&len.to_le_bytes());
        central.extend_from_slice(&len.to_le_bytes());
        central.extend_from_slice(&name_len.to_le_bytes());
        central.extend_from_slice(&0u16.to_le_bytes()); // extra len
        central.extend_from_slice(&0u16.to_le_bytes()); // comment len
        central.extend_from_slice(&0u16.to_le_bytes()); // disk number
        central.extend_from_slice(&0u16.to_le_bytes()); // internal attrs
        central.extend_from_slice(&0u32.to_le_bytes()); // external attrs
        central.extend_from_slice(&offset.to_le_bytes());
        central.extend_from_slice(name.as_bytes());
    }
    let central_offset = out.len() as u32;
    let central_len = central.len() as u32;
    out.extend_from_slice(&central);
    out.extend_from_slice(&0x0605_4B50u32.to_le_bytes());
    out.extend_from_slice(&0u16.to_le_bytes()); // disk
    out.extend_from_slice(&0u16.to_le_bytes()); // central disk
    out.extend_from_slice(&(entries.len() as u16).to_le_bytes());
    out.extend_from_slice(&(entries.len() as u16).to_le_bytes());
    out.extend_from_slice(&central_len.to_le_bytes());
    out.extend_from_slice(&central_offset.to_le_bytes());
    out.extend_from_slice(&0u16.to_le_bytes()); // comment len
    out
}

const W_NS: &str = r#"xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main""#;

/// Numbering part defining exactly `formats.len()` levels of
/// list 7 in the XML. The DOCX reader pads missing levels
/// with defaults on open, so the opened document may carry
/// more levels than the part defines; tests that need an
/// unpadded definition truncate after opening
/// (`truncate_numbering_levels`).
pub(super) fn numbering_xml(formats: &[&str]) -> String {
    let levels: String = formats
        .iter()
        .enumerate()
        .map(|(i, format)| {
            let text = match *format {
                "bullet" => "•".to_string(),
                "none" => String::new(),
                _ => format!("%{}.", i + 1),
            };
            format!(
                r#"<w:lvl w:ilvl="{i}"><w:start w:val="1"/><w:numFmt w:val="{format}"/><w:lvlText w:val="{text}"/><w:pPr><w:ind w:left="{}" w:hanging="360"/></w:pPr></w:lvl>"#,
                720 * (i + 1)
            )
        })
        .collect();
    format!(
        r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?><w:numbering {W_NS}><w:abstractNum w:abstractNumId="0"><w:multiLevelType w:val="multilevel"/>{levels}</w:abstractNum><w:num w:numId="7"><w:abstractNumId w:val="0"/></w:num></w:numbering>"#
    )
}

/// Styles part whose NestedList style carries the only
/// `w:numPr`, at `level` of list 7.
pub(super) fn nested_styles_xml(level: u8) -> String {
    format!(
        r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?><w:styles {W_NS}><w:style w:type="paragraph" w:default="1" w:styleId="Normal"><w:name w:val="Normal"/></w:style><w:style w:type="paragraph" w:styleId="NestedList"><w:name w:val="Nested List"/><w:basedOn w:val="Normal"/><w:next w:val="NestedList"/><w:pPr><w:numPr><w:ilvl w:val="{level}"/><w:numId w:val="7"/></w:numPr></w:pPr></w:style></w:styles>"#
    )
}

/// Minimal DOCX package around a document body, with an
/// optional settings part (document protection).
fn docx_package(body: &str, styles: &str, numbering: &str, settings: Option<&str>) -> Vec<u8> {
    let document = format!(
        r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?><w:document {W_NS}><w:body>{body}</w:body></w:document>"#
    );
    let root_rels = r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?><Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships"><Relationship Id="rId1" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/officeDocument" Target="word/document.xml"/></Relationships>"#;
    let settings_rel = if settings.is_some() {
        r#"<Relationship Id="rId3" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/settings" Target="settings.xml"/>"#
    } else {
        ""
    };
    let doc_rels = format!(
        r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?><Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships"><Relationship Id="rId1" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/styles" Target="styles.xml"/><Relationship Id="rId2" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/numbering" Target="numbering.xml"/>{settings_rel}</Relationships>"#
    );
    let settings_override = if settings.is_some() {
        r#"<Override PartName="/word/settings.xml" ContentType="application/vnd.openxmlformats-officedocument.wordprocessingml.settings+xml"/>"#
    } else {
        ""
    };
    let content_types = format!(
        r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?><Types xmlns="http://schemas.openxmlformats.org/package/2006/content-types"><Default Extension="rels" ContentType="application/vnd.openxmlformats-package.relationships+xml"/><Default Extension="xml" ContentType="application/xml"/><Override PartName="/word/document.xml" ContentType="application/vnd.openxmlformats-officedocument.wordprocessingml.document.main+xml"/><Override PartName="/word/styles.xml" ContentType="application/vnd.openxmlformats-officedocument.wordprocessingml.styles+xml"/><Override PartName="/word/numbering.xml" ContentType="application/vnd.openxmlformats-officedocument.wordprocessingml.numbering+xml"/>{settings_override}</Types>"#
    );
    let mut entries: Vec<(&str, &[u8])> = vec![
        ("[Content_Types].xml", content_types.as_bytes()),
        ("_rels/.rels", root_rels.as_bytes()),
        ("word/document.xml", document.as_bytes()),
        ("word/_rels/document.xml.rels", doc_rels.as_bytes()),
        ("word/styles.xml", styles.as_bytes()),
        ("word/numbering.xml", numbering.as_bytes()),
    ];
    if let Some(settings) = settings {
        entries.push(("word/settings.xml", settings.as_bytes()));
    }
    stored_zip(&entries)
}

/// Open a fixture package with the caret at the start.
pub(super) fn fixture_view(
    body: &str,
    styles: &str,
    numbering: &str,
    settings: Option<&str>,
) -> DocumentView {
    let doc = io::open_bytes(
        "fixture.docx",
        &docx_package(body, styles, numbering, settings),
    )
    .expect("fixture opens");
    let mut v = DocumentView::from_session(Session::new(doc), "fixture".into());
    nav(&mut v, "caret.docStart", false);
    v
}

/// DOCX whose first two paragraphs are a style-only nested
/// list at `level` (numbered or bullet by `format`), followed
/// by one plain paragraph. The style carries the only
/// `w:numPr`; the paragraphs carry only `w:pStyle`.
fn style_only_docx(level: u8, format: &str) -> Vec<u8> {
    docx_package(
        r#"<w:p><w:pPr><w:pStyle w:val="NestedList"/></w:pPr><w:r><w:t>nested one</w:t></w:r></w:p><w:p><w:pPr><w:pStyle w:val="NestedList"/></w:pPr><w:r><w:t>nested two</w:t></w:r></w:p><w:p><w:r><w:t>plain para</w:t></w:r></w:p>"#,
        &nested_styles_xml(level),
        &numbering_xml(&[format; 9]),
        None,
    )
}

fn style_only_view(level: u8, format: &str) -> DocumentView {
    let doc = io::open_bytes("nested.docx", &style_only_docx(level, format))
        .expect("style-only fixture opens");
    let mut v = DocumentView::from_session(Session::new(doc), "nested".into());
    nav(&mut v, "caret.docStart", false);
    v
}

/// Direct numbering of the caret paragraph, as `(num, level)`.
/// `None` is the fixture's whole point: the list is the
/// style's, not the paragraph's.
fn direct_numbering(v: &DocumentView) -> Option<(u32, u8)> {
    v.session
        .doc
        .para_at(&v.session.sel.focus)
        .and_then(|p| p.props.numbering)
        .map(|n| (n.num, n.level))
}

#[test]
fn style_only_nested_list_indent_outdent_one_undo() {
    let mut v = style_only_view(2, "decimal");
    // Toolbar state identifies the nested list from the
    // style alone; the paragraph itself has no numbering.
    assert_eq!(v.paragraph_text(), "nested one");
    assert_eq!(v.list_kind(), Some(ListKind::Numbered));
    assert_eq!(v.list_level(), Some(2));
    assert_eq!(v.para_style(), ParaStyle::Other);
    assert_eq!(direct_numbering(&v), None, "fixture is style-only");
    assert!(!v.dirty() && !v.can_undo());
    nav(&mut v, "caret.home", false);
    let level2_x = v.caret_rect().unwrap().1.x;

    // Tab/Indent demotes the level — it must not
    // paragraph-indent the item at level 2.
    v.indent().unwrap();
    assert_eq!(v.list_kind(), Some(ListKind::Numbered));
    assert_eq!(v.list_level(), Some(3), "indent demotes style-only item");
    assert_eq!(v.paragraph_text(), "nested one", "text untouched");
    let level3_x = home_x(&mut v);
    assert!(
        level3_x > level2_x + 10.0,
        "level 3 indents further than level 2"
    );
    // The second item is untouched, still style-only.
    nav(&mut v, "caret.paraDown", false);
    assert_eq!(v.list_level(), Some(2), "second item untouched");
    assert_eq!(direct_numbering(&v), None);
    nav(&mut v, "caret.paraUp", false);

    // One undo restores the exact pre-indent document:
    // level 2 from the style, no direct numbering left
    // behind by normalization, and no second step.
    v.undo().unwrap();
    assert_eq!(v.list_level(), Some(2), "undo indent");
    assert_eq!(direct_numbering(&v), None, "undo removes normalization");
    assert!(!v.can_undo(), "indent was a single undo step");
    assert_x(&mut v, level2_x, "undo indent geometry");
    v.redo().unwrap();
    assert_eq!(v.list_level(), Some(3), "redo indent");
    assert_x(&mut v, level3_x, "redo indent geometry");

    // Shift+Tab/Outdent promotes back through the levels,
    // geometry included (Dot PR #27 P3).
    v.outdent().unwrap();
    assert_eq!(v.list_level(), Some(2));
    assert_x(&mut v, level2_x, "outdent to level 2 geometry");
    v.outdent().unwrap();
    assert_eq!(v.list_level(), Some(1), "outdent promotes style-only item");
    let level1_x = home_x(&mut v);
    assert!(
        level1_x < level2_x - 5.0,
        "level 1 outdents: {level2_x} -> {level1_x}"
    );
    v.undo().unwrap();
    assert_eq!(v.list_level(), Some(2), "undo outdent");
    assert_x(&mut v, level2_x, "undo outdent geometry");
    v.redo().unwrap();
    assert_eq!(v.list_level(), Some(1), "redo outdent");
    assert_x(&mut v, level1_x, "redo outdent geometry");
}

#[test]
fn style_only_nested_list_convert_and_toggle_off_one_undo() {
    let mut v = style_only_view(2, "decimal");
    assert_eq!(v.list_kind(), Some(ListKind::Numbered));
    assert_eq!(direct_numbering(&v), None);

    // Converting to bullets keeps the nested level; it must
    // not reset to level 0.
    v.toggle_list(ListKind::Bullet).unwrap();
    assert_eq!(v.list_kind(), Some(ListKind::Bullet));
    assert_eq!(v.list_level(), Some(2), "conversion keeps the level");
    assert_eq!(v.paragraph_text(), "nested one");
    // One undo: back to the style-only numbered item, with
    // no normalization residue and no second step.
    v.undo().unwrap();
    assert_eq!(v.list_kind(), Some(ListKind::Numbered), "undo convert");
    assert_eq!(v.list_level(), Some(2));
    assert_eq!(direct_numbering(&v), None, "undo removes normalization");
    assert!(!v.can_undo(), "conversion was a single undo step");
    v.redo().unwrap();
    assert_eq!(
        (v.list_kind(), v.list_level()),
        (Some(ListKind::Bullet), Some(2)),
        "redo convert"
    );

    // Toggling the active kind removes the list even though
    // it came from the style; undo brings it back.
    v.toggle_list(ListKind::Bullet).unwrap();
    assert_eq!(v.list_kind(), None, "toggle off style-derived list");
    assert_eq!(v.list_level(), None);
    v.undo().unwrap();
    assert_eq!(
        (v.list_kind(), v.list_level()),
        (Some(ListKind::Bullet), Some(2)),
        "undo toggle-off"
    );

    // Bullet style-only list converts the other way too.
    let mut b = style_only_view(2, "bullet");
    assert_eq!(
        (b.list_kind(), b.list_level()),
        (Some(ListKind::Bullet), Some(2))
    );
    assert_eq!(direct_numbering(&b), None);
    b.toggle_list(ListKind::Numbered).unwrap();
    assert_eq!(
        (b.list_kind(), b.list_level()),
        (Some(ListKind::Numbered), Some(2)),
        "bullet-to-numbered keeps the level"
    );
    b.undo().unwrap();
    assert_eq!(
        (b.list_kind(), b.list_level()),
        (Some(ListKind::Bullet), Some(2))
    );
    assert_eq!(direct_numbering(&b), None);
    assert!(!b.can_undo(), "conversion was a single undo step");
}

#[test]
fn style_only_mixed_selection_indent_one_undo() {
    // Resolved left indent of the caret paragraph: the
    // paragraph-indent half of a mixed selection, asserted
    // on document state rather than caret geometry.
    let indent_left = |v: &DocumentView| {
        let para = v.session.doc.para_at(&v.session.sel.focus).unwrap();
        v.session.doc.styles.resolve_para(&para.props).indent_left
    };
    let mut v = style_only_view(2, "decimal");
    nav(&mut v, "caret.docEnd", false);
    assert_eq!(v.paragraph_text(), "plain para");
    let plain_indent = indent_left(&v);
    assert_eq!(v.list_kind(), None, "third paragraph is plain");

    // Indent everything: nested items demote, the plain
    // paragraph paragraph-indents — one edit, one undo.
    v.select_all().unwrap();
    let selected = v.selected_text();
    v.indent().unwrap();
    assert_eq!(v.selected_text(), selected, "selection survives");
    nav(&mut v, "caret.docStart", false);
    for para in 0..2 {
        assert_eq!(v.list_level(), Some(3), "nested paragraph {para} demoted");
        nav(&mut v, "caret.paraDown", false);
    }
    assert_eq!(v.paragraph_text(), "plain para");
    assert_eq!(v.list_kind(), None, "plain paragraph stays unlisted");
    assert!(
        indent_left(&v) > plain_indent + 10.0,
        "plain paragraph indented: {plain_indent} -> {}",
        indent_left(&v)
    );

    v.undo().unwrap();
    assert!(!v.can_undo(), "mixed indent was a single undo step");
    nav(&mut v, "caret.docStart", false);
    for para in 0..2 {
        assert_eq!(v.list_level(), Some(2), "paragraph {para} restored");
        assert_eq!(
            direct_numbering(&v),
            None,
            "paragraph {para} style-only again"
        );
        nav(&mut v, "caret.paraDown", false);
    }
    assert_eq!(v.paragraph_text(), "plain para");
    assert!(
        (indent_left(&v) - plain_indent).abs() < 0.1,
        "plain paragraph indent restored: {plain_indent} -> {}",
        indent_left(&v)
    );
    v.redo().unwrap();
    nav(&mut v, "caret.docStart", false);
    assert_eq!(v.list_level(), Some(3), "redo mixed indent");
}

#[test]
fn style_only_list_cap_and_floor_are_noops() {
    // Indent at the level-8 cap: nothing may change — in
    // particular normalization alone must not dirty the
    // document or record an undo step for a dead Tab.
    let mut v = style_only_view(8, "decimal");
    assert_eq!(v.list_level(), Some(8));
    let rev = v.revision();
    v.indent().unwrap();
    assert_eq!(v.list_level(), Some(8), "cap holds");
    assert_eq!(direct_numbering(&v), None, "no normalization residue");
    assert_eq!(v.revision(), rev, "capped indent bumps no revision");
    assert!(!v.dirty() && !v.can_undo(), "capped indent is not an edit");
    // Outdent from the cap still works.
    v.outdent().unwrap();
    assert_eq!(v.list_level(), Some(7));

    // Outdent at the level-0 floor: same total no-op.
    let mut v = style_only_view(0, "decimal");
    assert_eq!(v.list_level(), Some(0));
    let rev = v.revision();
    v.outdent().unwrap();
    assert_eq!(
        (v.list_kind(), v.list_level()),
        (Some(ListKind::Numbered), Some(0)),
        "floor keeps the item in its list"
    );
    assert_eq!(direct_numbering(&v), None, "no normalization residue");
    assert_eq!(v.revision(), rev, "floored outdent bumps no revision");
    assert!(
        !v.dirty() && !v.can_undo(),
        "floored outdent is not an edit"
    );
    // Indent from the floor still works.
    v.indent().unwrap();
    assert_eq!(v.list_level(), Some(1));
}

#[test]
fn style_only_list_enter_continues_and_empty_promotes_then_exits() {
    let mut v = style_only_view(2, "decimal");
    // Enter at the end of a style-only item continues the
    // list at the same nested level.
    nav(&mut v, "caret.end", false);
    v.new_paragraph().unwrap();
    assert_eq!(v.paragraph_text(), "");
    assert_eq!(
        (v.list_kind(), v.list_level()),
        (Some(ListKind::Numbered), Some(2)),
        "Enter continues style-only list at level 2"
    );
    v.insert_text("nested three").unwrap();
    assert_eq!(v.list_level(), Some(2));

    // Enter on the empty item promotes it a level at a
    // time, then exits the list at the top (Word behavior).
    nav(&mut v, "caret.end", false);
    v.new_paragraph().unwrap();
    assert_eq!(v.paragraph_text(), "");
    assert_eq!(v.list_level(), Some(2), "empty nested item");
    v.new_paragraph().unwrap();
    assert_eq!(v.list_level(), Some(1), "empty item promotes");
    v.new_paragraph().unwrap();
    assert_eq!(v.list_level(), Some(0), "empty item promotes to top");
    v.new_paragraph().unwrap();
    assert_eq!(v.list_kind(), None, "empty top item exits the list");
    assert_eq!(v.list_level(), None);
    v.insert_text("after list").unwrap();
    assert_eq!(v.list_kind(), None);
}

#[test]
fn style_only_list_edit_survives_save_reopen() {
    let dir = std::env::temp_dir().join(format!("wc-style-list-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let target = dir.join("nested.docx");
    let mut v = style_only_view(2, "decimal");
    v.indent().unwrap();
    assert_eq!(v.list_level(), Some(3));
    v.toggle_list(ListKind::Bullet).unwrap();
    assert_eq!(
        (v.list_kind(), v.list_level()),
        (Some(ListKind::Bullet), Some(3))
    );
    v.save_to(&target).unwrap();

    let mut reopened = DocumentView::open_path(&target).unwrap();
    nav(&mut reopened, "caret.docStart", false);
    assert_eq!(reopened.paragraph_text(), "nested one");
    assert_eq!(
        (reopened.list_kind(), reopened.list_level()),
        (Some(ListKind::Bullet), Some(3)),
        "converted nested item after reopen"
    );
    nav(&mut reopened, "caret.paraDown", false);
    assert_eq!(
        (reopened.list_kind(), reopened.list_level()),
        (Some(ListKind::Numbered), Some(2)),
        "untouched style-only item after reopen"
    );
    std::fs::remove_dir_all(&dir).ok();
}

// --- Defined visible levels only (Dot PR #27 round 2 P2) ---
//
// A numbering definition may carry fewer than nine levels,
// or a marker-less level next to a visible one. Indent/
// outdent must cap at the defined visible boundary without
// changing anything — the engine alone increments toward 8
// and the marker is lost. (The DOCX reader pads missing
// levels with defaults, so these tests truncate after
// opening to model a definition that arrives unpadded;
// they do not claim a DOCX import produces one.)

/// Keep only the first `levels` level definitions of the
/// fixture list, modelling an unpadded definition: deeper
/// levels then do not exist at all, which is the state the
/// cap must respect.
fn truncate_numbering_levels(v: &mut DocumentView, levels: usize) {
    std::sync::Arc::make_mut(&mut v.session.doc.numbering).abstracts[0]
        .levels
        .truncate(levels);
}

/// Resolved left indent of the caret paragraph.
fn indent_left(v: &DocumentView) -> f32 {
    let para = v.session.doc.para_at(&v.session.sel.focus).unwrap();
    v.session.doc.styles.resolve_para(&para.props).indent_left
}

#[test]
fn single_level_list_indent_caps_without_change() {
    // The (truncated, unpadded) definition carries level 0
    // only; level 1 does not exist, so Tab can never demote
    // the item.
    let mut v = fixture_view(
        r#"<w:p><w:pPr><w:pStyle w:val="NestedList"/></w:pPr><w:r><w:t>nested one</w:t></w:r></w:p><w:p><w:pPr><w:pStyle w:val="NestedList"/></w:pPr><w:r><w:t>nested two</w:t></w:r></w:p><w:p><w:r><w:t>plain para</w:t></w:r></w:p>"#,
        &nested_styles_xml(0),
        &numbering_xml(&["decimal"]),
        None,
    );
    truncate_numbering_levels(&mut v, 1);
    assert_eq!(
        (v.list_kind(), v.list_level()),
        (Some(ListKind::Numbered), Some(0))
    );
    assert_eq!(direct_numbering(&v), None, "fixture is style-only");
    nav(&mut v, "caret.docEnd", false);
    let plain_indent = indent_left(&v);
    nav(&mut v, "caret.docStart", false);

    let rev = v.revision();
    for _ in 0..3 {
        v.indent().unwrap();
        assert_eq!(
            (v.list_kind(), v.list_level()),
            (Some(ListKind::Numbered), Some(0)),
            "single-level item keeps its marker at level 0"
        );
    }
    v.outdent().unwrap();
    assert_eq!(v.list_level(), Some(0), "floor holds too");
    assert_eq!(direct_numbering(&v), None, "no normalization residue");
    assert_eq!(v.revision(), rev, "capped indent bumps no revision");
    assert!(!v.dirty() && !v.can_undo(), "capped indent is not an edit");

    // Mixed selection: the capped items stay at level 0 with
    // their marker while the plain paragraph indents — one
    // edit, one undo back to the exact style-only document.
    v.select_all().unwrap();
    v.indent().unwrap();
    nav(&mut v, "caret.docStart", false);
    for para in 0..2 {
        assert_eq!(
            (v.list_kind(), v.list_level()),
            (Some(ListKind::Numbered), Some(0)),
            "capped paragraph {para} keeps its marker"
        );
        assert_eq!(
            direct_numbering(&v),
            None,
            "capped paragraph {para} stays style-only in a mixed indent"
        );
        nav(&mut v, "caret.paraDown", false);
    }
    assert_eq!(v.paragraph_text(), "plain para");
    assert!(
        indent_left(&v) > plain_indent + 10.0,
        "plain paragraph indented"
    );
    v.undo().unwrap();
    assert!(!v.can_undo(), "mixed indent was a single undo step");
    nav(&mut v, "caret.docStart", false);
    for para in 0..2 {
        assert_eq!(v.list_level(), Some(0), "paragraph {para} restored");
        assert_eq!(
            direct_numbering(&v),
            None,
            "paragraph {para} style-only again"
        );
        nav(&mut v, "caret.paraDown", false);
    }
    assert!(
        (indent_left(&v) - plain_indent).abs() < 0.1,
        "plain paragraph indent restored"
    );
    v.redo().unwrap();
    nav(&mut v, "caret.docStart", false);
    assert_eq!(
        (v.list_kind(), v.list_level()),
        (Some(ListKind::Numbered), Some(0)),
        "redo keeps the capped marker"
    );
}

/// Painted glyph positions on page 0, grouped into lines by
/// baseline (top line first, glyphs left to right).
fn glyph_lines(v: &mut DocumentView) -> Vec<Vec<(u32, f32, f32)>> {
    let scene = v.scene(0).expect("scene");
    let mut glyphs: Vec<(u32, f32, f32)> = scene
        .glyph_runs()
        .flat_map(|run| run.glyphs.iter().copied())
        .collect();
    glyphs.sort_by(|a, b| a.2.total_cmp(&b.2).then(a.1.total_cmp(&b.1)));
    let mut lines: Vec<Vec<(u32, f32, f32)>> = Vec::new();
    for glyph in glyphs {
        match lines.last_mut() {
            Some(line) if (line[0].2 - glyph.2).abs() < 0.5 => line.push(glyph),
            _ => lines.push(vec![glyph]),
        }
    }
    lines
}

#[test]
fn mixed_indent_paints_and_hits_final_marker_immediately() {
    // Dot PR #27 round 3 P2: the engine layout cache is keyed
    // by session revision, so laying out while blocked items
    // were temporarily shifted and then restoring them
    // without invalidating that cache painted and hit-tested
    // the shifted marker. Immediately after a mixed indent —
    // no navigation, no further edit — the capped items must
    // paint their markers exactly where they were and
    // hit-test against that same geometry, while the plain
    // paragraph really moves.
    let mut v = fixture_view(
        r#"<w:p><w:pPr><w:pStyle w:val="NestedList"/></w:pPr><w:r><w:t>nested one</w:t></w:r></w:p><w:p><w:pPr><w:pStyle w:val="NestedList"/></w:pPr><w:r><w:t>nested two</w:t></w:r></w:p><w:p><w:r><w:t>plain para</w:t></w:r></w:p>"#,
        &nested_styles_xml(0),
        &numbering_xml(&["decimal"]),
        None,
    );
    truncate_numbering_levels(&mut v, 1);
    let lines_before = glyph_lines(&mut v);
    assert_eq!(lines_before.len(), 3, "two list lines + plain line");
    let (_, caret) = v.caret_rect().expect("caret at document start");
    // A point inside "nested" on the first line, and the
    // offset it hit-tests to before the command.
    let probe = (caret.x + 24.0, caret.y + caret.h / 2.0);
    let (_, para_before, offset_before) = v.hit_probe(0, probe.0, probe.1).expect("probe");
    assert_eq!(para_before, "nested one");
    assert!(offset_before > 0, "probe lands inside the text");

    v.select_all().unwrap();
    v.indent().unwrap();

    // Paint: capped lines (marker + text) glyph-for-glyph
    // where they were; the plain line moved right.
    let lines_after = glyph_lines(&mut v);
    assert_eq!(lines_after.len(), 3);
    for line in 0..2 {
        assert_eq!(
            lines_after[line].len(),
            lines_before[line].len(),
            "capped line {line} keeps its marker glyphs"
        );
        for (after, before) in lines_after[line].iter().zip(&lines_before[line]) {
            assert_eq!(after.0, before.0, "capped line {line} same glyph");
            assert!(
                (after.1 - before.1).abs() < 0.1 && (after.2 - before.2).abs() < 0.1,
                "capped line {line} glyph paints at final geometry: {after:?} vs {before:?}"
            );
        }
    }
    assert!(
        lines_after[2][0].1 > lines_before[2][0].1 + 10.0,
        "plain paragraph really indented"
    );

    // Hit geometry: the same point resolves to the same
    // paragraph offset as before the command, and the caret
    // at the document start sits at its pre-command x.
    let (_, para_after, offset_after) = v.hit_probe(0, probe.0, probe.1).expect("probe");
    assert_eq!(
        (para_after.as_str(), offset_after),
        (para_before.as_str(), offset_before),
        "hit-testing uses the final marker geometry"
    );
    nav(&mut v, "caret.docStart", false);
    let (_, caret_after) = v.caret_rect().expect("caret");
    assert!(
        (caret_after.x - caret.x).abs() < 0.1 && (caret_after.y - caret.y).abs() < 0.1,
        "caret geometry is final, not the temporary shift: {caret_after:?} vs {caret:?}"
    );
}

#[test]
fn marker_less_adjacent_level_blocks_indent_and_outdent() {
    // Levels: 0 numbered, 1 marker-less, 2 numbered. Neither
    // visible level may move into the marker-less one, and
    // level 2 may not climb into the undefined level 3.
    for (level, shift) in [(0u8, "indent"), (2, "outdent"), (2, "indent")] {
        let mut v = fixture_view(
            r#"<w:p><w:pPr><w:pStyle w:val="NestedList"/></w:pPr><w:r><w:t>nested one</w:t></w:r></w:p><w:p><w:r><w:t>plain para</w:t></w:r></w:p>"#,
            &nested_styles_xml(level),
            &numbering_xml(&["decimal", "none", "decimal"]),
            None,
        );
        truncate_numbering_levels(&mut v, 3);
        assert_eq!(
            (v.list_kind(), v.list_level()),
            (Some(ListKind::Numbered), Some(level))
        );
        let rev = v.revision();
        match shift {
            "indent" => v.indent().unwrap(),
            _ => v.outdent().unwrap(),
        }
        assert_eq!(
            (v.list_kind(), v.list_level()),
            (Some(ListKind::Numbered), Some(level)),
            "{shift} from level {level} keeps its marker"
        );
        assert_eq!(direct_numbering(&v), None, "no normalization residue");
        assert_eq!(v.revision(), rev, "blocked {shift} bumps no revision");
        assert!(
            !v.dirty() && !v.can_undo(),
            "blocked {shift} is not an edit"
        );
    }

    // A marker-less paragraph next to a plain one: the
    // toolbar reports no list, so Indent must not silently
    // level-shift its direct numbering into a visible level
    // while the plain paragraph indents.
    let mut v = fixture_view(
        r#"<w:p><w:pPr><w:numPr><w:ilvl w:val="1"/><w:numId w:val="7"/></w:numPr></w:pPr><w:r><w:t>markerless</w:t></w:r></w:p><w:p><w:r><w:t>plain para</w:t></w:r></w:p>"#,
        &nested_styles_xml(0),
        &numbering_xml(&["decimal", "none", "decimal"]),
        None,
    );
    truncate_numbering_levels(&mut v, 3);
    assert_eq!(v.list_kind(), None, "marker-less level shows no list");
    assert_eq!(direct_numbering(&v), Some((7, 1)));
    let rev = v.revision();
    v.indent().unwrap();
    assert_eq!(direct_numbering(&v), Some((7, 1)), "no silent level shift");
    assert_eq!(v.revision(), rev, "blocked indent bumps no revision");
    assert!(!v.dirty() && !v.can_undo(), "blocked indent is not an edit");

    nav(&mut v, "caret.docEnd", false);
    let plain_indent = indent_left(&v);
    v.select_all().unwrap();
    v.indent().unwrap();
    nav(&mut v, "caret.docStart", false);
    assert_eq!(v.paragraph_text(), "markerless");
    assert_eq!(v.list_kind(), None, "still marker-less after mixed indent");
    assert_eq!(
        direct_numbering(&v),
        Some((7, 1)),
        "marker-less numbering unchanged by mixed indent"
    );
    nav(&mut v, "caret.paraDown", false);
    assert!(
        indent_left(&v) > plain_indent + 10.0,
        "plain paragraph indented"
    );
    v.undo().unwrap();
    assert!(!v.can_undo(), "mixed indent was a single undo step");
    nav(&mut v, "caret.docStart", false);
    assert_eq!(direct_numbering(&v), Some((7, 1)), "undo keeps numbering");
    nav(&mut v, "caret.paraDown", false);
    assert!(
        (indent_left(&v) - plain_indent).abs() < 0.1,
        "undo restores plain indent"
    );
    v.redo().unwrap();
    nav(&mut v, "caret.docStart", false);
    assert_eq!(
        direct_numbering(&v),
        Some((7, 1)),
        "redo does not resurrect a level shift"
    );
}

// --- Protected documents (Dot PR #27 round 2 P1) ---
//
// Normalization must not write outside an editable
// exception: a mixed selection of an editable paragraph and
// a protected style-only item at its cap used to succeed
// (the engine left the capped item unchanged against the
// already-normalized baseline) and retain direct numbering
// on the protected paragraph.

pub(super) fn read_only_settings() -> String {
    format!(
        r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?><w:settings {W_NS}><w:documentProtection w:edit="readOnly" w:enforcement="1"/></w:settings>"#
    )
}

#[test]
fn protected_mixed_selection_refuses_without_leaking_normalization() {
    // Paragraph 1 is inside the editable exception (the
    // range runs through its mark and ends at the start of
    // paragraph 2); paragraph 2 is a protected style-only
    // item at the level-8 cap; paragraph 3 is protected
    // plain text.
    let mut v = fixture_view(
        r#"<w:p><w:permStart w:id="1" w:edGrp="everyone"/><w:r><w:t>editable plain</w:t></w:r></w:p><w:p><w:pPr><w:pStyle w:val="NestedList"/></w:pPr><w:permEnd w:id="1"/><w:r><w:t>protected nested</w:t></w:r></w:p><w:p><w:r><w:t>protected plain</w:t></w:r></w:p>"#,
        &nested_styles_xml(8),
        &numbering_xml(&["decimal"; 9]),
        Some(&read_only_settings()),
    );
    assert_eq!(
        v.session.doc.settings.protection.as_deref(),
        Some("readOnly"),
        "fixture protection imported"
    );
    assert_eq!(v.paragraph_text(), "editable plain");
    assert_eq!(v.list_kind(), None);
    let editable_indent = indent_left(&v);

    // Arrange a redo step: indenting the editable paragraph
    // alone is allowed, then undo it.
    v.indent().unwrap();
    assert!(
        indent_left(&v) > editable_indent + 10.0,
        "editable paragraph indents inside the exception"
    );
    v.undo().unwrap();
    assert!(!v.can_undo() && v.can_redo(), "redo arranged");
    assert!(
        (indent_left(&v) - editable_indent).abs() < 0.1,
        "undo restores editable indent"
    );

    // Select the editable paragraph and the protected
    // capped item, then indent: the editable half could
    // move and the capped half would not change under the
    // engine, so only the normalization guard can refuse
    // this — without mutating anything at all.
    nav(&mut v, "caret.docStart", false);
    nav(&mut v, "caret.paraDown", true);
    nav(&mut v, "caret.end", true);
    let selected = v.selected_text();
    let rev = v.revision();
    let dirty = v.dirty();
    let err = v.indent().unwrap_err();
    assert!(
        err.contains("only the editable regions"),
        "refusal names the protection: {err}"
    );
    assert_eq!(v.revision(), rev, "refused indent bumps no revision");
    assert_eq!(v.dirty(), dirty, "refused indent keeps dirty state");
    assert!(
        !v.can_undo() && v.can_redo(),
        "refused indent leaves undo/redo untouched"
    );
    assert_eq!(v.selected_text(), selected, "selection untouched");

    nav(&mut v, "caret.docStart", false);
    assert_eq!(v.paragraph_text(), "editable plain");
    assert!(
        (indent_left(&v) - editable_indent).abs() < 0.1,
        "editable paragraph unchanged by refused indent"
    );
    nav(&mut v, "caret.paraDown", false);
    assert_eq!(v.paragraph_text(), "protected nested");
    assert_eq!(
        (v.list_kind(), v.list_level()),
        (Some(ListKind::Numbered), Some(8)),
        "protected item keeps its style list"
    );
    assert_eq!(
        direct_numbering(&v),
        None,
        "no normalization leaked onto the protected paragraph"
    );
    nav(&mut v, "caret.paraDown", false);
    assert_eq!(v.paragraph_text(), "protected plain");
    assert_eq!(direct_numbering(&v), None);

    // The arranged redo still applies exactly the editable
    // indent, and undoing it still leaves the protected
    // paragraph style-only.
    v.redo().unwrap();
    nav(&mut v, "caret.docStart", false);
    assert!(
        indent_left(&v) > editable_indent + 10.0,
        "redo reapplies the editable indent"
    );
    nav(&mut v, "caret.paraDown", false);
    assert_eq!(direct_numbering(&v), None, "redo leaks no normalization");
    v.undo().unwrap();
    nav(&mut v, "caret.docStart", false);
    nav(&mut v, "caret.paraDown", false);
    assert_eq!(v.paragraph_text(), "protected nested");
    assert_eq!(direct_numbering(&v), None, "undo leaks no normalization");
    assert!(v.can_redo(), "redo survives the refused edit");

    // Converting the protected item alone is refused the
    // same way, redo stack included.
    let rev = v.revision();
    let err = v.toggle_list(ListKind::Bullet).unwrap_err();
    assert!(
        err.contains("only the editable regions"),
        "convert refusal names the protection: {err}"
    );
    assert_eq!(v.revision(), rev, "refused convert bumps no revision");
    assert_eq!(
        (v.list_kind(), v.list_level()),
        (Some(ListKind::Numbered), Some(8)),
        "protected item unchanged by refused convert"
    );
    assert_eq!(direct_numbering(&v), None, "no normalization residue");
    assert!(v.can_redo(), "refused convert keeps redo");
}

#[test]
fn protected_exception_inside_normalization_still_works() {
    // The style-only item itself is inside the exception
    // (the range runs through its mark), so indenting it is
    // a normal one-undo edit; the guard is not a blanket
    // refusal of protected documents.
    let mut v = fixture_view(
        r#"<w:p><w:pPr><w:pStyle w:val="NestedList"/></w:pPr><w:permStart w:id="1" w:edGrp="everyone"/><w:r><w:t>editable nested</w:t></w:r></w:p><w:p><w:permEnd w:id="1"/><w:r><w:t>protected plain</w:t></w:r></w:p>"#,
        &nested_styles_xml(2),
        &numbering_xml(&["decimal"; 9]),
        Some(&read_only_settings()),
    );
    assert_eq!(
        v.session.doc.settings.protection.as_deref(),
        Some("readOnly")
    );
    assert_eq!(
        (v.list_kind(), v.list_level()),
        (Some(ListKind::Numbered), Some(2))
    );
    assert_eq!(direct_numbering(&v), None, "fixture is style-only");

    v.indent().unwrap();
    assert_eq!(v.list_level(), Some(3), "indent inside the exception");
    assert_eq!(direct_numbering(&v), Some((7, 3)));
    nav(&mut v, "caret.paraDown", false);
    assert_eq!(v.paragraph_text(), "protected plain");
    assert_eq!(direct_numbering(&v), None, "protected paragraph untouched");
    nav(&mut v, "caret.paraUp", false);

    v.undo().unwrap();
    assert_eq!(v.list_level(), Some(2), "undo indent inside exception");
    assert_eq!(direct_numbering(&v), None, "undo removes normalization");
    assert!(!v.can_undo(), "indent was a single undo step");
    v.redo().unwrap();
    assert_eq!(v.list_level(), Some(3), "redo indent inside exception");
}

#[test]
fn refused_list_acts_keep_autocap_pronoun_continuation() {
    // Batch 75 (the batch-68 class): the AutoCorrect
    // continuation behind an auto-capitalised `I ` —
    // Backspace restores the lowercase `i` the user
    // typed — is engine-private state no snapshot
    // covers. Running a protected bullet/numbered
    // toggle, indent, or outdent into the guard (and,
    // on the normalization path, rolling back)
    // cleared it, so a refusal that changed nothing
    // ate the reversal and the Backspace after it
    // left `I` standing. The guard's refusal is now
    // asked for at the standing selection before
    // anything runs — on the plain path beside a
    // formatting-limited document's refusal in the
    // engine's own order and wording, on the
    // normalization path after the normalization
    // guard — so no command runs, no snapshot
    // restores, and the reversal survives every act.
    let mut v = view("Tail");
    nav(&mut v, "caret.docStart", false);
    v.insert_text("i").unwrap();
    v.insert_text(" ").unwrap();
    assert_eq!(
        v.paragraph_text(),
        "I Tail",
        "AutoCorrect capitalised the pronoun"
    );
    let selection = v.paragraph_selection_bytes();
    let saved = v.save_selection();
    let redo = v.can_redo();
    let dirty = v.dirty();
    let undo = v.can_undo();
    let content = v.content_revision();
    let paint = v.paint_generation();
    let edits = v.edits_since_save();
    v.session.also_selected = vec![Pos::body(0, 0)];
    v.session.doc.settings.protection = Some("readOnly".into());
    for (command, err) in [
        ("para.bullets", v.toggle_list(ListKind::Bullet).unwrap_err()),
        (
            "para.numbering",
            v.toggle_list(ListKind::Numbered).unwrap_err(),
        ),
        ("para.indent", v.indent().unwrap_err()),
        ("para.outdent", v.outdent().unwrap_err()),
    ] {
        assert!(
            err.contains(command) && err.contains("protected"),
            "{command}: {err}"
        );
    }
    // Formatting limited to the document's styles:
    // every list act is `para.*` direct formatting
    // the engine refuses, in its wording, before it
    // runs.
    v.session.doc.settings.protection = Some("none".into());
    v.session.doc.settings.protect_formatting = true;
    for (command, err) in [
        ("para.bullets", v.toggle_list(ListKind::Bullet).unwrap_err()),
        (
            "para.numbering",
            v.toggle_list(ListKind::Numbered).unwrap_err(),
        ),
        ("para.indent", v.indent().unwrap_err()),
        ("para.outdent", v.outdent().unwrap_err()),
    ] {
        assert!(
            err.contains(command) && err.contains("formatting is limited to the document's styles"),
            "{command}: {err}"
        );
    }
    assert_eq!(v.list_kind(), None, "no list landed");
    assert_eq!(v.paragraph_text(), "I Tail", "refusals edit nothing");
    assert_eq!(
        v.paragraph_selection_bytes(),
        selection,
        "refusals leave the caret where they found it"
    );
    assert_eq!(v.save_selection(), saved, "saved selection stays exact");
    assert_eq!(v.can_redo(), redo, "refusals keep redo");
    assert_eq!(v.dirty(), dirty, "refusals keep dirty");
    assert_eq!(v.can_undo(), undo, "refusals keep undo");
    assert_eq!(v.content_revision(), content, "refusals bump nothing");
    assert_eq!(v.paint_generation(), paint, "refusals repaint nothing");
    assert_eq!(v.edits_since_save(), edits, "refusals save-count nothing");
    assert_eq!(
        v.session.also_selected,
        vec![Pos::body(0, 0)],
        "the secondary selection stands through the refusals"
    );
    v.session.also_selected.clear();
    v.session.doc.settings.protection = None;
    v.session.doc.settings.protect_formatting = false;
    // The consumer: Backspace over the space after
    // `I` restores the typed lowercase.
    v.backspace().unwrap();
    assert_eq!(
        v.paragraph_text(),
        "iTail",
        "the lowercase-i reversal survives the refused list acts"
    );

    // The style-only normalization path refuses the
    // same way: the normalization guard names the
    // editable regions before any direct numbering
    // is written, and the reversal survives it too.
    let mut v = style_only_view(2, "decimal");
    v.insert_text("i").unwrap();
    v.insert_text(" ").unwrap();
    assert_eq!(v.paragraph_text(), "I nested one");
    assert_eq!(direct_numbering(&v), None, "fixture is style-only");
    let content = v.content_revision();
    v.session.doc.settings.protection = Some("readOnly".into());
    for err in [
        v.indent().unwrap_err(),
        v.outdent().unwrap_err(),
        v.toggle_list(ListKind::Bullet).unwrap_err(),
        v.toggle_list(ListKind::Numbered).unwrap_err(),
    ] {
        assert!(
            err.contains("only the editable regions"),
            "refusal names the protection: {err}"
        );
    }
    assert_eq!(direct_numbering(&v), None, "no normalization leaked");
    assert_eq!(
        (v.list_kind(), v.list_level()),
        (Some(ListKind::Numbered), Some(2)),
        "the style list stands"
    );
    assert_eq!(v.content_revision(), content, "refusals bump nothing");
    v.session.doc.settings.protection = None;
    v.backspace().unwrap();
    assert_eq!(
        v.paragraph_text(),
        "inested one",
        "the reversal survives the refused normalization acts"
    );
}
