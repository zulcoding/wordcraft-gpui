//! Batch 12 rich font tests: Latin and East Asian family /
//! size / color through the bridge API the GPUI toolbar
//! uses, on real engine documents — every mutation is an
//! engine command (`format.font` `name` / `eastAsia`,
//! `format.size`, `format.growFont`, `format.shrinkFont`,
//! `format.color`), never reimplemented here, so the
//! script-specific slots, pending-vs-inside-word caret
//! targeting, mixed state, undo grouping, the protected
//! guard, and .docx round-trip are the engine's own.

use super::style_list_tests::{fixture_view, nested_styles_xml, numbering_xml, read_only_settings};
use super::*;
use wordcraft_engine::doc::Document;

fn view(text: &str) -> DocumentView {
    let mut v = DocumentView::from_session(Session::new(Document::from_text(text)), "font".into());
    v.nav("caret.docStart", false).unwrap();
    v
}

/// Select byte range `start..end` of the caret paragraph.
fn select(v: &mut DocumentView, start: usize, end: usize) {
    v.set_paragraph_selection_bytes(start, end);
    assert_eq!(v.paragraph_selection_bytes(), (start, end));
}

#[test]
fn batch479_underline_color_selection_auto_mixed_and_undo() {
    let mut v = view("alpha beta");
    select(&mut v, 0, 5);
    v.toggle_underline().unwrap();
    v.set_font_color(FontColor::Rgb(0x0070C0)).unwrap();
    assert!(v.set_underline_color(FontColor::Rgb(0xC00000)).unwrap());
    assert_eq!(
        v.font_state().underline_color,
        Some(FontColor::Rgb(0xC00000))
    );
    assert_eq!(v.font_state().color, Some(FontColor::Rgb(0x0070C0)));
    assert_eq!(v.selected_text(), "alpha");
    assert_eq!(v.paragraph_text(), "alpha beta");
    v.undo().unwrap();
    assert_eq!(v.font_state().underline_color, Some(FontColor::Auto));
    assert!(v.format_state().underline);
    assert_eq!(v.font_state().color, Some(FontColor::Rgb(0x0070C0)));
    v.redo().unwrap();
    select(&mut v, 5, 10);
    assert_eq!(v.font_state().underline_color, Some(FontColor::Auto));
    assert_eq!(v.font_state().color, Some(FontColor::Auto));
    v.select_all().unwrap();
    assert_eq!(v.font_state().underline_color, None);
    select(&mut v, 0, 5);
    let rev = v.revision();
    assert!(v.set_underline_color(FontColor::Rgb(0x1000000)).is_err());
    assert_eq!(v.revision(), rev);
    assert_eq!(
        v.font_state().underline_color,
        Some(FontColor::Rgb(0xC00000))
    );
    assert!(v.set_underline_color(FontColor::Auto).unwrap());
    assert_eq!(v.font_state().underline_color, Some(FontColor::Auto));
    assert_eq!(v.font_state().color, Some(FontColor::Rgb(0x0070C0)));
    v.undo().unwrap();
    assert_eq!(
        v.font_state().underline_color,
        Some(FontColor::Rgb(0xC00000))
    );
}

#[test]
fn font_apply_selection_state_and_undo_redo() {
    let mut v = view("alpha beta");
    v.select_all().unwrap();
    let before = v.font_state();
    assert!(before.family.is_some(), "uniform family reported");
    assert!(before.size.is_some(), "uniform size reported");
    assert_eq!(before.color, Some(FontColor::Auto));

    v.set_font_family("Georgia").unwrap();
    v.set_font_size(18.0).unwrap();
    v.set_font_color(FontColor::Rgb(0xC0_0000)).unwrap();
    assert_eq!(
        v.font_state(),
        FontState {
            family: Some("Georgia".into()),
            east_asian_family: None,
            east_asian_named: false,
            size: Some(18.0),
            color: Some(FontColor::Rgb(0xC0_0000)),
            underline_color: Some(FontColor::Auto),
        }
    );
    assert_eq!(v.selected_text(), "alpha beta", "selection survives");
    assert!(v.dirty() && v.can_undo() && !v.can_redo());

    // Each toolbar action is its own undo step, in reverse.
    v.undo().unwrap();
    assert_eq!(v.font_state().color, Some(FontColor::Auto));
    assert_eq!(v.font_state().size, Some(18.0), "size step untouched");
    v.undo().unwrap();
    assert_eq!(v.font_state().size, before.size);
    assert_eq!(v.font_state().family.as_deref(), Some("Georgia"));
    v.undo().unwrap();
    assert_eq!(v.font_state(), before, "all three steps undone");
    assert!(!v.can_undo() && v.can_redo());

    v.redo().unwrap();
    v.redo().unwrap();
    v.redo().unwrap();
    assert_eq!(
        v.font_state(),
        FontState {
            family: Some("Georgia".into()),
            east_asian_family: None,
            east_asian_named: false,
            size: Some(18.0),
            color: Some(FontColor::Rgb(0xC0_0000)),
            underline_color: Some(FontColor::Auto),
        },
        "redo reapplies family, size, and color"
    );

    // Auto is an explicit choice back, not a missing value.
    v.set_font_color(FontColor::Auto).unwrap();
    assert_eq!(v.font_state().color, Some(FontColor::Auto));
    v.undo().unwrap();
    assert_eq!(v.font_state().color, Some(FontColor::Rgb(0xC0_0000)));
}

