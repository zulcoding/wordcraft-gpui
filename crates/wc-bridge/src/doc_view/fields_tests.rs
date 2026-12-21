//! Batch 31 tests: fields panel (engine
//! `insert.field`, `fields.selected` / `next` /
//! `previous` / `toggleCode` / `setCode` / `lock` /
//! `unlock` / `unlink`, `view.fieldCodes`) through
//! the bridge API the shell uses. Insert and update,
//! code view, lock honesty, unlink, generated-list
//! refusals, protected honesty, and `.docx`
//! round-trip included.

use super::*;

fn view(text: &str) -> DocumentView {
    let mut v = DocumentView::from_session(
        Session::new(wordcraft_engine::doc::Document::from_text(text)),
        "b31".into(),
    );
    v.nav("caret.docStart", false).unwrap();
    v
}

fn body_text(v: &DocumentView) -> String {
    v.session.doc.plain_text(StoryRef::Body)
}

fn temp_dir(tag: &str) -> super::test_support::TestTempDir {
    super::test_support::temp_dir(&format!("fields-{tag}"))
}

#[test]
fn insert_walk_lock_update_and_unlink() {
    // No fields yet: state says so, and every
    // selected-field action refuses without bumping
    // the content revision.
    let mut v = view("Made by  on page .");
    v.session.doc.core.creator = "Ada".into();
    v.session.doc.core.title = "Report".into();
    let state = v.fields_state();
    assert_eq!((state.body_fields, state.body_locked), (0, 0));
    assert!(state.selected.is_empty());
    assert!(!state.field_codes);
    let content = v.content_revision();
    assert!(v.go_to_field(true).is_err());
    assert!(v.set_selected_fields_locked(true).is_err());
    assert!(v.unlink_selected_fields().is_err());
    assert!(v.toggle_selected_field_code().is_err());
    assert!(v.set_field_code("TITLE").is_err());
    assert_eq!(v.content_revision(), content, "refusals bump nothing");

    // Insert AUTHOR over the gap and PAGE at the end:
    // results stand computed by the engine, and the
    // caret lands after each field with that field
    // the selected one.
    v.set_paragraph_selection_bytes(8, 8);
    assert_eq!(v.insert_field(FieldKind::Author).unwrap(), "AUTHOR");
    assert!(
        body_text(&v).contains("Made by Ada on page ."),
        "{:?}",
        body_text(&v)
    );
    let state = v.fields_state();
    assert_eq!((state.body_fields, state.body_locked), (1, 0));
    assert_eq!(state.selected.len(), 1);
    assert_eq!(state.selected[0].instr, "AUTHOR");
    assert!(!state.selected[0].locked && !state.selected[0].range && !state.selected[0].code);
    v.nav("caret.docEnd", false).unwrap();
    assert_eq!(v.insert_field(FieldKind::Page).unwrap(), "PAGE");
    // A PAGE field's number is computed in the
    // layout, not cached as its result: the plain
    // text stands empty there and the page shows 1.
    assert!(body_text(&v).ends_with("page ."), "{:?}", body_text(&v));
    assert_eq!(v.fields_state().selected[0].instr, "PAGE");
    assert_eq!(v.fields_state().body_fields, 2);

    // Walking wraps in both directions and is pure
    // navigation: no content revision, no dirty move.
    let content = v.content_revision();
    let dirty = v.dirty();
    v.nav("caret.docStart", false).unwrap();
    assert_eq!(v.go_to_field(true).unwrap().instr, "AUTHOR");
    assert_eq!(v.go_to_field(true).unwrap().instr, "PAGE");
    assert_eq!(v.go_to_field(true).unwrap().instr, "AUTHOR", "wraps");
    assert_eq!(v.go_to_field(false).unwrap().instr, "PAGE", "wraps back");
    assert_eq!(v.content_revision(), content, "walking edits nothing");
    assert_eq!(v.dirty(), dirty);

    // Lock AUTHOR: an update after the author changes
    // keeps its result; unlock and it follows again.
    assert_eq!(v.go_to_field(false).unwrap().instr, "AUTHOR");
    assert_eq!(v.set_selected_fields_locked(true).unwrap(), 1);
    let state = v.fields_state();
    assert_eq!((state.body_fields, state.body_locked), (2, 1));
    assert!(state.selected[0].locked);
    v.session.doc.core.creator = "Grace".into();
    v.update_fields().unwrap();
    assert!(
        body_text(&v).contains("Made by Ada"),
        "locked keeps: {:?}",
        body_text(&v)
    );
    assert_eq!(v.set_selected_fields_locked(false).unwrap(), 1);
    v.update_fields().unwrap();
    assert!(
        body_text(&v).contains("Made by Grace"),
        "unlocked follows: {:?}",
        body_text(&v)
    );

    // Re-coding the selected field updates its result
    // in the same step; undo brings the old code back.
    assert_eq!(v.set_field_code("TITLE").unwrap(), "TITLE");
    assert!(
        body_text(&v).contains("Made by Report"),
        "{:?}",
        body_text(&v)
    );
    assert_eq!(v.fields_state().selected[0].instr, "TITLE");
    v.undo().unwrap();
    assert_eq!(v.fields_state().selected[0].instr, "AUTHOR");
    v.redo().unwrap();
    assert_eq!(v.fields_state().selected[0].instr, "TITLE");

    // Code view for the selected field only, then for
    // every field: the second is paint-only.
    assert_eq!(v.toggle_selected_field_code().unwrap(), 1);
    assert!(v.fields_state().selected[0].code);
    assert_eq!(v.toggle_selected_field_code().unwrap(), 1);
    assert!(!v.fields_state().selected[0].code);
    let content = v.content_revision();
    let paint = v.paint_generation();
    let dirty = v.dirty();
    assert!(v.set_field_codes(true).unwrap());
    assert!(v.fields_state().field_codes);
    assert_eq!(v.content_revision(), content, "code view edits nothing");
    assert_eq!(v.dirty(), dirty);
    assert!(v.paint_generation() > paint, "scenes refresh");
    let paint = v.paint_generation();
    assert!(v.set_field_codes(true).unwrap(), "same value is a no-op");
    assert_eq!(v.paint_generation(), paint);
    assert!(!v.set_field_codes(false).unwrap());

    // Unlink turns the field into the text it shows;
    // undo restores the field.
    assert_eq!(v.unlink_selected_fields().unwrap(), 1);
    assert_eq!(v.fields_state().body_fields, 1);
    assert!(
        body_text(&v).contains("Made by Report"),
        "{:?}",
        body_text(&v)
    );
    v.undo().unwrap();
    assert_eq!(v.fields_state().body_fields, 2);
}

