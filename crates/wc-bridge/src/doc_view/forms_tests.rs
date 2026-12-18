//! Batch 32 tests: forms panel (engine
//! `developer.*` content controls) through the
//! bridge API the shell uses. Insert each kind,
//! properties, tick / choose / set date, remove,
//! Design Mode frames, validation, lock and
//! protected refusals, and `.docx` round-trip
//! included.

use super::*;

fn view(text: &str) -> DocumentView {
    let mut v = DocumentView::from_session(
        Session::new(wordcraft_engine::doc::Document::from_text(text)),
        "b32".into(),
    );
    v.nav("caret.docStart", false).unwrap();
    v
}

fn body_text(v: &DocumentView) -> String {
    v.session.doc.plain_text(StoryRef::Body)
}

fn temp_dir(tag: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("wc-bridge-forms-{tag}-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

fn items(list: &[&str]) -> Vec<String> {
    list.iter().map(|item| item.to_string()).collect()
}

#[test]
fn insert_tick_choose_date_properties_and_remove() {
    // No controls yet: state says so, and every
    // at-caret action refuses without bumping the
    // content revision.
    let mut v = view("Name:  Agree:  Size:  When: ");
    let state = v.forms_state();
    assert_eq!(state.body_controls, 0);
    assert!(state.at_caret.is_none());
    assert!(!state.design_mode);
    let content = v.content_revision();
    assert!(v.toggle_form_check_box().is_err());
    assert!(v.choose_form_item(0).is_err());
    assert!(v.set_form_date("2026-12-17").is_err());
    assert!(v.remove_form_control().is_err());
    assert!(v.set_form_items(&items(&["S"])).is_err());
    assert_eq!(v.content_revision(), content, "refusals bump nothing");

    // Plain text with title and tag: placeholder
    // stands, typing replaces it (the engine's rule).
    v.set_paragraph_selection_bytes(6, 6);
    let control = v
        .insert_form_control(FormControlKind::PlainText, "Full name", "name", &[], None)
        .unwrap();
    assert_eq!(control.kind, FormControlKind::PlainText);
    assert_eq!(
        (control.title.as_str(), control.tag.as_str()),
        ("Full name", "name")
    );
    assert!(control.showing_placeholder);
    assert_eq!(control.multi_line, Some(false));
    assert_eq!(v.forms_state().body_controls, 1);
    v.insert_text("Ada").unwrap();
    let control = v.forms_state().at_caret.expect("still in the control");
    assert_eq!(control.text, "Ada");
    assert!(!control.showing_placeholder);

    // Properties: retitle, multi-line on, placeholder
    // for next time; a format on plain text refuses.
    let control = v
        .apply_form_properties(&FormProperties {
            title: "Your name".into(),
            tag: "name".into(),
            placeholder: Some("Type your name.".into()),
            multi_line: Some(true),
            ..FormProperties::default()
        })
        .unwrap();
    assert_eq!(control.title, "Your name");
    assert_eq!(control.multi_line, Some(true));
    assert_eq!(control.placeholder, "Type your name.");
    assert_eq!(control.text, "Ada", "real content stands");
    assert!(
        v.apply_form_properties(&FormProperties {
            format: Some("yyyy".into()),
            ..FormProperties::default()
        })
        .is_err(),
        "no display format on plain text"
    );

    // Check box: tick and untick, the symbol follows.
    v.nav("caret.docEnd", false).unwrap();
    let control = v
        .insert_form_control(FormControlKind::CheckBox, "Agree", "agree", &[], None)
        .unwrap();
    assert_eq!(control.checked, Some(false));
    assert!(v.toggle_form_check_box().unwrap());
    assert_eq!(v.forms_state().at_caret.unwrap().checked, Some(true));
    assert!(!v.toggle_form_check_box().unwrap());

    // Drop-down: choose by position, duplicates choose
    // the one clicked; past the list refuses.
    v.nav("caret.docEnd", false).unwrap();
    let control = v
        .insert_form_control(
            FormControlKind::DropDown,
            "Size",
            "size",
            &items(&["Small", "Large", "Large"]),
            None,
        )
        .unwrap();
    assert_eq!(control.items.len(), 3);
    assert!(control.showing_placeholder);
    assert!(v.choose_form_item(3).is_err());
    let chosen = v.choose_form_item(2).unwrap();
    assert_eq!(
        (chosen.display.as_str(), chosen.value.as_str()),
        ("Large", "Large")
    );
    // Choosing leaves the caret after the control;
    // step back in and the value stands.
    v.nav("caret.left", false).unwrap();
    let control = v.forms_state().at_caret.expect("back in the list");
    assert_eq!(control.text, "Large");
    assert_eq!(control.value, "Large");

    // Replace the entries whole; the chosen text is
    // not rewritten behind the reader's back.
    let control = v.set_form_items(&items(&["S", "M", "L"])).unwrap();
    assert_eq!(control.items[0].display, "S");
    assert_eq!(control.text, "Large");

    // Date picker with a starting date, then set
    // another; the shown text follows the format.
    v.nav("caret.docEnd", false).unwrap();
    let control = v
        .insert_form_control(
            FormControlKind::DatePicker,
            "When",
            "when",
            &[],
            Some("2026-12-17"),
        )
        .unwrap();
    assert_eq!(control.date, "2026-12-17");
    assert_eq!(control.text, "12/17/2026");
    assert_eq!(v.set_form_date("2027-01-02").unwrap(), "1/2/2027");
    v.nav("caret.left", false).unwrap();
    let control = v
        .apply_form_properties(&FormProperties {
            title: "When".into(),
            tag: "when".into(),
            format: Some("yyyy-MM-dd".into()),
            ..FormProperties::default()
        })
        .unwrap();
    assert_eq!(control.text, "2027-01-02", "shown date follows the format");

    // Remove keeps real content as ordinary text;
    // undo brings the control back.
    let before = v.forms_state().body_controls;
    let removed = v.remove_form_control().unwrap();
    assert_eq!(removed.kind, FormControlKind::DatePicker);
    assert_eq!(v.forms_state().body_controls, before - 1);
    assert!(body_text(&v).contains("2027-01-02"), "{:?}", body_text(&v));
    v.undo().unwrap();
    assert_eq!(v.forms_state().body_controls, before);
}

#[test]
fn every_kind_inserts_and_wraps_or_replaces_honestly() {
    let mut v = view("Wrap this word please.");
    // Rich text wraps the selection: the text stands
    // inside the control, not replaced by placeholder.
    v.set_paragraph_selection_bytes(5, 9);
    let control = v
        .insert_form_control(FormControlKind::RichText, "", "", &[], None)
        .unwrap();
    assert_eq!(control.kind, FormControlKind::RichText);
    assert_eq!(control.text, "this");
    assert!(!control.showing_placeholder);

    // The remaining kinds insert at the caret; the
    // body count includes the repeating section's
    // item, because it is a control too.
    for kind in [
        FormControlKind::Picture,
        FormControlKind::BuildingBlock,
        FormControlKind::ComboBox,
        FormControlKind::RepeatingSection,
    ] {
        v.nav("caret.docEnd", false).unwrap();
        let list = if kind.is_list() {
            items(&["One", "Two"])
        } else {
            Vec::new()
        };
        let control = v.insert_form_control(kind, "", "", &list, None).unwrap();
        assert!(
            control.kind == kind || control.kind == FormControlKind::RepeatingSectionItem,
            "{kind:?} at caret: {:?}",
            control.kind
        );
    }
    // Rich text + picture + building block + combo +
    // section + its item.
    assert_eq!(v.forms_state().body_controls, 6);

    // A repeating-section item is never inserted on
    // its own.
    let content = v.content_revision();
    assert!(
        v.insert_form_control(FormControlKind::RepeatingSectionItem, "", "", &[], None)
            .is_err()
    );
    assert_eq!(v.content_revision(), content);

    // Removing a control that still shows its
    // placeholder takes the placeholder with it.
    let mut v = view("Before  after.");
    v.set_paragraph_selection_bytes(7, 7);
    v.insert_form_control(FormControlKind::PlainText, "", "", &[], None)
        .unwrap();
    assert!(body_text(&v).contains("Type here."), "{:?}", body_text(&v));
    v.remove_form_control().unwrap();
    assert_eq!(body_text(&v), "Before  after.");
}

#[test]
fn validation_refuses_before_anything_runs() {
    let mut v = view("Keep this selection.");
    v.set_paragraph_selection_bytes(5, 9);
    let content = v.content_revision();
    let before = body_text(&v);
    // The engine would strip, truncate, drop, or —
    // for an impossible date — delete the selection
    // first; the bridge refuses all of it whole.
    assert!(
        v.insert_form_control(FormControlKind::PlainText, "bad\u{7}title", "", &[], None)
            .is_err()
    );
    assert!(
        v.insert_form_control(FormControlKind::PlainText, &"x".repeat(1025), "", &[], None)
            .is_err()
    );
    assert!(
        v.insert_form_control(FormControlKind::DropDown, "", "", &items(&["S", " "]), None)
            .is_err()
    );
    let many: Vec<String> = (0..1001).map(|i| i.to_string()).collect();
    assert!(
        v.insert_form_control(FormControlKind::ComboBox, "", "", &many, None)
            .is_err()
    );
    assert!(
        v.insert_form_control(FormControlKind::RichText, "", "", &items(&["S"]), None)
            .is_err(),
        "entries for a kind that holds none"
    );
    assert!(
        v.insert_form_control(FormControlKind::PlainText, "", "", &[], Some("2026-12-17"))
            .is_err(),
        "a date for a kind that holds none"
    );
    for date in [
        "2026-02-30",
        "2025-02-29",
        "0000-01-01",
        "2026-13-01",
        "17/12/2026",
        "2026-1-7",
    ] {
        assert!(
            v.insert_form_control(FormControlKind::DatePicker, "", "", &[], Some(date))
                .is_err(),
            "{date}"
        );
    }
    assert_eq!(body_text(&v), before, "the selection was not deleted");
    assert_eq!(v.content_revision(), content);
    assert_eq!(v.forms_state().body_controls, 0);

    // A leap day that stands inserts fine.
    let control = v
        .insert_form_control(FormControlKind::DatePicker, "", "", &[], Some("2024-02-29"))
        .unwrap();
    assert_eq!(control.date, "2024-02-29");

    // An empty placeholder refuses instead of the
    // engine silently keeping the old one.
    assert!(
        v.apply_form_properties(&FormProperties {
            placeholder: Some("  ".into()),
            ..FormProperties::default()
        })
        .is_err()
    );
    assert!(
        v.set_form_date("2026-02-30").is_err(),
        "set date validates here too"
    );
}

#[test]
fn locks_refuse_and_design_mode_frames_without_editing() {
    let mut v = view("Agree: ");
    v.nav("caret.docEnd", false).unwrap();
    v.insert_form_control(FormControlKind::CheckBox, "Agree", "agree", &[], None)
        .unwrap();

    // Design Mode is a view preference: frames stand,
    // nothing edits, no dirty move.
    assert!(v.control_frame_rects().is_empty(), "off: no frames");
    let content = v.content_revision();
    let dirty = v.dirty();
    assert!(v.set_design_mode(true).unwrap());
    assert!(v.forms_state().design_mode);
    let frames = v.control_frame_rects();
    assert!(!frames.is_empty(), "the check box frames");
    assert!(frames.iter().all(|(_, r)| r.w > 0.0 && r.h > 0.0));
    assert_eq!(v.content_revision(), content);
    assert_eq!(v.dirty(), dirty);
    assert!(!v.set_design_mode(false).unwrap());
    assert!(v.control_frame_rects().is_empty());

    // Lock both ways: ticking and removing refuse;
    // properties unlock again (the panel's way back).
    let control = v
        .apply_form_properties(&FormProperties {
            title: "Agree".into(),
            tag: "agree".into(),
            lock_delete: true,
            lock_edit: true,
            ..FormProperties::default()
        })
        .unwrap();
    assert!(control.lock_delete && control.lock_edit);
    let content = v.content_revision();
    assert!(v.toggle_form_check_box().is_err(), "locked against editing");
    assert!(v.remove_form_control().is_err(), "locked against deletion");
    assert_eq!(v.content_revision(), content, "lock refusals bump nothing");
    assert_eq!(v.forms_state().body_controls, 1);
    let control = v
        .apply_form_properties(&FormProperties {
            title: "Agree".into(),
            tag: "agree".into(),
            ..FormProperties::default()
        })
        .unwrap();
    assert!(!control.lock_delete && !control.lock_edit);
    assert!(v.toggle_form_check_box().unwrap(), "unlocked ticks again");
}

#[test]
fn protected_forms_fill_but_do_not_rebuild() {
    let mut v = view("Size: ");
    v.nav("caret.docEnd", false).unwrap();
    v.insert_form_control(
        FormControlKind::DropDown,
        "Size",
        "size",
        &items(&["S", "M"]),
        None,
    )
    .unwrap();
    v.session.doc.settings.protection = Some("forms".into());
    let content = v.content_revision();

    // Filling the form works under protection…
    assert_eq!(v.choose_form_item(1).unwrap().display, "M");
    // …rebuilding it does not: no new controls, no
    // property changes, no new entries, no removal.
    // (Batch 81: setting entries was the one
    // rebuilding act this case did not pin, and
    // ticking / setting a date the filling acts
    // beside choosing — the docs claimed all of
    // them; now each is pinned at its own caret.)
    v.nav("caret.left", false).unwrap();
    assert!(
        v.set_form_items(&items(&["X", "Y"])).is_err(),
        "entries do not rebuild under forms protection"
    );
    let control = v.forms_state().at_caret.expect("still in the list");
    assert_eq!(
        control
            .items
            .iter()
            .map(|item| item.display.as_str())
            .collect::<Vec<_>>(),
        ["S", "M"],
        "the refused entries left the list standing"
    );
    assert_eq!(control.text, "M", "the chosen entry stands");
    v.nav("caret.docEnd", false).unwrap();
    assert!(
        v.insert_form_control(FormControlKind::CheckBox, "", "", &[], None)
            .is_err()
    );
    v.nav("caret.left", false).unwrap();
    assert!(
        v.apply_form_properties(&FormProperties {
            title: "Renamed".into(),
            ..FormProperties::default()
        })
        .is_err()
    );
    assert!(v.remove_form_control().is_err());
    assert_eq!(v.forms_state().body_controls, 1);
    let _ = content;

    // Batch 81, the filling acts beside choosing:
    // a check box ticks and unticks and a date
    // picker takes a new date in a forms-protected
    // document, through the same bridge calls the
    // panel makes, while the protection stands.
    let mut v = view("Agree:  When: ");
    v.nav("caret.docEnd", false).unwrap();
    let control = v
        .insert_form_control(
            FormControlKind::DatePicker,
            "When",
            "when",
            &[],
            Some("2026-12-17"),
        )
        .unwrap();
    assert_eq!(control.date, "2026-12-17");
    v.set_paragraph_selection_bytes(7, 7);
    let control = v
        .insert_form_control(FormControlKind::CheckBox, "Agree", "agree", &[], None)
        .unwrap();
    assert_eq!(control.checked, Some(false));
    v.session.doc.settings.protection = Some("forms".into());
    assert!(v.toggle_form_check_box().unwrap(), "ticking fills the form");
    assert_eq!(
        v.forms_state().at_caret.unwrap().checked,
        Some(true),
        "the tick stands"
    );
    assert!(
        !v.toggle_form_check_box().unwrap(),
        "unticking fills it too"
    );
    v.nav("caret.docEnd", false).unwrap();
    v.nav("caret.left", false).unwrap();
    assert_eq!(
        v.forms_state().at_caret.expect("in the picker").kind,
        FormControlKind::DatePicker
    );
    assert_eq!(
        v.set_form_date("2027-01-02").unwrap(),
        "1/2/2027",
        "setting the date fills the form"
    );
    assert_eq!(
        v.session.doc.settings.protection.as_deref(),
        Some("forms"),
        "filling lifts no protection"
    );
    assert_eq!(v.forms_state().body_controls, 2, "no control rebuilt");
}

#[test]
fn refused_form_acts_keep_autocap_pronoun_continuation() {
    // Batch 81 (the batch-68 class, the form acts
    // batch 79's comment acts stood beside): the
    // AutoCorrect continuation behind an
    // auto-capitalised `I ` — Backspace restores
    // the lowercase `i` the user typed — is
    // engine-private state a failed command run
    // clears. Running a protected insert,
    // properties, tick, choose, set-date, or remove
    // into the guard cleared it, so a refusal that
    // changed nothing ate the reversal and the
    // Backspace after it left `I` standing. The
    // guard's refusal is now asked for at the
    // standing selection before any of those runs
    // (setting entries asks too, after its bridge
    // kind check; its forms-protected refusal at a
    // list caret is pinned above), and the reversal
    // survives all of them. The tick / choose /
    // set-date buttons stand in the panel whatever
    // kind is at the caret, so their refusals here
    // are the ones a click on the wrong kind in a
    // read-only document gives.
    let mut v = view("Tail");
    v.set_paragraph_selection_bytes(0, 4);
    let control = v
        .insert_form_control(FormControlKind::RichText, "Field", "field", &[], None)
        .unwrap();
    assert_eq!(control.kind, FormControlKind::RichText);
    assert_eq!(control.text, "Tail");
    // Typed as the keyboard types it, letter then
    // space, inside the control after a word of
    // its own (hard against the control marker the
    // `i` is no standalone pronoun and AutoCorrect
    // rightly leaves it): the space is the trigger
    // AutoCorrect answers.
    v.nav("caret.docStart", false).unwrap();
    v.insert_text("x ").unwrap();
    v.insert_text("i").unwrap();
    v.insert_text(" ").unwrap();
    assert!(
        body_text(&v).contains("x I Tail"),
        "AutoCorrect capitalised the pronoun: {:?}",
        body_text(&v)
    );
    let selection = v.paragraph_selection_bytes();
    let saved = v.save_selection();
    let redo = v.can_redo();
    let dirty = v.dirty();
    let undo = v.can_undo();
    let content = v.content_revision();
    let paint = v.paint_generation();
    let edits = v.edits_since_save();
    let text = body_text(&v);
    v.session.also_selected = vec![Pos::body(0, 0)];
    v.session.doc.settings.protection = Some("readOnly".into());
    let err = v
        .insert_form_control(FormControlKind::CheckBox, "", "", &[], None)
        .unwrap_err();
    assert!(
        err.contains("developer.checkBox") && err.contains("protected"),
        "{err}"
    );
    let err = v
        .apply_form_properties(&FormProperties {
            title: "Renamed".into(),
            ..FormProperties::default()
        })
        .unwrap_err();
    assert!(
        err.contains("developer.properties") && err.contains("protected"),
        "{err}"
    );
    let err = v.toggle_form_check_box().unwrap_err();
    assert!(err.contains("developer.toggleCheckBox"), "{err}");
    let err = v.choose_form_item(0).unwrap_err();
    assert!(err.contains("developer.chooseItem"), "{err}");
    let err = v.set_form_date("2027-01-02").unwrap_err();
    assert!(err.contains("developer.setDate"), "{err}");
    let err = v.remove_form_control().unwrap_err();
    assert!(
        err.contains("developer.removeControl") && err.contains("protected"),
        "{err}"
    );
    let state = v.forms_state();
    assert_eq!(state.body_controls, 1, "no form act landed");
    let control = state.at_caret.expect("the control still stands");
    assert_eq!(control.kind, FormControlKind::RichText);
    assert_eq!(control.title, "Field", "no properties landed");
    assert_eq!(body_text(&v), text, "refusals edit nothing");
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
    // The consumer: Backspace over the space after
    // `I` restores the typed lowercase.
    v.backspace().unwrap();
    assert!(
        body_text(&v).contains("x iTail"),
        "the lowercase-i reversal survives the refused form acts: {:?}",
        body_text(&v)
    );
    assert_eq!(v.forms_state().body_controls, 1, "the control still stands");
}

#[test]
fn refused_form_acts_keep_seeded_redo() {
    // Batch 82 (Dot PR #98 P3): the batch-81 case
    // snapshots `can_redo` after fresh typing, so
    // it stands false throughout — a refusal that
    // cleared a populated redo stack would pass
    // it. Here the redo stack is seeded first (an
    // edit made and undone, `can_redo` true), the
    // refused form acts run against it in a
    // read-only document, and the consumer is
    // Redo itself: it must still apply exactly
    // the undone edit. Separate from the
    // AutoCorrect case, whose Undo would discard
    // the continuation it pins. The rich-text
    // caret carries insert / properties / tick /
    // choose / set-date / remove; setting entries
    // needs a list caret to reach the guard past
    // its bridge kind check, so the drop-down
    // case beside it carries that act (and a
    // right-kind choose) with its own seeded redo.
    // Batch 83 (Dot PR #99 P3): Redo is checked
    // against the full body and the whole control
    // captured right after the original edit, not
    // a substring — a corrupt redo inserting
    // `Seed` twice in one transaction would still
    // contain `Seed Tail` / `Seed Size:` and leave
    // no redo entry behind.
    let mut v = view("Tail");
    v.set_paragraph_selection_bytes(0, 4);
    let control = v
        .insert_form_control(FormControlKind::RichText, "Field", "field", &[], None)
        .unwrap();
    assert_eq!(control.kind, FormControlKind::RichText);
    v.nav("caret.docStart", false).unwrap();
    let unseeded_body = body_text(&v);
    v.insert_text("Seed ").unwrap();
    assert!(
        body_text(&v).contains("Seed Tail"),
        "the seeded edit lands: {:?}",
        body_text(&v)
    );
    let seeded_body = body_text(&v);
    v.nav("caret.docStart", false).unwrap();
    let seeded_control = v
        .forms_state()
        .at_caret
        .expect("in the control after the seeded edit");
    assert_eq!(seeded_control.kind, FormControlKind::RichText);
    v.undo().unwrap();
    assert!(v.can_redo(), "edit undone, redo seeded");
    assert_eq!(
        body_text(&v),
        unseeded_body,
        "undo took the seeded edit back, exactly"
    );
    v.nav("caret.docStart", false).unwrap();
    assert_eq!(
        v.forms_state().at_caret.expect("in the control").kind,
        FormControlKind::RichText
    );
    assert!(v.can_redo(), "stepping back in keeps the seeded redo");
    let selection = v.paragraph_selection_bytes();
    let saved = v.save_selection();
    let dirty = v.dirty();
    let undo = v.can_undo();
    let content = v.content_revision();
    let paint = v.paint_generation();
    let edits = v.edits_since_save();
    let text = body_text(&v);
    v.session.also_selected = vec![Pos::body(0, 0)];
    v.session.doc.settings.protection = Some("readOnly".into());
    let err = v
        .insert_form_control(FormControlKind::CheckBox, "", "", &[], None)
        .unwrap_err();
    assert!(
        err.contains("developer.checkBox") && err.contains("protected"),
        "{err}"
    );
    assert!(v.can_redo(), "refused insert keeps the seeded redo");
    let err = v
        .apply_form_properties(&FormProperties {
            title: "Renamed".into(),
            ..FormProperties::default()
        })
        .unwrap_err();
    assert!(
        err.contains("developer.properties") && err.contains("protected"),
        "{err}"
    );
    assert!(v.can_redo(), "refused properties keep the seeded redo");
    let err = v.toggle_form_check_box().unwrap_err();
    assert!(err.contains("developer.toggleCheckBox"), "{err}");
    assert!(v.can_redo(), "refused tick keeps the seeded redo");
    let err = v.choose_form_item(0).unwrap_err();
    assert!(err.contains("developer.chooseItem"), "{err}");
    assert!(v.can_redo(), "refused choose keeps the seeded redo");
    let err = v.set_form_date("2027-01-02").unwrap_err();
    assert!(err.contains("developer.setDate"), "{err}");
    assert!(v.can_redo(), "refused set-date keeps the seeded redo");
    let err = v.remove_form_control().unwrap_err();
    assert!(
        err.contains("developer.removeControl") && err.contains("protected"),
        "{err}"
    );
    assert!(v.can_redo(), "refused remove keeps the seeded redo");
    let state = v.forms_state();
    assert_eq!(state.body_controls, 1, "no form act landed");
    let control = state.at_caret.expect("the control still stands");
    assert_eq!(control.kind, FormControlKind::RichText);
    assert_eq!(control.title, "Field", "no properties landed");
    assert_eq!(body_text(&v), text, "refusals edit nothing");
    assert_eq!(
        v.paragraph_selection_bytes(),
        selection,
        "refusals leave the caret where they found it"
    );
    assert_eq!(v.save_selection(), saved, "saved selection stays exact");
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
    // The consumer: Redo still applies exactly the
    // undone edit, inside the control that stood
    // through the refusals.
    v.redo().unwrap();
    assert_eq!(
        body_text(&v),
        seeded_body,
        "redo reapplies the seeded edit exactly, whole body, nothing twice"
    );
    assert!(!v.can_redo(), "the seeded redo is spent, not duplicated");
    assert_eq!(v.forms_state().body_controls, 1, "the control still stands");
    v.nav("caret.docStart", false).unwrap();
    assert_eq!(
        v.forms_state().at_caret.expect("back in the control"),
        seeded_control,
        "the rich-text contents after Redo stand exactly as first edited"
    );

    // Setting entries at its own list caret, with
    // a right-kind choose beside it: same seeded
    // redo, same read-only refusals, Redo the
    // consumer again.
    let mut v = view("Size: ");
    v.nav("caret.docEnd", false).unwrap();
    let control = v
        .insert_form_control(
            FormControlKind::DropDown,
            "Size",
            "size",
            &items(&["S", "M"]),
            None,
        )
        .unwrap();
    assert_eq!(control.kind, FormControlKind::DropDown);
    v.nav("caret.docStart", false).unwrap();
    let unseeded_body = body_text(&v);
    v.insert_text("Seed ").unwrap();
    assert!(
        body_text(&v).contains("Seed Size:"),
        "the seeded edit lands: {:?}",
        body_text(&v)
    );
    let seeded_body = body_text(&v);
    v.nav("caret.docEnd", false).unwrap();
    v.nav("caret.left", false).unwrap();
    let seeded_control = v
        .forms_state()
        .at_caret
        .expect("in the list after the seeded edit");
    assert_eq!(seeded_control.kind, FormControlKind::DropDown);
    v.undo().unwrap();
    assert!(v.can_redo(), "edit undone, redo seeded");
    assert_eq!(
        body_text(&v),
        unseeded_body,
        "undo took the seeded edit back, exactly"
    );
    v.nav("caret.docEnd", false).unwrap();
    v.nav("caret.left", false).unwrap();
    let control = v.forms_state().at_caret.expect("in the list");
    assert_eq!(control.kind, FormControlKind::DropDown);
    assert!(v.can_redo(), "stepping into the list keeps the seeded redo");
    let selection = v.paragraph_selection_bytes();
    let saved = v.save_selection();
    let dirty = v.dirty();
    let undo = v.can_undo();
    let content = v.content_revision();
    let paint = v.paint_generation();
    let edits = v.edits_since_save();
    let text = body_text(&v);
    v.session.also_selected = vec![Pos::body(0, 0)];
    v.session.doc.settings.protection = Some("readOnly".into());
    let err = v.set_form_items(&items(&["X", "Y"])).unwrap_err();
    assert!(
        err.contains("developer.properties") && err.contains("protected"),
        "{err}"
    );
    assert!(v.can_redo(), "refused set-entries keeps the seeded redo");
    let err = v.choose_form_item(1).unwrap_err();
    assert!(err.contains("developer.chooseItem"), "{err}");
    assert!(v.can_redo(), "refused choose keeps the seeded redo");
    let err = v.toggle_form_check_box().unwrap_err();
    assert!(err.contains("developer.toggleCheckBox"), "{err}");
    assert!(v.can_redo(), "refused tick keeps the seeded redo");
    let err = v.set_form_date("2027-01-02").unwrap_err();
    assert!(err.contains("developer.setDate"), "{err}");
    assert!(v.can_redo(), "refused set-date keeps the seeded redo");
    let err = v
        .insert_form_control(FormControlKind::CheckBox, "", "", &[], None)
        .unwrap_err();
    assert!(
        err.contains("developer.checkBox") && err.contains("protected"),
        "{err}"
    );
    assert!(v.can_redo(), "refused insert keeps the seeded redo");
    let err = v
        .apply_form_properties(&FormProperties {
            title: "Renamed".into(),
            ..FormProperties::default()
        })
        .unwrap_err();
    assert!(
        err.contains("developer.properties") && err.contains("protected"),
        "{err}"
    );
    assert!(v.can_redo(), "refused properties keep the seeded redo");
    let err = v.remove_form_control().unwrap_err();
    assert!(
        err.contains("developer.removeControl") && err.contains("protected"),
        "{err}"
    );
    assert!(v.can_redo(), "refused remove keeps the seeded redo");
    let state = v.forms_state();
    assert_eq!(state.body_controls, 1, "no form act landed");
    let control = state.at_caret.expect("the list still stands");
    assert_eq!(control.kind, FormControlKind::DropDown);
    assert_eq!(control.title, "Size", "no properties landed");
    assert_eq!(
        control
            .items
            .iter()
            .map(|item| item.display.as_str())
            .collect::<Vec<_>>(),
        ["S", "M"],
        "the refused entries left the list standing"
    );
    assert_eq!(body_text(&v), text, "refusals edit nothing");
    assert_eq!(
        v.paragraph_selection_bytes(),
        selection,
        "refusals leave the caret where they found it"
    );
    assert_eq!(v.save_selection(), saved, "saved selection stays exact");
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
    v.redo().unwrap();
    assert_eq!(
        body_text(&v),
        seeded_body,
        "redo reapplies the seeded edit exactly, whole body, nothing twice"
    );
    assert!(!v.can_redo(), "the seeded redo is spent, not duplicated");
    assert_eq!(v.forms_state().body_controls, 1, "the list still stands");
    v.nav("caret.docEnd", false).unwrap();
    v.nav("caret.left", false).unwrap();
    assert_eq!(
        v.forms_state().at_caret.expect("back in the list"),
        seeded_control,
        "redo reapplies the seeded edit, not the refused entries: \
         the whole list stands exactly as first edited"
    );
}

#[test]
fn forms_round_trip_docx() {
    let dir = temp_dir("round-trip");
    let mut v = view("Name:  Agree:  Size: ");
    v.set_paragraph_selection_bytes(6, 6);
    v.insert_form_control(FormControlKind::PlainText, "Full name", "name", &[], None)
        .unwrap();
    v.insert_text("Ada").unwrap();
    v.nav("caret.docEnd", false).unwrap();
    v.insert_form_control(FormControlKind::CheckBox, "Agree", "agree", &[], None)
        .unwrap();
    v.toggle_form_check_box().unwrap();
    v.nav("caret.docEnd", false).unwrap();
    v.insert_form_control(
        FormControlKind::DropDown,
        "Size",
        "size",
        &items(&["Small", "Large"]),
        None,
    )
    .unwrap();
    v.choose_form_item(1).unwrap();
    let path = dir.join("forms.docx");
    v.save_to(&path).unwrap();

    let mut reopened = DocumentView::open_path(&path).unwrap();
    assert_eq!(reopened.forms_state().body_controls, 3);
    assert!(
        body_text(&reopened).contains("Ada"),
        "{:?}",
        body_text(&reopened)
    );
    assert!(
        body_text(&reopened).contains("Large"),
        "{:?}",
        body_text(&reopened)
    );
    // The check box stands ticked: walk the body
    // controls through the document itself.
    let kinds: Vec<String> = reopened
        .session
        .doc
        .control_ranges(StoryRef::Body)
        .iter()
        .map(|range| format!("{:?}", range.control.kind))
        .collect();
    assert!(
        kinds.iter().any(|kind| kind.contains("checked: true")),
        "{kinds:?}"
    );
    std::fs::remove_dir_all(&dir).ok();
}

fn pos(block: usize, off: usize) -> Pos {
    Pos {
        story: StoryRef::Body,
        path: wordcraft_engine::doc::Path::top(block),
        off,
    }
}

#[test]
fn insert_in_toc_entries_refuses() {
    // A plain TOC is no batch-25/26/27 generated
    // list, so the generated-regions guard alone let
    // a control into its entries, where the next TOC
    // update deletes it with the old entries (Dot
    // PR #49 P2). The guard is by location over the
    // list-entry regions, TOC included: a caret in
    // an entry and a selection crossing out of the
    // entries refuse, the main text after them does
    // not.
    let mut v = view("Alpha\nBody text.\nBeta\nMore text.");
    v.set_para_style(ParaStyle::Heading1).unwrap();
    v.nav("caret.paraDown", false).unwrap();
    v.nav("caret.paraDown", false).unwrap();
    v.set_para_style(ParaStyle::Heading2).unwrap();
    v.nav("caret.docStart", false).unwrap();
    v.insert_toc(3).unwrap();
    assert!(v.has_toc());
    let entry = v
        .session
        .doc
        .body
        .iter()
        .position(|block| {
            block.as_para().is_some_and(|para| {
                para.props
                    .style
                    .as_deref()
                    .is_some_and(|style| style.starts_with("TOC") && style != "TOCHeading")
            })
        })
        .expect("a TOC entry paragraph");
    let content = v.content_revision();
    let before = body_text(&v);

    v.session.sel = Selection::caret(pos(entry, 2));
    let err = v
        .insert_form_control(FormControlKind::PlainText, "", "", &[], None)
        .unwrap_err();
    assert!(err.contains("generated list"), "why: {err}");

    // A selection starting in an entry and ending in
    // the main text crosses the entries: replacing
    // or wrapping it would take part of the list.
    v.nav("caret.docEnd", false).unwrap();
    let end = v.session.sel.focus.clone();
    v.session.sel = Selection {
        anchor: pos(entry, 2),
        focus: end,
    };
    assert!(
        v.insert_form_control(FormControlKind::RichText, "", "", &[], None)
            .is_err(),
        "crossing out of the entries refuses"
    );
    assert_eq!(body_text(&v), before, "refusals mutate nothing");
    assert_eq!(v.content_revision(), content, "refusals bump nothing");
    assert_eq!(v.forms_state().body_controls, 0);
    assert!(v.has_toc(), "the table stands");

    // The main text after the entries inserts freely.
    v.nav("caret.docEnd", false).unwrap();
    v.insert_form_control(FormControlKind::CheckBox, "", "", &[], None)
        .unwrap();
    assert_eq!(v.forms_state().body_controls, 1);

    // An imported TOC range field's result is entries
    // too, end marker included: a caret inside the
    // entry text and one at its end marker refuse.
    use wordcraft_engine::doc::props::CharProps;
    use wordcraft_engine::doc::{InlineObject, Path};
    let mut doc = wordcraft_engine::doc::Document::from_text("Contents\nOld entry\t9\nAlpha");
    {
        let entry = doc.para_mut(StoryRef::Body, &Path::top(1)).unwrap();
        entry.props.style = Some("TOC1".into());
        let n = entry.len();
        entry
            .insert_object(n, InlineObject::FieldEnd, &CharProps::default())
            .unwrap();
        entry
            .insert_object(
                0,
                InlineObject::FieldStart {
                    instr: "TOC \\o \"1-3\" \\h".into(),
                    locked: false,
                    dirty: false,
                },
                &CharProps::default(),
            )
            .unwrap();
    }
    let mut v = DocumentView::from_session(Session::new(doc), "b32".into());
    let content = v.content_revision();
    let before = body_text(&v);
    let entry_len = v.session.doc.body[1].as_para().unwrap().len();
    for off in [5, entry_len - 3] {
        v.session.sel = Selection::caret(pos(1, off));
        assert!(
            v.insert_form_control(FormControlKind::PlainText, "", "", &[], None)
                .is_err(),
            "imported entry at {off} refuses"
        );
    }
    assert_eq!(body_text(&v), before, "refusals mutate nothing");
    assert_eq!(v.content_revision(), content, "refusals bump nothing");
    assert_eq!(v.forms_state().body_controls, 0);
    v.session.sel = Selection::caret(pos(2, 0));
    v.insert_form_control(FormControlKind::CheckBox, "", "", &[], None)
        .unwrap();
    assert_eq!(v.forms_state().body_controls, 1);
}

/// A plain-text control wrapping "inside" in
/// "Before inside after.", with its start and end
/// marker offsets in the paragraph.
fn with_control() -> (DocumentView, usize, usize) {
    let mut v = view("Before inside after.");
    v.set_paragraph_selection_bytes(7, 13);
    v.insert_form_control(FormControlKind::PlainText, "", "", &[], None)
        .unwrap();
    let range = &v.session.doc.control_ranges(StoryRef::Body)[0];
    let (start, end) = (range.start.off, range.end.off);
    (v, start, end)
}

fn select(v: &mut DocumentView, from: usize, to: usize) {
    v.session.sel = Selection {
        anchor: pos(0, from),
        focus: pos(0, to),
    };
}

#[test]
fn insert_partially_overlapping_a_control_refuses() {
    // A selection holding part of an existing
    // control but not all of it crosses its
    // boundary: wrapping nests the new markers
    // across that boundary and replacing deletes
    // one marker and orphans the other, splitting
    // the control behind a success claim (Dot
    // PR #49 P2). Every partial overlap refuses
    // whole; wholly inside, wholly around, exact,
    // adjacent, and caret inserts stand.
    let marker = wordcraft_engine::doc::para::OBJ.len_utf8();
    let (mut v, start, end) = with_control();
    let content_start = start + marker;
    let whole_end = end + marker;
    let content = v.content_revision();
    let before = body_text(&v);
    for (from, to, kind) in [
        // Crossing the end boundary, wrapping.
        (content_start + 2, whole_end + 3, FormControlKind::RichText),
        // Crossing the start boundary, replacing.
        (start - 3, content_start + 2, FormControlKind::CheckBox),
        // The start marker without the end marker.
        (start, content_start + 2, FormControlKind::RichText),
        // The end marker without the start marker.
        (content_start + 2, whole_end, FormControlKind::RichText),
        // Both markers' span short of the end marker.
        (start, end, FormControlKind::RichText),
    ] {
        select(&mut v, from, to);
        let err = v.insert_form_control(kind, "", "", &[], None).unwrap_err();
        assert!(err.contains("boundary"), "{from}..{to}: {err}");
    }
    assert_eq!(body_text(&v), before, "refusals mutate nothing");
    assert_eq!(v.content_revision(), content, "refusals bump nothing");
    assert_eq!(v.forms_state().body_controls, 1);
    assert!(!v.session.doc.has_unbalanced_controls());

    // Wholly inside the content nests, exact content
    // included.
    for (from, to) in [(content_start + 1, content_start + 4), (content_start, end)] {
        let (mut v, start, end) = with_control();
        select(&mut v, from, to);
        let _ = (start, end);
        v.insert_form_control(FormControlKind::RichText, "", "", &[], None)
            .unwrap();
        assert_eq!(v.forms_state().body_controls, 2, "{from}..{to} nests");
        assert!(!v.session.doc.has_unbalanced_controls());
    }

    // Wholly around the control, markers included —
    // exact whole and wider — wraps it whole.
    for (from, to) in [(start, whole_end), (start - 3, whole_end + 3)] {
        let (mut v, _, _) = with_control();
        select(&mut v, from, to);
        v.insert_form_control(FormControlKind::RichText, "", "", &[], None)
            .unwrap();
        assert_eq!(v.forms_state().body_controls, 2, "{from}..{to} wraps");
        assert!(!v.session.doc.has_unbalanced_controls());
    }

    // Hard against a marker on either side is
    // outside, not partial.
    for (from, to) in [(0, start), (whole_end, whole_end + 6)] {
        let (mut v, _, _) = with_control();
        select(&mut v, from, to);
        v.insert_form_control(FormControlKind::RichText, "", "", &[], None)
            .unwrap();
        assert_eq!(v.forms_state().body_controls, 2, "{from}..{to} adjacent");
        assert!(!v.session.doc.has_unbalanced_controls());
    }

    // A caret inside inserts nested, as before.
    let (mut v, start, _) = with_control();
    v.session.sel = Selection::caret(pos(0, start + marker + 2));
    v.insert_form_control(FormControlKind::CheckBox, "", "", &[], None)
        .unwrap();
    assert_eq!(v.forms_state().body_controls, 2);
    assert!(!v.session.doc.has_unbalanced_controls());
}