#[test]
fn font_mixed_selection_reports_none_per_field() {
    let mut v = view("alpha beta");
    select(&mut v, 0, 5);
    v.set_font_family("Georgia").unwrap();
    v.set_font_size(20.0).unwrap();
    v.set_font_color(FontColor::Rgb(0x00_00FF)).unwrap();

    // Whole line: every field differs across the two words,
    // so every field is mixed — never the first run's value.
    v.select_all().unwrap();
    assert_eq!(
        v.font_state(),
        FontState {
            underline_color: Some(FontColor::Auto),
            ..FontState::default()
        },
        "other fields mixed"
    );

    // Unifying one field leaves the others honestly mixed.
    v.set_font_size(14.0).unwrap();
    let st = v.font_state();
    assert_eq!(st.size, Some(14.0));
    assert_eq!(st.family, None, "family still mixed");
    assert_eq!(st.color, None, "color still mixed");

    // The stepper moves a uniform size along FONT_SIZES.
    v.grow_font().unwrap();
    assert_eq!(v.font_state().size, Some(16.0));
    v.shrink_font().unwrap();
    assert_eq!(v.font_state().size, Some(14.0));
    v.undo().unwrap();
    assert_eq!(v.font_state().size, Some(16.0), "undo the shrink");
}

#[test]
fn font_stepper_mixed_sizes_step_per_run() {
    let mut v = view("alpha beta");
    select(&mut v, 0, 5);
    v.set_font_size(10.0).unwrap();
    select(&mut v, 6, 10);
    v.set_font_size(20.0).unwrap();

    // Grow on the mixed selection: 10 -> 10.5 and 20 -> 22,
    // each run from its own size, not flattened to one.
    v.select_all().unwrap();
    assert_eq!(v.font_state().size, None, "mixed before grow");
    v.grow_font().unwrap();
    select(&mut v, 0, 5);
    assert_eq!(v.font_state().size, Some(10.5));
    select(&mut v, 6, 10);
    assert_eq!(v.font_state().size, Some(22.0));

    v.select_all().unwrap();
    v.shrink_font().unwrap();
    select(&mut v, 0, 5);
    assert_eq!(v.font_state().size, Some(10.0), "shrink reverses grow");
    select(&mut v, 6, 10);
    assert_eq!(v.font_state().size, Some(20.0));
}

#[test]
fn font_stepper_at_size_bounds_reports_no_change() {
    // Batch 193: shrink at the 1pt floor (and
    // grow at the 1638pt ceiling) returns Ok
    // from the engine yet changes nothing
    // rendered; the shell gates its caret
    // reveal on this bool, like the explicit
    // picks of batch 185.
    let mut v = view("alpha beta");
    v.select_all().unwrap();
    assert!(v.set_font_size(1.0).unwrap());
    assert_eq!(v.font_state().size, Some(1.0));
    assert!(!v.shrink_font().unwrap(), "shrink at floor");
    assert_eq!(v.font_state().size, Some(1.0));
    assert!(v.grow_font().unwrap(), "grow off floor");
    assert_eq!(v.font_state().size, Some(8.0));

    assert!(v.set_font_size(1638.0).unwrap());
    assert!(!v.grow_font().unwrap(), "grow at ceiling");
    assert_eq!(v.font_state().size, Some(1638.0));
    assert!(v.shrink_font().unwrap(), "shrink off ceiling");
    assert_eq!(v.font_state().size, Some(72.0));
}

#[test]
fn font_pending_caret_format_inherited_by_typing() {
    let mut v = view("plain");
    let original = v.font_state();
    assert!(!v.has_selection(), "collapsed caret at start");

    // Pending format: no text changes yet, toolbar state
    // already shows what typing will produce.
    v.set_font_family("Georgia").unwrap();
    v.set_font_size(24.0).unwrap();
    v.set_font_color(FontColor::Rgb(0x00_70C0)).unwrap();
    assert_eq!(v.paragraph_text(), "plain", "pending edits no text");
    assert_eq!(
        v.font_state(),
        FontState {
            family: Some("Georgia".into()),
            east_asian_family: None,
            east_asian_named: false,
            size: Some(24.0),
            color: Some(FontColor::Rgb(0x00_70C0)),
            underline_color: Some(FontColor::Auto),
        },
        "pending state at collapsed caret"
    );

    v.insert_text("X").unwrap();
    assert_eq!(v.paragraph_text(), "Xplain");
    select(&mut v, 0, 1);
    assert_eq!(
        v.font_state(),
        FontState {
            family: Some("Georgia".into()),
            east_asian_family: None,
            east_asian_named: false,
            size: Some(24.0),
            color: Some(FontColor::Rgb(0x00_70C0)),
            underline_color: Some(FontColor::Auto),
        },
        "typed text inherits pending format"
    );
    // The pre-existing text keeps its own format.
    select(&mut v, 1, 6);
    assert_eq!(v.font_state(), original);

    // Empty paragraph: pending size shows on the mark and
    // the first typed text takes it.
    v.nav("caret.docEnd", false).unwrap();
    v.new_paragraph().unwrap();
    v.set_font_size(28.0).unwrap();
    assert_eq!(v.font_state().size, Some(28.0));
    v.insert_text("Big").unwrap();
    select(&mut v, 0, 3);
    assert_eq!(v.font_state().size, Some(28.0));
}

#[test]
fn font_invalid_inputs_refuse_without_mutation() {
    let mut v = view("alpha beta");
    v.select_all().unwrap();
    let before = v.font_state();
    let rev = v.revision();

    for size in [0.0, -4.0, f32::NAN, f32::INFINITY, 1639.0] {
        assert!(v.set_font_size(size).is_err(), "size {size} refused");
    }
    for family in ["", "   ", &"x".repeat(129)] {
        assert!(v.set_font_family(family).is_err(), "family refused");
        assert!(
            v.set_east_asian_font_family(family).is_err(),
            "East Asian family refused"
        );
    }
    assert!(v.set_font_color(FontColor::Rgb(0x100_0000)).is_err());

    assert_eq!(v.revision(), rev, "no revision bump on refusal");
    assert!(!v.dirty(), "refusals do not dirty");
    assert!(!v.can_undo(), "refusals record no undo step");
    assert_eq!(v.font_state(), before, "state unchanged");
    assert_eq!(v.selected_text(), "alpha beta");
}