#[test]
fn custom_codes_and_refusals() {
    let mut v = view("Words:  total.");
    v.set_paragraph_selection_bytes(7, 7);
    assert_eq!(v.insert_field_code("  NUMWORDS  ").unwrap(), "NUMWORDS");
    assert_eq!(v.fields_state().body_fields, 1);
    assert!(
        body_text(&v).contains("Words: 2 total."),
        "result computed: {:?}",
        body_text(&v)
    );

    // Every offered kind inserts its own instruction.
    for kind in FieldKind::ALL {
        v.nav("caret.docEnd", false).unwrap();
        assert_eq!(v.insert_field(kind).unwrap(), kind.instr());
    }
    assert_eq!(v.fields_state().body_fields, 1 + FieldKind::ALL.len());

    // Bad codes refuse before anything runs: empty,
    // control characters, over the engine cap, and
    // the generated lists their own panels own.
    v.set_paragraph_selection_bytes(0, 5);
    let content = v.content_revision();
    for code in [
        "",
        "   ",
        "PAGE\nNUMPAGES",
        "TOC \\o \"1-3\"",
        "BIBLIOGRAPHY",
        "INDEX",
        "TOA",
        "TOC \\c \"Figure\"",
    ] {
        assert!(v.insert_field_code(code).is_err(), "refuses {code:?}");
        assert!(v.set_field_code(code).is_err(), "refuses re-code {code:?}");
    }
    assert!(v.insert_field_code(&"P".repeat(4097)).is_err());
    assert_eq!(v.selected_text(), "Words", "selection intact");
    assert_eq!(v.content_revision(), content, "refusals bump nothing");
}