#[test]
fn font_families_document_first_then_available_unique() {
    use std::sync::Arc;
    use wordcraft_engine::doc::{Block, CharProps, Paragraph, PartKind};

    let mut doc = Document::from_text("alpha beta");
    // A shown header's family is a document font; an
    // unreferenced (hidden) header part's is not.
    let para = |text: &str, family: &str| {
        vec![Arc::new(Block::Para(Paragraph::with_text(
            text,
            CharProps {
                font: Some(family.into()),
                ..Default::default()
            },
        )))]
    };
    let shown = doc.add_part(PartKind::Header, para("head", "ShownHeaderFont"));
    doc.last_section.headers.default = Some(shown);
    doc.add_part(PartKind::Header, para("hidden", "HiddenHeaderFont"));
    let mut v = DocumentView::from_session(Session::new(doc), "families".into());
    v.nav("caret.docStart", false).unwrap();
    select(&mut v, 0, 5);
    v.set_font_family("Georgia").unwrap();

    let rev = v.revision();
    let families = v.font_families();
    assert!(
        families.document.iter().any(|f| f == "Georgia"),
        "applied family listed: {:?}",
        families.document
    );
    assert!(
        families.document.iter().any(|f| f == "ShownHeaderFont"),
        "shown header family listed: {:?}",
        families.document
    );
    assert!(
        !families.document.iter().any(|f| f == "HiddenHeaderFont"),
        "hidden part family not a document font: {:?}",
        families.document
    );
    assert!(
        !families.available.is_empty(),
        "engine lists available families"
    );
    // No family appears twice within either menu: each
    // menu's document section plus its own available
    // section is duplicate-free (dedupe is per menu, so a
    // family may still appear once in each menu).
    for (menu, document, available) in [
        ("Latin", &families.document, &families.available),
        (
            "East Asian",
            &families.document_east_asian,
            &families.available_east_asian,
        ),
    ] {
        let mut seen: Vec<String> = Vec::new();
        for family in document.iter().chain(available) {
            let key = family.to_lowercase();
            assert!(
                !seen.contains(&key),
                "duplicate family {family} in {menu} menu"
            );
            seen.push(key);
        }
    }
    // Listing is read-only.
    assert_eq!(v.revision(), rev, "listing bumps no revision");
    assert!(v.can_undo(), "only the Georgia edit is undoable");
    v.undo().unwrap();
    assert!(!v.can_undo(), "listing recorded no undo step");
}

#[test]
fn font_families_available_deduped_per_menu_opposite_slot_installed() {
    // Dot PR #29 r2 P2: dedupe is per menu, separately. An
    // installed family the document uses in one slot only
    // must remain selectable — exactly once — in the other
    // slot's menu (under "All fonts"), in both directions.
    // A shared available list deduped against both slots
    // dropped it from the opposite menu entirely.
    use std::sync::Arc;
    use wordcraft_engine::doc::{Block, CharProps, Paragraph};

    // An installed family in neither document list of a
    // plain document, taken from the engine's own listing
    // so the test holds on any machine/CI font set.
    let mut probe = view("alpha beta");
    let listed = probe.font_families();
    let installed = listed
        .available
        .iter()
        .find(|f| {
            listed
                .available_east_asian
                .iter()
                .any(|g| g.eq_ignore_ascii_case(f))
        })
        .expect("engine lists an installed family for both menus")
        .clone();

    let count = |list: &[String]| {
        list.iter()
            .filter(|f| f.eq_ignore_ascii_case(&installed))
            .count()
    };
    // A document whose only run uses `installed` in exactly
    // one slot, as an opened .docx would carry it (built
    // directly, so Word's "Latin pick of an East Asian face
    // also sets the East Asian slot" rule cannot put it in
    // both slots and mask the opposite-menu assertion).
    let families_for = |props: CharProps| {
        let mut doc = Document::from_text("alpha beta");
        doc.body = vec![Arc::new(Block::Para(Paragraph::with_text(
            "alpha beta",
            props,
        )))];
        let mut v = DocumentView::from_session(Session::new(doc), "families".into());
        v.font_families()
    };

    // East Asian slot only: once in the East Asian menu
    // (document section, not duplicated as available) and
    // still exactly once in the Latin menu (available
    // section, not a Latin document font).
    let families = families_for(CharProps {
        font_ea: Some(installed.clone()),
        ..Default::default()
    });
    assert_eq!(
        count(&families.document_east_asian),
        1,
        "East Asian document section: {:?}",
        families.document_east_asian
    );
    assert_eq!(
        count(&families.available_east_asian),
        0,
        "not duplicated in its own menu's available section"
    );
    assert_eq!(
        count(&families.document),
        0,
        "not a Latin document font: {:?}",
        families.document
    );
    assert_eq!(
        count(&families.available),
        1,
        "installed East Asian-only family remains selectable exactly once as Latin"
    );

    // Latin slot only: the mirror image.
    let families = families_for(CharProps {
        font: Some(installed.clone()),
        ..Default::default()
    });
    assert_eq!(
        count(&families.document),
        1,
        "Latin document section: {:?}",
        families.document
    );
    assert_eq!(
        count(&families.available),
        0,
        "not duplicated in its own menu's available section"
    );
    assert_eq!(
        count(&families.document_east_asian),
        0,
        "not an East Asian document font: {:?}",
        families.document_east_asian
    );
    assert_eq!(
        count(&families.available_east_asian),
        1,
        "installed Latin-only family remains selectable exactly once as East Asian"
    );
}