#[test]
fn generated_list_refuses_recode_and_unlink() {
    // A table of contents is a field, counted as one,
    // but the fields panel neither re-codes nor
    // unlinks it — the TOC panel owns its removal.
    let mut v = view("Alpha\nBody text.\nBeta\nMore text.");
    v.set_para_style(ParaStyle::Heading1).unwrap();
    v.nav("caret.paraDown", false).unwrap();
    v.nav("caret.paraDown", false).unwrap();
    v.set_para_style(ParaStyle::Heading2).unwrap();
    v.nav("caret.docStart", false).unwrap();
    v.insert_toc(3).unwrap();
    assert!(v.has_toc());
    v.select_all().unwrap();
    let state = v.fields_state();
    assert!(state.body_fields >= 1, "the TOC counts: {state:?}");
    assert!(
        state.selected.iter().any(|f| f.instr.starts_with("TOC")),
        "selected names it: {state:?}"
    );
    let content = v.content_revision();
    assert!(v.unlink_selected_fields().is_err());
    assert_eq!(v.content_revision(), content, "refusal changes nothing");
    assert!(v.has_toc(), "the list stands");
    // Walking to it and locking it stay available.
    v.nav("caret.docStart", false).unwrap();
    let field = v.go_to_field(true).unwrap();
    assert!(field.instr.starts_with("TOC"), "{field:?}");
    assert!(v.set_field_code("PAGE").is_err(), "no re-coding a list");
    assert_eq!(v.set_selected_fields_locked(true).unwrap(), 1);
    assert_eq!(v.set_selected_fields_locked(false).unwrap(), 1);
}

#[test]
fn nested_pageref_in_generated_entries_refuses_recode_and_unlink() {
    // A TOC entry's page number is a PAGEREF field
    // nested in the generated entries: its own
    // instruction is ordinary, so an instruction-only
    // guard let the fields panel re-code or unlink it
    // and corrupt the entry the next TOC update owns
    // (Dot PR #48). The guard is by location: a field
    // standing inside generated entries refuses, an
    // ordinary PAGEREF in the main text stays editable.
    let mut v = view("Alpha\nBody text.\nBeta\nMore text.");
    v.set_para_style(ParaStyle::Heading1).unwrap();
    v.nav("caret.paraDown", false).unwrap();
    v.nav("caret.paraDown", false).unwrap();
    v.set_para_style(ParaStyle::Heading2).unwrap();
    v.nav("caret.docStart", false).unwrap();
    v.insert_toc(3).unwrap();
    assert!(v.has_toc());

    // Walk to the first entry's PAGEREF and try both
    // edits: both refuse and nothing moves.
    let walk_to_pageref = |v: &mut DocumentView| {
        v.nav("caret.docStart", false).unwrap();
        loop {
            let field = v.go_to_field(true).unwrap();
            if field.instr.starts_with("PAGEREF") {
                return field;
            }
        }
    };
    let nested = walk_to_pageref(&mut v);
    assert!(nested.instr.starts_with("PAGEREF"), "{nested:?}");
    let content = v.content_revision();
    let before = body_text(&v);
    let fields = v.fields_state().body_fields;
    assert!(v.set_field_code("PAGE").is_err(), "no re-coding an entry");
    assert!(v.unlink_selected_fields().is_err(), "no unlinking an entry");
    assert_eq!(body_text(&v), before, "refusals mutate nothing");
    assert_eq!(v.content_revision(), content, "refusals bump nothing");
    assert_eq!(v.fields_state().body_fields, fields);
    assert!(v.has_toc(), "the list stands");

    // An ordinary PAGEREF in the main text — a page
    // cross-reference after the entries — re-codes
    // freely: the location guard, not the PAGEREF
    // name, is what refused above.
    v.nav("caret.docEnd", false).unwrap();
    v.insert_cross_reference(&CrossRefKind::Heading, "Alpha", CrossRefShow::Page)
        .unwrap();
    let ordinary = v.fields_state().selected[0].clone();
    assert!(ordinary.instr.starts_with("PAGEREF"), "{ordinary:?}");
    let ordinary_at = wordcraft_engine::cmd::fields::selected(&v.session)[0]
        .at
        .clone();
    let recoded = match ordinary.instr.strip_suffix(" \\h") {
        Some(base) => base.to_string(),
        None => format!("{} \\h", ordinary.instr),
    };
    assert_eq!(v.set_field_code(&recoded).unwrap(), recoded);
    assert_eq!(v.fields_state().selected[0].instr, recoded);

    // A selection holding both the nested entry
    // PAGEREF and the ordinary one (but not the TOC
    // field itself) refuses unlink whole: the
    // ordinary field is not unlinked on the way to
    // the refusal.
    walk_to_pageref(&mut v);
    let nested_at = wordcraft_engine::cmd::fields::selected(&v.session)[0]
        .at
        .clone();
    v.nav("caret.docEnd", false).unwrap();
    let end = v.session.sel.focus.clone();
    v.session.sel = Selection {
        anchor: nested_at,
        focus: end,
    };
    let selected = v.fields_state().selected;
    assert!(
        selected
            .iter()
            .filter(|f| f.instr.starts_with("PAGEREF"))
            .count()
            >= 2
            && !selected.iter().any(|f| f.instr.starts_with("TOC")),
        "mixed selection, no list field: {selected:?}"
    );
    let content = v.content_revision();
    let before = body_text(&v);
    let fields = v.fields_state().body_fields;
    assert!(v.unlink_selected_fields().is_err(), "mixed unlink refuses");
    assert_eq!(body_text(&v), before, "refusal is atomic");
    assert_eq!(v.content_revision(), content);
    assert_eq!(
        v.fields_state().body_fields,
        fields,
        "ordinary field stands"
    );

    // The ordinary PAGEREF alone unlinks, and the
    // table with its nested entry fields stands.
    v.session.sel = Selection::caret(ordinary_at);
    assert_eq!(v.unlink_selected_fields().unwrap(), 1);
    assert_eq!(v.fields_state().body_fields, fields - 1);
    assert!(v.has_toc(), "the list stands");
    let nested = walk_to_pageref(&mut v);
    assert!(
        nested.instr.starts_with("PAGEREF"),
        "entries intact: {nested:?}"
    );
}