#[test]
fn font_protected_guard_refuses_and_editable_region_works() {
    // Paragraph 1 is inside the editable exception; the
    // rest is protected (same fixture shape as batch 10).
    let mut v = fixture_view(
        r#"<w:p><w:permStart w:id="1" w:edGrp="everyone"/><w:r><w:t>editable plain</w:t></w:r></w:p><w:p><w:permEnd w:id="1"/><w:r><w:t>protected plain</w:t></w:r></w:p>"#,
        &nested_styles_xml(0),
        &numbering_xml(&["decimal"; 9]),
        Some(&read_only_settings()),
    );
    assert_eq!(
        v.session.doc.settings.protection.as_deref(),
        Some("readOnly"),
        "fixture protection imported"
    );

    // Mixed selection spanning the protected paragraph:
    // every font action refuses with no mutation at all.
    v.select_all().unwrap();
    let before = v.font_state();
    let rev = v.revision();
    assert!(v.set_font_family("Georgia").is_err());
    assert!(v.set_east_asian_font_family("SimSun").is_err());
    assert!(v.set_font_size(20.0).is_err());
    assert!(v.set_font_color(FontColor::Rgb(0xFF_0000)).is_err());
    assert!(v.grow_font().is_err());
    assert!(v.shrink_font().is_err());
    assert_eq!(v.revision(), rev, "refused font edits bump nothing");
    assert!(!v.dirty() && !v.can_undo());
    assert_eq!(v.font_state(), before, "protected state unchanged");

    // Inside the editable exception the same actions work,
    // and the protected paragraph keeps its format.
    v.nav("caret.docStart", false).unwrap();
    select(&mut v, 0, 8);
    v.set_font_color(FontColor::Rgb(0xC0_0000)).unwrap();
    v.set_font_size(16.0).unwrap();
    assert_eq!(v.font_state().color, Some(FontColor::Rgb(0xC0_0000)));
    assert_eq!(v.font_state().size, Some(16.0));
    v.nav("caret.paraDown", false).unwrap();
    select(&mut v, 0, 9);
    assert_eq!(
        v.font_state().color,
        Some(FontColor::Auto),
        "protected paragraph untouched by editable-region edit"
    );
    // One undo per action, both inside the exception.
    v.undo().unwrap();
    v.undo().unwrap();
    assert!(!v.can_undo());
}

#[test]
fn font_save_reopen_round_trip() {
    let dir = super::test_support::temp_dir("font-test");
    let target = dir.join("font.docx");

    let mut v = view("alpha beta");
    select(&mut v, 0, 5);
    v.set_font_family("Georgia").unwrap();
    v.set_font_size(18.0).unwrap();
    v.set_font_color(FontColor::Rgb(0xC0_0000)).unwrap();
    v.save_to(&target).unwrap();
    assert!(!v.dirty());

    let mut reopened = DocumentView::open_path(&target).unwrap();
    reopened.nav("caret.docStart", false).unwrap();
    select(&mut reopened, 0, 5);
    assert_eq!(
        reopened.font_state(),
        FontState {
            family: Some("Georgia".into()),
            east_asian_family: None,
            east_asian_named: false,
            size: Some(18.0),
            color: Some(FontColor::Rgb(0xC0_0000)),
            underline_color: Some(FontColor::Auto),
        },
        "family/size/color survive save/reopen"
    );
    // The unformatted word still differs: mixed overall.
    reopened.select_all().unwrap();
    assert_eq!(
        reopened.font_state(),
        FontState {
            underline_color: Some(FontColor::Auto),
            ..FontState::default()
        }
    );
}

#[test]
fn font_mixed_script_latin_and_east_asian_slots_target_separately() {
    // Dot PR #29 P2: one selection, two scripts, two
    // families. The Latin control must not claim or clobber
    // the East Asian family, and vice versa.
    let mut v = view("Hello \u{4f60}\u{597d}\u{4e16}\u{754c}");
    v.select_all().unwrap();
    assert_eq!(
        v.font_state().east_asian_family,
        None,
        "East Asian slot unset before any East Asian choice"
    );
    assert!(!v.font_state().east_asian_named);

    v.set_font_family("Georgia").unwrap();
    v.set_east_asian_font_family("SimSun").unwrap();
    let st = v.font_state();
    assert_eq!(st.family.as_deref(), Some("Georgia"), "Latin slot");
    assert_eq!(
        st.east_asian_family.as_deref(),
        Some("SimSun"),
        "East Asian slot reported separately, not as the Latin family"
    );
    assert!(st.east_asian_named, "SimSun is a named East Asian face");

    // Changing the Latin family leaves the East Asian one.
    v.set_font_family("Arial").unwrap();
    let st = v.font_state();
    assert_eq!(st.family.as_deref(), Some("Arial"));
    assert_eq!(st.east_asian_family.as_deref(), Some("SimSun"));

    // Changing the East Asian family leaves the Latin one.
    v.set_east_asian_font_family("Noto Sans CJK SC").unwrap();
    let st = v.font_state();
    assert_eq!(st.family.as_deref(), Some("Arial"));
    assert_eq!(st.east_asian_family.as_deref(), Some("Noto Sans CJK SC"));

    // Document lists are per slot: the East Asian family is
    // re-appliable from its own list (installed or not), is
    // not presented as a Latin document font, and is not
    // duplicated under the East Asian menu's available
    // section (per-menu dedupe; the Latin menu's available
    // section is a separate list — see the opposite-slot
    // installed-family test above).
    let families = v.font_families();
    assert!(
        families
            .document_east_asian
            .iter()
            .any(|f| f == "Noto Sans CJK SC"),
        "East Asian document list: {:?}",
        families.document_east_asian
    );
    assert!(
        !families.document.iter().any(|f| f == "Noto Sans CJK SC"),
        "East Asian family not a Latin document font: {:?}",
        families.document
    );
    assert!(
        !families
            .available_east_asian
            .iter()
            .any(|f| f == "Noto Sans CJK SC"),
        "document East Asian family not duplicated in its own menu's available section"
    );

    // Each slot change is its own undo step.
    v.undo().unwrap();
    assert_eq!(v.font_state().east_asian_family.as_deref(), Some("SimSun"));
    assert_eq!(v.font_state().family.as_deref(), Some("Arial"));
    v.undo().unwrap();
    assert_eq!(v.font_state().family.as_deref(), Some("Georgia"));
    assert_eq!(v.font_state().east_asian_family.as_deref(), Some("SimSun"));
    v.undo().unwrap();
    assert_eq!(
        v.font_state().east_asian_family,
        None,
        "undoing the East Asian choice unsets the slot again"
    );
    assert_eq!(v.font_state().family.as_deref(), Some("Georgia"));

    // Mixed East Asian slot, uniform Latin: East Asian
    // reports the engine null (mixed-or-unset, never the
    // first run's face) while Latin stays uniform.
    let cjk = "Hello ".len();
    select(&mut v, cjk, cjk + "\u{4f60}\u{597d}".len());
    v.set_east_asian_font_family("SimSun").unwrap();
    let end = v.paragraph_text().len();
    select(&mut v, cjk + "\u{4f60}\u{597d}".len(), end);
    v.set_east_asian_font_family("Noto Sans CJK SC").unwrap();
    v.select_all().unwrap();
    let st = v.font_state();
    assert_eq!(st.family.as_deref(), Some("Georgia"), "Latin uniform");
    assert_eq!(st.east_asian_family, None, "East Asian mixed");
    assert!(!st.east_asian_named);
}