#[test]
fn protected_document_refuses_edits_not_navigation() {
    let mut v = view("By .");
    v.session.doc.core.creator = "Ada".into();
    v.set_paragraph_selection_bytes(3, 3);
    v.insert_field(FieldKind::Author).unwrap();
    v.session.doc.settings.protection = Some("readOnly".into());
    let content = v.content_revision();
    let before = body_text(&v);
    v.nav("caret.docStart", false).unwrap();
    assert_eq!(
        v.go_to_field(true).unwrap().instr,
        "AUTHOR",
        "walking works"
    );
    assert!(v.insert_field(FieldKind::Page).is_err());
    assert!(v.set_selected_fields_locked(true).is_err());
    assert!(v.unlink_selected_fields().is_err());
    assert!(v.set_field_code("TITLE").is_err());
    assert_eq!(body_text(&v), before, "protected refusals mutate nothing");
    assert_eq!(v.content_revision(), content);
    // Code view is a view preference, not an edit.
    assert!(v.set_field_codes(true).unwrap());
    assert!(!v.set_field_codes(false).unwrap());
}

#[test]
fn fields_round_trip_docx() {
    let dir = temp_dir("round-trip");
    let mut v = view("By  page ");
    v.session.doc.core.creator = "Ada".into();
    v.set_paragraph_selection_bytes(3, 3);
    v.insert_field(FieldKind::Author).unwrap();
    v.nav("caret.docEnd", false).unwrap();
    v.insert_field(FieldKind::Page).unwrap();
    v.go_to_field(false).unwrap();
    v.set_selected_fields_locked(true).unwrap();
    let path = dir.join("fields.docx");
    v.save_to(&path).unwrap();
    let mut reopened = DocumentView::open_path(&path).unwrap();
    let state = reopened.fields_state();
    assert_eq!((state.body_fields, state.body_locked), (2, 1), "{state:?}");
    assert!(
        body_text(&reopened).contains("By Ada page "),
        "{:?}",
        body_text(&reopened)
    );
    reopened.nav("caret.docStart", false).unwrap();
    assert_eq!(reopened.go_to_field(true).unwrap().instr, "AUTHOR");
    assert!(!reopened.fields_state().selected[0].locked);
    assert_eq!(reopened.go_to_field(true).unwrap().instr, "PAGE");
    assert!(reopened.fields_state().selected[0].locked, "lock survives");
}

#[test]
fn refused_update_fields_keeps_autocap_pronoun_continuation() {
    // Batch 75 (the batch-68 class): the AutoCorrect
    // continuation behind an auto-capitalised `I ` —
    // Backspace restores the lowercase `i` the user
    // typed — is engine-private state no snapshot
    // covers. Running a protected Update Fields into
    // the guard and rolling back cleared it, so a
    // refusal that changed nothing ate the reversal
    // and the Backspace after it left `I` standing.
    // The guard's refusal is now asked for at the
    // standing selection before shared text is split
    // or anything runs — of `references.updateFields`
    // where no table stands, of
    // `references.updateToc` where one stands and
    // runs first — so no command runs, no snapshot
    // restores, and the reversal survives both.
    for with_toc in [false, true] {
        let mut v = view("Tail");
        if with_toc {
            v.nav("caret.docEnd", false).unwrap();
            assert!(!v.insert_toc(3).unwrap(), "new table inserted");
            assert!(v.has_toc(), "table of contents stands");
            v.nav("caret.docStart", false).unwrap();
        }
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
        let text = body_text(&v);
        v.session.also_selected = vec![Pos::body(0, 0)];
        v.session.doc.settings.protection = Some("readOnly".into());
        let err = v.update_fields().unwrap_err();
        let command = if with_toc {
            "references.updateToc"
        } else {
            "references.updateFields"
        };
        assert!(err.contains(command) && err.contains("protected"), "{err}");
        assert_eq!(body_text(&v), text, "refusal edits nothing");
        assert_eq!(
            v.paragraph_selection_bytes(),
            selection,
            "refusal leaves the caret where it found it"
        );
        assert_eq!(v.save_selection(), saved, "saved selection stays exact");
        assert_eq!(v.can_redo(), redo, "refusal keeps redo");
        assert_eq!(v.dirty(), dirty, "refusal keeps dirty");
        assert_eq!(v.can_undo(), undo, "refusal keeps undo");
        assert_eq!(v.content_revision(), content, "refusal bumps nothing");
        assert_eq!(v.paint_generation(), paint, "refusal repaints nothing");
        assert_eq!(v.edits_since_save(), edits, "refusal save-counts nothing");
        assert_eq!(
            v.session.also_selected,
            vec![Pos::body(0, 0)],
            "the secondary selection stands through the refusal"
        );
        v.session.also_selected.clear();
        v.session.doc.settings.protection = None;
        // The consumer: Backspace over the space after
        // `I` restores the typed lowercase.
        v.backspace().unwrap();
        assert_eq!(
            v.paragraph_text(),
            "iTail",
            "the lowercase-i reversal survives the refused update (toc={with_toc})"
        );
    }
}