#[test]
fn font_east_asian_save_reopen_round_trip() {
    let dir = super::test_support::temp_dir("font-ea-test");
    let target = dir.join("font-ea.docx");

    let mut v = view("Hello \u{4f60}\u{597d}");
    v.select_all().unwrap();
    v.set_font_family("Georgia").unwrap();
    v.set_east_asian_font_family("SimSun").unwrap();
    v.save_to(&target).unwrap();

    let mut reopened = DocumentView::open_path(&target).unwrap();
    reopened.select_all().unwrap();
    let st = reopened.font_state();
    assert_eq!(st.family.as_deref(), Some("Georgia"));
    assert_eq!(
        st.east_asian_family.as_deref(),
        Some("SimSun"),
        "w:eastAsia survives save/reopen"
    );
    assert!(st.east_asian_named);
    assert!(
        reopened
            .font_families()
            .document_east_asian
            .iter()
            .any(|f| f == "SimSun"),
        "reopened East Asian family is a document font"
    );
}

#[test]
fn font_caret_inside_word_formats_word_between_words_is_pending() {
    // The pending claim, precisely: a caret inside a word
    // formats that whole word; only a caret between words
    // sets pending format for typed text.
    let mut v = view("plain words");
    let original = v.font_state().family;

    // Inside "plain" (between p and l): the whole word
    // takes the family, in both slots; "words" does not.
    select(&mut v, 2, 2);
    assert!(!v.has_selection(), "collapsed caret inside a word");
    v.set_font_family("Georgia").unwrap();
    v.set_east_asian_font_family("SimSun").unwrap();
    assert_eq!(v.paragraph_text(), "plain words", "no text edited");
    select(&mut v, 0, 5);
    let st = v.font_state();
    assert_eq!(
        st.family.as_deref(),
        Some("Georgia"),
        "whole word formatted"
    );
    assert_eq!(st.east_asian_family.as_deref(), Some("SimSun"));
    select(&mut v, 6, 11);
    assert_eq!(v.font_state().family, original, "next word untouched");
    assert_eq!(v.font_state().east_asian_family, None);

    // Between words (after the space, before "words" is
    // still a word edge; use the paragraph start): pending
    // only — the existing word keeps its format and typed
    // text inherits the pending one.
    let mut v = view("plain");
    select(&mut v, 0, 0);
    v.set_font_family("Georgia").unwrap();
    v.set_east_asian_font_family("SimSun").unwrap();
    select(&mut v, 0, 5);
    assert_eq!(
        v.font_state().family,
        original,
        "pending at a word edge formats no existing text"
    );
    assert_eq!(v.font_state().east_asian_family, None);
    select(&mut v, 0, 0);
    v.insert_text("\u{4f60}").unwrap();
    select(&mut v, 0, "\u{4f60}".len());
    let st = v.font_state();
    assert_eq!(
        st.family.as_deref(),
        Some("Georgia"),
        "typed text inherits pending Latin"
    );
    assert_eq!(
        st.east_asian_family.as_deref(),
        Some("SimSun"),
        "typed CJK inherits pending East Asian"
    );
    assert!(st.east_asian_named);
}

/// Every toolbar formatting act, refused in a
/// read-only document (batch 85): each error must
/// name its own engine command and the protection,
/// so a refusal learned before anything runs shows
/// the same reason the guard's own run would. A
/// seeded redo stack is checked after every act,
/// not only at the end, so no single refusal can
/// clear it behind the others.
fn refused_formatting_acts(v: &mut DocumentView, seeded_redo: bool) {
    for act in 0..11 {
        let (command, result) = match act {
            0 => ("format.bold", v.toggle_bold()),
            1 => ("format.italic", v.toggle_italic()),
            2 => ("format.underline", v.toggle_underline()),
            3 => ("format.font", v.set_font_family("Georgia").map(|_| ())),
            4 => (
                "format.font",
                v.set_east_asian_font_family("SimSun").map(|_| ()),
            ),
            5 => ("format.size", v.set_font_size(18.0).map(|_| ())),
            6 => ("format.growFont", v.grow_font().map(|_| ())),
            7 => ("format.shrinkFont", v.shrink_font().map(|_| ())),
            8 => (
                "format.color",
                v.set_font_color(FontColor::Rgb(0xC0_0000)).map(|_| ()),
            ),
            9 => ("para.align", v.set_alignment(Alignment::Center).map(|_| ())),
            _ => (
                "para.heading1",
                v.set_para_style(ParaStyle::Heading1).map(|_| ()),
            ),
        };
        let err = result.unwrap_err();
        assert!(
            err.contains(command) && err.contains("protected"),
            "{command}: {err}"
        );
        if seeded_redo {
            assert!(v.can_redo(), "refused {command} keeps the seeded redo");
        }
    }
}

#[test]
fn refused_formatting_acts_keep_autocap_pronoun_continuation() {
    // Batch 85 (the batch-68 class, beside batch
    // 75's list acts and batch 84's table structure
    // acts): the AutoCorrect continuation behind an
    // auto-capitalised `I ` — Backspace restores
    // the lowercase `i` the user typed — is
    // engine-private state no snapshot covers. The
    // toolbar formatting acts (B/I/U, Latin and
    // East Asian family, size, grow/shrink, colour,
    // alignment, paragraph style) ran straight into
    // the protected guard, so a refusal that
    // changed nothing ate the reversal and the
    // Backspace after it left `I` standing. The
    // guard's refusal is now asked for at the
    // standing selection before any of them runs,
    // and the reversal survives all eleven.
    let mut v = view("Tail");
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
    let alignment = v.alignment();
    let para_style = v.para_style();
    v.session.also_selected = vec![Pos::body(0, 0)];
    v.session.doc.settings.protection = Some("readOnly".into());
    refused_formatting_acts(&mut v, false);
    assert_eq!(v.paragraph_text(), "I Tail", "refusals edit nothing");
    assert_eq!(
        v.paragraph_selection_bytes(),
        selection,
        "refusals leave the caret exact"
    );
    assert_eq!(v.save_selection(), saved, "saved selection stays exact");
    assert_eq!(v.can_redo(), redo, "refusals keep redo");
    assert_eq!(v.dirty(), dirty, "refusals keep dirty");
    assert_eq!(v.can_undo(), undo, "refusals keep undo");
    assert_eq!(v.content_revision(), content, "refusals bump nothing");
    assert_eq!(v.paint_generation(), paint, "refusals repaint nothing");
    assert_eq!(v.edits_since_save(), edits, "refusals save-count nothing");
    assert_eq!(v.alignment(), alignment, "refusals keep alignment");
    assert_eq!(v.para_style(), para_style, "refusals keep paragraph style");
    assert_eq!(
        v.session.also_selected,
        vec![Pos::body(0, 0)],
        "the secondary selection stands through the refusals"
    );
    v.session.also_selected.clear();
    v.session.doc.settings.protection = None;
    // The consumer: Backspace over the space after
    // `I` restores the typed lowercase.
    v.backspace().unwrap();
    assert_eq!(
        v.paragraph_text(),
        "iTail",
        "the lowercase-i reversal survives the refused formatting acts"
    );
}

#[test]
fn refused_formatting_acts_keep_seeded_redo() {
    // Batch 85 (the batch-82/83 lesson): the
    // autocap case above snapshots `can_redo` after
    // fresh typing, so it stands false throughout —
    // a refusal that cleared a populated redo stack
    // would pass it. Here the redo stack is seeded
    // first (an edit made and undone, `can_redo`
    // true), the eleven refused formatting acts run
    // against it in a read-only document, and the
    // consumer is Redo itself: it must still apply
    // exactly the undone edit, whole body compared
    // against the body captured right after the
    // original edit, not a substring. Separate from
    // the AutoCorrect case, whose Undo would discard
    // the continuation it pins.
    let mut v = view("Tail");
    let unseeded = v.paragraph_text();
    v.insert_text("Seed ").unwrap();
    assert_eq!(v.paragraph_text(), "Seed Tail", "the seeded edit lands");
    let seeded = v.paragraph_text();
    v.undo().unwrap();
    assert!(v.can_redo(), "edit undone, redo seeded");
    assert_eq!(
        v.paragraph_text(),
        unseeded,
        "undo took the seeded edit back, exactly"
    );
    let saved = v.save_selection();
    let dirty = v.dirty();
    let undo = v.can_undo();
    let content = v.content_revision();
    let paint = v.paint_generation();
    let edits = v.edits_since_save();
    let alignment = v.alignment();
    let para_style = v.para_style();
    let font = v.font_state();
    v.session.also_selected = vec![Pos::body(0, 0)];
    v.session.doc.settings.protection = Some("readOnly".into());
    refused_formatting_acts(&mut v, true);
    assert!(v.can_redo(), "refused formatting acts keep the seeded redo");
    assert_eq!(v.paragraph_text(), unseeded, "refusals edit nothing");
    assert_eq!(v.save_selection(), saved, "saved selection stays exact");
    assert_eq!(v.dirty(), dirty, "refusals keep dirty");
    assert_eq!(v.can_undo(), undo, "refusals keep undo");
    assert_eq!(v.content_revision(), content, "refusals bump nothing");
    assert_eq!(v.paint_generation(), paint, "refusals repaint nothing");
    assert_eq!(v.edits_since_save(), edits, "refusals save-count nothing");
    assert_eq!(v.alignment(), alignment, "refusals keep alignment");
    assert_eq!(v.para_style(), para_style, "refusals keep paragraph style");
    assert_eq!(v.font_state(), font, "refusals keep inline font state");
    assert_eq!(
        v.session.also_selected,
        vec![Pos::body(0, 0)],
        "the secondary selection stands through the refusals"
    );
    v.session.also_selected.clear();
    v.session.doc.settings.protection = None;
    // The consumer: Redo still applies exactly the
    // undone edit, in the body that stood through
    // the refusals.
    v.redo().unwrap();
    assert_eq!(
        v.paragraph_text(),
        seeded,
        "redo reapplies the seeded edit exactly, whole body, nothing twice"
    );
    assert!(!v.can_redo(), "the seeded redo is spent, not duplicated");
}