#[test]
fn refused_field_acts_keep_autocap_pronoun_continuation() {
    // Batch 78 (the batch-68 class, the direct-run
    // field acts batch 75 left beside Update Fields):
    // the AutoCorrect continuation behind an
    // auto-capitalised `I ` — Backspace restores the
    // lowercase `i` the user typed — is engine-private
    // state a failed command run clears. Running a
    // protected field insert, re-code, code flip,
    // lock, unlock, or unlink into the guard cleared
    // it, so a refusal that changed nothing ate the
    // reversal and the Backspace after it left `I`
    // standing. The guard's refusal is now asked for
    // at the standing selection before any command
    // runs, so no command runs and the reversal
    // survives all of them.
    let mut v = view("Tail");
    v.session.doc.core.creator = "Ada".into();
    v.session.doc.core.title = "Report".into();
    v.set_paragraph_selection_bytes(0, 0);
    assert_eq!(v.insert_field(FieldKind::Author).unwrap(), "AUTHOR");
    // Typed as the keyboard types it, letter then
    // space, in front of the standing field: the
    // caret the space leaves stands against the
    // field, so it is the selected one the re-code,
    // flip, lock, unlock, and unlink below are
    // judged on.
    v.nav("caret.docStart", false).unwrap();
    v.insert_text("i").unwrap();
    v.insert_text(" ").unwrap();
    assert_eq!(
        v.paragraph_text(),
        "I AdaTail",
        "AutoCorrect capitalised the pronoun"
    );
    let selected = wordcraft_engine::cmd::fields::selected(&v.session);
    assert_eq!(selected.len(), 1, "the standing field is selected");
    assert_eq!(selected[0].instr, "AUTHOR");
    assert!(!selected[0].locked && !selected[0].code);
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
    let err = v.insert_field(FieldKind::Page).unwrap_err();
    assert!(
        err.contains("insert.field") && err.contains("protected"),
        "{err}"
    );
    let err = v.insert_field_code("TITLE").unwrap_err();
    assert!(
        err.contains("insert.field") && err.contains("protected"),
        "{err}"
    );
    let err = v.set_field_code("TITLE").unwrap_err();
    assert!(
        err.contains("fields.setCode") && err.contains("protected"),
        "{err}"
    );
    let err = v.toggle_selected_field_code().unwrap_err();
    assert!(
        err.contains("fields.toggleCode") && err.contains("protected"),
        "{err}"
    );
    let err = v.set_selected_fields_locked(true).unwrap_err();
    assert!(
        err.contains("fields.lock") && err.contains("protected"),
        "{err}"
    );
    let err = v.set_selected_fields_locked(false).unwrap_err();
    assert!(
        err.contains("fields.unlock") && err.contains("protected"),
        "{err}"
    );
    let err = v.unlink_selected_fields().unwrap_err();
    assert!(
        err.contains("fields.unlink") && err.contains("protected"),
        "{err}"
    );
    let selected = wordcraft_engine::cmd::fields::selected(&v.session);
    assert_eq!(selected.len(), 1, "the standing field still stands");
    assert_eq!(selected[0].instr, "AUTHOR", "no re-code landed");
    assert!(
        !selected[0].locked && !selected[0].code,
        "no lock or code flip landed"
    );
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
    assert_eq!(
        v.paragraph_text(),
        "iAdaTail",
        "the lowercase-i reversal survives the refused field acts"
    );
    assert_eq!(
        v.fields_state().body_fields,
        1,
        "no field inserted or unlinked"
    );
}

#[test]
fn field_act_inside_editable_region_still_lands() {
    // Batch 78 (Dot PR #95 P3): the blanket read-only
    // pin above cannot tell a guard probe that asks
    // the engine's judgement from one that denies
    // every protected field act. Paired case: with an
    // editable exception standing, locking the field
    // inside it lands, and locking the field outside
    // it refuses — the probe lets both through (an
    // exception the author may edit stands), the
    // engine run lands the first, and its protected
    // post-check refuses the second late.
    let mut v = view("Alpha\nTail");
    v.session.doc.core.creator = "Ada".into();
    v.session.doc.core.title = "Report".into();
    v.set_paragraph_selection_bytes(5, 5);
    assert_eq!(v.insert_field(FieldKind::Author).unwrap(), "AUTHOR");
    v.nav("caret.paraDown", false).unwrap();
    v.set_paragraph_selection_bytes(4, 4);
    assert_eq!(v.insert_field(FieldKind::Title).unwrap(), "TITLE");
    // The first paragraph, its AUTHOR field included,
    // stays editable for everyone; the TITLE field in
    // the second paragraph stands outside.
    v.session.sel = Selection {
        anchor: Pos::body(0, 0),
        focus: Pos::body(1, 0),
    };
    v.run("review.restrict", serde_json::json!({ "exception": "add" }))
        .unwrap();
    v.run("review.restrict", serde_json::json!({ "mode": "readOnly" }))
        .unwrap();
    v.nav("caret.docStart", false).unwrap();
    assert_eq!(v.go_to_field(true).unwrap().instr, "AUTHOR");
    assert_eq!(
        v.set_selected_fields_locked(true).unwrap(),
        1,
        "locking inside the editable region lands"
    );
    let selected = wordcraft_engine::cmd::fields::selected(&v.session);
    assert_eq!(selected[0].instr, "AUTHOR");
    assert!(selected[0].locked, "the inside field stands locked");
    assert_eq!(v.go_to_field(true).unwrap().instr, "TITLE");
    let err = v.set_selected_fields_locked(true).unwrap_err();
    assert!(
        err.contains("fields.lock") && err.contains("only the editable regions"),
        "locking outside refuses late: {err}"
    );
    let selected = wordcraft_engine::cmd::fields::selected(&v.session);
    assert_eq!(selected[0].instr, "TITLE");
    assert!(!selected[0].locked, "the outside field stays unlocked");
    assert_eq!(v.go_to_field(false).unwrap().instr, "AUTHOR");
    let selected = wordcraft_engine::cmd::fields::selected(&v.session);
    assert!(selected[0].locked, "the inside lock stands through it");
    let state = v.fields_state();
    assert_eq!((state.body_fields, state.body_locked), (2, 1));
}