#[test]
fn refused_repeat_keeps_autocap_pronoun_continuation() {
    // Batch 397, Dot PR #415 P3: batch 396's
    // fixture only repeated at editable
    // selections, so deleting the refusal
    // preflight in `repeat_last` still passed
    // it. Here the recorded act (the typed
    // space) stands refused at the locked
    // caret: the preflight must refuse before
    // `edit.repeat` runs, because the pure
    // repeat command's own failure clears the
    // AutoCorrect continuation behind the
    // auto-capitalised `I ` (the batch-85
    // class) even though the nested act never
    // lands. The consumer is Backspace: it
    // still restores the lowercase `i`.
    let mut v = view("Tail");
    v.insert_text("i").unwrap();
    v.insert_text(" ").unwrap();
    assert_eq!(
        v.paragraph_text(),
        "I Tail",
        "AutoCorrect capitalised the pronoun"
    );
    assert_eq!(
        v.session.last_command.as_ref().map(|(id, _)| id.as_str()),
        Some("text.insert"),
        "the typed space is the recorded act F4 would repeat"
    );
    let selection = v.paragraph_selection_bytes();
    let saved = v.save_selection();
    let redo = v.can_redo();
    let dirty = v.dirty();
    let undo = v.can_undo();
    let content = v.content_revision();
    let paint = v.paint_generation();
    let edits = v.edits_since_save();
    let recorded = v.session.last_command.clone();
    v.session.also_selected = vec![Pos::body(0, 0)];
    v.session.doc.settings.protection = Some("readOnly".into());
    let err = v.repeat_last().unwrap_err();
    assert!(
        err.contains("text.insert") && err.contains("protected"),
        "refusal names the recorded act and the protection: {err}"
    );
    assert_eq!(v.paragraph_text(), "I Tail", "refusal edits nothing");
    assert_eq!(
        v.paragraph_selection_bytes(),
        selection,
        "refusal leaves the caret exact"
    );
    assert_eq!(v.save_selection(), saved, "saved selection stays exact");
    assert_eq!(v.can_redo(), redo, "refusal keeps redo");
    assert_eq!(v.dirty(), dirty, "refusal keeps dirty");
    assert_eq!(v.can_undo(), undo, "refusal keeps undo");
    assert_eq!(v.content_revision(), content, "refusal bumps nothing");
    assert_eq!(v.paint_generation(), paint, "refusal repaints nothing");
    assert_eq!(v.edits_since_save(), edits, "refusal save-counts nothing");
    assert_eq!(
        v.session.last_command, recorded,
        "refusal keeps the recorded act for a later F4"
    );
    assert_eq!(
        v.session.also_selected,
        vec![Pos::body(0, 0)],
        "the secondary selection stands through the refusal"
    );
    v.session.also_selected.clear();
    v.session.doc.settings.protection = None;
    v.backspace().unwrap();
    assert_eq!(
        v.paragraph_text(),
        "iTail",
        "the lowercase-i reversal survives the refused repeat"
    );
}

#[test]
fn refused_repeat_keeps_seeded_redo() {
    // Batch 397, Dot PR #415 P3, the seeded
    // sibling: the autocap case above stands
    // with no redo stack, so a refused repeat
    // that cleared a populated one would pass
    // it. Record Bold, undo it to seed redo,
    // move to a fresh selection, lock the
    // document, and refuse the repeat there.
    // The consumers are Redo itself — it still
    // reapplies exactly the undone Bold — and
    // a later F4, which still repeats Bold at
    // the selection the refusal stood on.
    let mut v = view("alpha beta");
    select(&mut v, 0, 5);
    v.toggle_bold().unwrap();
    assert!(v.format_state().bold, "alpha bold, act recorded");
    v.undo().unwrap();
    assert!(v.can_redo(), "bold undone, redo seeded");
    select(&mut v, 6, 10);
    assert!(!v.format_state().bold, "beta starts plain");
    let saved = v.save_selection();
    let dirty = v.dirty();
    let undo = v.can_undo();
    let content = v.content_revision();
    let paint = v.paint_generation();
    let edits = v.edits_since_save();
    let recorded = v.session.last_command.clone();
    assert_eq!(
        recorded.as_ref().map(|(id, _)| id.as_str()),
        Some("format.bold"),
        "undo never becomes the recorded act"
    );
    v.session.also_selected = vec![Pos::body(0, 0)];
    v.session.doc.settings.protection = Some("readOnly".into());
    let err = v.repeat_last().unwrap_err();
    assert!(
        err.contains("format.bold") && err.contains("protected"),
        "refusal names the recorded act and the protection: {err}"
    );
    assert!(v.can_redo(), "refused repeat keeps the seeded redo");
    assert_eq!(v.body_text(), "alpha beta", "refusal edits nothing");
    assert_eq!(
        v.paragraph_selection_bytes(),
        (6, 10),
        "refusal leaves the locked selection exact"
    );
    assert_eq!(v.save_selection(), saved, "saved selection stays exact");
    assert_eq!(v.dirty(), dirty, "refusal keeps dirty");
    assert_eq!(v.can_undo(), undo, "refusal keeps undo");
    assert_eq!(v.content_revision(), content, "refusal bumps nothing");
    assert_eq!(v.paint_generation(), paint, "refusal repaints nothing");
    assert_eq!(v.edits_since_save(), edits, "refusal save-counts nothing");
    assert_eq!(
        v.session.last_command, recorded,
        "refusal keeps the recorded act for a later F4"
    );
    assert_eq!(
        v.session.also_selected,
        vec![Pos::body(0, 0)],
        "the secondary selection stands through the refusal"
    );
    v.session.also_selected.clear();
    v.session.doc.settings.protection = None;
    v.redo().unwrap();
    assert!(!v.can_redo(), "the seeded redo is spent, not duplicated");
    select(&mut v, 0, 5);
    assert!(v.format_state().bold, "redo reapplies the undone bold");
    select(&mut v, 6, 10);
    assert!(!v.format_state().bold, "beta still plain before the repeat");
    v.repeat_last().unwrap();
    assert!(
        v.format_state().bold,
        "F4 after the refusal still repeats bold over beta"
    );
    assert_eq!(
        v.body_text(),
        "alpha beta",
        "repeat formats, never edits text"
    );
}