#[test]
fn relocking_or_reunlocking_standing_state_edits_nothing() {
    // Batch 412 (Dot PR #430 P3): re-applying the
    // standing lock state routed through the
    // mutating engine command, which assigned the
    // same value and answered Ok — so the bridge
    // bumped the content revision and the
    // save/autosave edit counters for an act that
    // changed nothing. Both directions now return
    // the selected count without the run, and no
    // phantom undo step stands behind them; a
    // mixed selection still acts.
    let mut v = view("alpha beta");
    v.session.doc.core.creator = "Ada".into();
    v.nav("caret.docEnd", false).unwrap();
    assert_eq!(v.insert_field(FieldKind::Author).unwrap(), "AUTHOR");
    assert_eq!(v.insert_field(FieldKind::Page).unwrap(), "PAGE");
    v.nav("caret.docStart", false).unwrap();
    assert_eq!(v.go_to_field(true).unwrap().instr, "AUTHOR");
    let counters = |v: &DocumentView| {
        (
            v.content_revision(),
            v.paint_generation(),
            v.edits_since_save(),
            v.edits_since_autosave(),
            v.dirty(),
        )
    };

    // Unlocking the already-unlocked field: the
    // count stands, nothing else moves.
    let before = counters(&v);
    assert_eq!(v.set_selected_fields_locked(false).unwrap(), 1);
    assert_eq!(counters(&v), before, "re-unlock edits nothing");

    // Lock for real, then lock again: the second
    // press is the no-op, and one undo reaches
    // the real lock — no phantom step between.
    assert_eq!(v.set_selected_fields_locked(true).unwrap(), 1);
    assert_ne!(counters(&v), before, "the real lock edits");
    let before = counters(&v);
    assert_eq!(v.set_selected_fields_locked(true).unwrap(), 1);
    assert_eq!(counters(&v), before, "re-lock edits nothing");
    assert_eq!(v.fields_state().body_locked, 1);
    v.undo().unwrap();
    assert_eq!(
        v.fields_state().body_locked,
        0,
        "one undo undoes the real lock, not a phantom re-lock"
    );
    v.redo().unwrap();
    assert_eq!(v.fields_state().body_locked, 1);

    // The same in the other direction.
    v.nav("caret.docStart", false).unwrap();
    assert_eq!(v.go_to_field(true).unwrap().instr, "AUTHOR");
    assert_eq!(v.set_selected_fields_locked(false).unwrap(), 1);
    let before = counters(&v);
    assert_eq!(v.set_selected_fields_locked(false).unwrap(), 1);
    assert_eq!(counters(&v), before, "re-unlock edits nothing");
    v.undo().unwrap();
    assert_eq!(
        v.fields_state().body_locked,
        1,
        "one undo undoes the real unlock, not a phantom re-unlock"
    );

    // A mixed selection still acts: AUTHOR stands
    // locked, PAGE does not, and locking the pair
    // locks both; only then does re-locking the
    // pair become the no-op, count and all.
    v.select_all().unwrap();
    assert_eq!(v.fields_state().selected.len(), 2);
    let before = counters(&v);
    assert_eq!(v.set_selected_fields_locked(true).unwrap(), 2);
    assert_ne!(counters(&v), before, "the mixed lock edits");
    assert_eq!(v.fields_state().body_locked, 2);
    v.select_all().unwrap();
    let before = counters(&v);
    assert_eq!(v.set_selected_fields_locked(true).unwrap(), 2);
    assert_eq!(counters(&v), before, "re-locking the pair edits nothing");
    assert_eq!(v.set_selected_fields_locked(false).unwrap(), 2);
    assert_eq!(v.fields_state().body_locked, 0);
    v.select_all().unwrap();
    let before = counters(&v);
    assert_eq!(v.set_selected_fields_locked(false).unwrap(), 2);
    assert_eq!(counters(&v), before, "re-unlocking the pair edits nothing");
}