#[test]
fn refused_formatting_acts_keep_pending_caret_format() {
    // Batch 85, Dot PR #102 P3: the autocap and
    // seeded-redo fixtures check text, alignment,
    // and paragraph style, but a refusal that
    // cleared pending caret formatting without
    // touching those would pass them — and the next
    // typed character would lose its style. Seed
    // non-default pending formatting at a collapsed
    // caret, refuse all eleven acts read-only, then
    // type: the inserted run must carry the pending
    // format exactly, and the text after it keeps
    // its own.
    let mut v = view("Tail");
    let original = v.font_state();
    v.toggle_bold().unwrap();
    v.set_font_family("Georgia").unwrap();
    v.set_font_size(18.0).unwrap();
    v.set_font_color(FontColor::Rgb(0xC0_0000)).unwrap();
    assert_eq!(v.paragraph_text(), "Tail", "pending edits no text");
    let (format, font, _) = v.toolbar_state();
    assert!(format.bold && !format.italic && !format.underline);
    assert_eq!(
        font,
        FontState {
            family: Some("Georgia".into()),
            east_asian_family: None,
            east_asian_named: false,
            size: Some(18.0),
            color: Some(FontColor::Rgb(0xC0_0000)),
            underline_color: Some(FontColor::Auto),
        },
        "pending state seeded at the caret"
    );
    let content = v.content_revision();
    v.session.doc.settings.protection = Some("readOnly".into());
    refused_formatting_acts(&mut v, false);
    assert_eq!(v.paragraph_text(), "Tail", "refusals edit nothing");
    assert_eq!(v.content_revision(), content, "refusals bump nothing");
    let (format_after, font_after, _) = v.toolbar_state();
    assert_eq!(format_after, format, "refusals keep pending B/I/U");
    assert_eq!(font_after, font, "refusals keep pending font state");
    v.session.doc.settings.protection = None;
    // The consumer: the next typed character takes
    // the pending format the refusals stood through.
    v.insert_text("X").unwrap();
    assert_eq!(v.paragraph_text(), "XTail");
    select(&mut v, 0, 1);
    let (typed_format, typed_font, _) = v.toolbar_state();
    assert_eq!(typed_format, format, "typed run keeps pending B/I/U");
    assert_eq!(typed_font, font, "typed run keeps pending font state");
    select(&mut v, 1, 5);
    assert_eq!(v.font_state(), original, "existing text keeps its format");
}

/// Batch 185 (Dot PR #203 P2): a selected text
/// box is formatted in its own story, and a
/// picked size also writes the complex-script
/// size the toolbar state never reports.
/// Picking the standing ordinary size when
/// the box's complex-script size differs is
/// a real change; picking it again is not.
#[test]
fn font_size_textbox_complex_script_change_reported() {
    use std::sync::Arc;
    use wordcraft_engine::doc::para::{InlineObject, ShapeKind};
    use wordcraft_engine::doc::{Block, CharProps, Paragraph, PartKind};

    let mut doc = Document::from_text("body");
    let textbox = doc.add_part(
        PartKind::TextBox,
        vec![Arc::new(Block::Para(Paragraph::with_text(
            "box text",
            CharProps {
                size: Some(12.0),
                size_cs: Some(20.0),
                ..Default::default()
            },
        )))],
    );
    doc.insert_object(
        &Pos::body(0, 0),
        InlineObject::Shape {
            kind: ShapeKind::TextBox,
            w: 144.0,
            h: 72.0,
            fill: None,
            stroke: None,
            stroke_width: 0.75,
            float: Default::default(),
            story: Some(textbox),
            freeform: None,
            effects: Default::default(),
            extra: Default::default(),
        },
        &CharProps::default(),
    )
    .unwrap();
    let mut v = DocumentView::from_session(Session::new(doc), "box".into());
    // Select the box object itself (one OBJ char).
    v.session.sel = Selection {
        anchor: Pos::body(0, 0),
        focus: Pos::body(0, wordcraft_engine::doc::para::OBJ.len_utf8()),
    };
    assert_eq!(v.font_state().size, Some(12.0), "box size reported");
    // Batch 186 (Dot PR #203 P3): pin the exact
    // before/after complex-script size and that
    // the body formatting is untouched, not just
    // the changed flag.
    use wordcraft_engine::doc::Path;
    let box_sizes = |v: &DocumentView| {
        let para = v
            .session
            .doc
            .para(StoryRef::Part(textbox), &Path::top(0))
            .expect("box paragraph");
        para.runs
            .iter()
            .map(|run| (run.len, run.props.size, run.props.size_cs))
            .collect::<Vec<_>>()
    };
    let body_before = match &*v.session.doc.body[0] {
        Block::Para(para) => para.clone(),
        _ => panic!("body paragraph"),
    };
    assert_eq!(
        box_sizes(&v),
        [(8, Some(12.0), Some(20.0))],
        "setup: box size 12, complex-script 20"
    );
    assert!(
        v.set_font_size(12.0).unwrap(),
        "complex-script size change is real"
    );
    assert_eq!(
        box_sizes(&v),
        [(8, Some(12.0), Some(12.0))],
        "picking 12 writes complex-script 12 exactly"
    );
    let body_after = match &*v.session.doc.body[0] {
        Block::Para(para) => para.clone(),
        _ => panic!("body paragraph"),
    };
    assert_eq!(body_after, body_before, "body formatting unchanged");
    assert!(
        !v.set_font_size(12.0).unwrap(),
        "re-picking standing size is a no-op"
    );
    assert_eq!(
        box_sizes(&v),
        [(8, Some(12.0), Some(12.0))],
        "no-op re-pick leaves both sizes standing"
    );
}
