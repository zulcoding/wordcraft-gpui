//! Batch 27 tests: table of authorities (engine
//! `references.markCitation` /
//! `references.tableOfAuthorities` /
//! `references.updateAuthorities`) through the bridge
//! API the shell uses. Marking, insert and update,
//! wrapped-range conversion, locked and unreachable
//! generated-list refusals, protected honesty, and
//! `.docx` round-trips included.

use super::*;
use wordcraft_engine::doc::props::CharProps;
use wordcraft_engine::doc::{Document, InlineObject, Path};

fn view(text: &str) -> DocumentView {
    let mut v = DocumentView::from_session(Session::new(Document::from_text(text)), "b27".into());
    v.nav("caret.docStart", false).unwrap();
    v
}

fn body_text(v: &DocumentView) -> String {
    v.session.doc.plain_text(StoryRef::Body)
}

fn field(instr: &str) -> InlineObject {
    InlineObject::Field {
        instr: instr.to_string(),
        result: String::new(),
        locked: false,
        dirty: false,
        code: false,
        form: String::new(),
    }
}

/// Append an inline object to body block `block`.
fn append_object(v: &mut DocumentView, block: usize, object: InlineObject) {
    let para = v
        .session
        .doc
        .para_mut(StoryRef::Body, &Path::top(block))
        .unwrap();
    let end = para.len();
    para.insert_object(end, object, &CharProps::default())
        .unwrap();
}

/// Lock or unlock every body field whose instruction
/// starts with `prefix`.
fn set_locked(v: &mut DocumentView, prefix: &str, locked: bool) {
    for path in v.session.doc.para_paths(StoryRef::Body) {
        if let Ok(para) = v.session.doc.para_mut(StoryRef::Body, &path) {
            for object in &mut para.objects {
                if let InlineObject::Field {
                    instr,
                    locked: field_locked,
                    ..
                } = object
                    && instr.trim_start().starts_with(prefix)
                {
                    *field_locked = locked;
                }
            }
        }
    }
}

#[test]
fn mark_insert_update_and_honesty() {
    // Mark two authorities, Smith twice: the selection
    // is kept, the mark count per entry is reported,
    // and the state lists distinct entries in
    // first-marked order.
    let mut v = view(
        "Smith v. Jones, 123 U.S. 456, held it.\n\
         Doe v. Roe, 78 F.3d 90, agreed.\n\
         Smith v. Jones again.",
    );
    v.set_paragraph_selection_bytes(0, "Smith v. Jones".len());
    assert_eq!(
        v.mark_authority_citation("Smith v. Jones, 123 U.S. 456")
            .unwrap(),
        1
    );
    assert_eq!(v.selected_text(), "Smith v. Jones", "selection kept");
    v.nav("caret.paraDown", false).unwrap();
    v.set_paragraph_selection_bytes(0, "Doe v. Roe".len());
    assert_eq!(
        v.mark_authority_citation("Doe v. Roe, 78 F.3d 90").unwrap(),
        1
    );
    v.nav("caret.paraDown", false).unwrap();
    v.set_paragraph_selection_bytes(0, "Smith v. Jones".len());
    assert_eq!(
        v.mark_authority_citation("Smith v. Jones, 123 U.S. 456")
            .unwrap(),
        2,
        "marking again grows the page list, not refused"
    );
    let state = v.authorities_state();
    assert_eq!(state.present, 0);
    assert_eq!(state.marked, 3);
    assert_eq!(
        state.entries,
        [
            ("Smith v. Jones, 123 U.S. 456".to_string(), 2),
            ("Doe v. Roe, 78 F.3d 90".to_string(), 1),
        ]
    );
    assert!(!state.unreachable && !state.locked);

    // Insert at the end with a selection standing: the
    // selection is never deleted, entries sort by
    // authority, and Smith's two marks on one page list
    // that page once.
    v.set_paragraph_selection_bytes(0, "Smith v. Jones".len());
    assert_eq!(v.insert_authorities().unwrap(), 0, "none stood before");
    let text = body_text(&v);
    assert!(
        text.contains("Table of Authorities")
            && text.contains("Doe v. Roe, 78 F.3d 90\t1")
            && text.contains("Smith v. Jones, 123 U.S. 456\t1")
            && text.contains(" again."),
        "entries with pages, selection kept: {text:?}"
    );
    assert_eq!(
        text.matches("Smith v. Jones, 123 U.S. 456\t").count(),
        1,
        "one entry line for two marks: {text:?}"
    );
    assert!(
        text.find("Doe v. Roe, 78 F.3d 90\t") < text.find("Smith v. Jones, 123 U.S. 456\t"),
        "sorted by authority: {text:?}"
    );
    assert_eq!(v.authorities_state().present, 1);

    // A citation marked after the table stands stale
    // until Update; one undo of the update restores
    // the stale entries, redo rebuilds them.
    v.nav("caret.docStart", false).unwrap();
    assert_eq!(v.mark_authority_citation("Adams v. Bell").unwrap(), 1);
    assert!(
        !body_text(&v).contains("Adams v. Bell\t"),
        "new mark not listed before update"
    );
    assert!(v.update_authorities().unwrap(), "table updated");
    assert!(
        body_text(&v).contains("Adams v. Bell\t1"),
        "update lists the new authority: {:?}",
        body_text(&v)
    );
    v.undo().unwrap();
    assert!(
        !body_text(&v).contains("Adams v. Bell\t"),
        "undo of the update restores the stale entries"
    );
    v.redo().unwrap();
    assert!(body_text(&v).contains("Adams v. Bell\t1"));

    // Inserting again adds another table and says how
    // many stood; it never replaces one.
    v.nav("caret.docEnd", false).unwrap();
    assert_eq!(v.insert_authorities().unwrap(), 1, "one already stood");
    assert_eq!(v.authorities_state().present, 2);

    // Refusals change nothing: entry text the engine
    // would silently rewrite, a caret in a header for
    // marking or inserting, and a protected document.
    let before = body_text(&v);
    let content = v.content_revision();
    for bad in ["", "   ", "Smith \"v.\" Jones", "Smith \\v. Jones"] {
        assert!(v.mark_authority_citation(bad).is_err(), "refused: {bad:?}");
    }
    assert!(
        v.mark_authority_citation(&"x".repeat(201)).is_err(),
        "over-long entry refused"
    );
    assert_eq!(v.content_revision(), content, "entry refusals bump nothing");
    v.edit_header_footer(HeaderFooterKind::Header).unwrap();
    assert!(
        v.mark_authority_citation("Smith v. Jones").is_err(),
        "header mark refused"
    );
    assert!(v.insert_authorities().is_err(), "header table refused");
    v.close_header_footer().unwrap();
    assert_eq!(body_text(&v), before, "refusals mutate nothing");

    // Update with no table is an exact no-op; a
    // protected document refuses mark, insert, and
    // update alike.
    let mut v = view("Smith v. Jones held it.");
    v.set_paragraph_selection_bytes(0, "Smith v. Jones".len());
    v.mark_authority_citation("Smith v. Jones").unwrap();
    let content = v.content_revision();
    assert!(!v.update_authorities().unwrap(), "no table to update");
    assert_eq!(v.content_revision(), content, "no-op bumps nothing");
    v.session.doc.settings.protection = Some("readOnly".into());
    let before = body_text(&v);
    assert!(
        v.mark_authority_citation("Doe v. Roe").is_err(),
        "protected mark refused"
    );
    assert!(v.insert_authorities().is_err(), "protected insert refused");
    assert_eq!(body_text(&v), before, "protected refusals mutate nothing");
    v.session.doc.settings.protection = None;
    v.nav("caret.docEnd", false).unwrap();
    v.insert_authorities().unwrap();
    v.session.doc.settings.protection = Some("readOnly".into());
    let before = body_text(&v);
    let content = v.content_revision();
    assert!(v.update_authorities().is_err(), "protected update refused");
    assert_eq!(body_text(&v), before, "protected update mutates nothing");
    assert_eq!(v.content_revision(), content);
    v.session.doc.settings.protection = None;

    // Marking in a table cell works and is collected;
    // inserting the table itself from a cell refuses.
    let mut v = view("Alpha\nBeta");
    v.nav("caret.paraDown", false).unwrap();
    v.insert_table(1, 1).unwrap();
    assert_eq!(v.mark_authority_citation("Cell v. Case").unwrap(), 1);
    assert!(v.insert_authorities().is_err(), "table-cell table refused");
    v.nav("caret.docEnd", false).unwrap();
    v.insert_authorities().unwrap();
    assert!(
        body_text(&v).contains("Cell v. Case\t1"),
        "cell mark collected: {:?}",
        body_text(&v)
    );

    // The table round-trips .docx: marks, entries, and
    // presence survive, and the reopened document
    // still updates.
    let dir = std::env::temp_dir().join(format!("wc-bridge-authorities-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("authorities.docx");
    v.save_to(&path).unwrap();
    let mut reopened = DocumentView::open_path(&path).unwrap();
    let state = reopened.authorities_state();
    assert_eq!(state.present, 1, "{state:?}");
    assert_eq!(state.entries, [("Cell v. Case".to_string(), 1)]);
    assert!(body_text(&reopened).contains("Cell v. Case\t1"));
    reopened.nav("caret.docStart", false).unwrap();
    reopened.mark_authority_citation("Alpha v. Beta").unwrap();
    assert!(reopened.update_authorities().unwrap());
    assert!(
        body_text(&reopened).contains("Alpha v. Beta\t1"),
        "reopened table updates: {:?}",
        body_text(&reopened)
    );
    std::fs::remove_dir_all(&dir).ok();
}

#[test]
fn blockers_wrapped_ranges_and_imported_marks() {
    // An imported table held as a range field converts
    // and rebuilds on update, keeping the text after
    // its field end.
    let mut v = view("Smith v. Jones held it.\nOld entry\t9 KeepAfter\nBeta");
    v.set_paragraph_selection_bytes(0, "Smith v. Jones".len());
    v.mark_authority_citation("Smith v. Jones").unwrap();
    {
        let para = v
            .session
            .doc
            .para_mut(StoryRef::Body, &Path::top(1))
            .unwrap();
        let end = para.len() - " KeepAfter".len();
        para.insert_object(end, InlineObject::FieldEnd, &CharProps::default())
            .unwrap();
        para.insert_object(
            0,
            InlineObject::FieldStart {
                instr: "TOA".to_string(),
                locked: false,
                dirty: false,
            },
            &CharProps::default(),
        )
        .unwrap();
    }
    assert_eq!(v.authorities_state().present, 1, "wrapped table present");
    assert!(v.update_authorities().unwrap(), "wrapped table updated");
    let text = body_text(&v);
    assert!(
        text.contains("Smith v. Jones\t1")
            && text.contains("KeepAfter")
            && !text.contains("Old entry"),
        "converted, rebuilt, suffix kept: {text:?}"
    );

    // A table in a table cell is unreachable: the
    // state never claims it present, insert/update
    // refuse and mutate nothing, and marking still
    // works.
    let mut v = view("Smith v. Jones held it.\nBeta");
    v.nav("caret.paraDown", false).unwrap();
    v.insert_table(1, 1).unwrap();
    {
        let path = v.session.sel.focus.path.clone();
        let para = v.session.doc.para_mut(StoryRef::Body, &path).unwrap();
        para.insert_object(0, field("TOA"), &CharProps::default())
            .unwrap();
    }
    v.nav("caret.docStart", false).unwrap();
    let state = v.authorities_state();
    assert_eq!(state.present, 0, "{state:?}");
    assert!(state.unreachable, "{state:?}");
    let before = body_text(&v);
    let content = v.content_revision();
    for result in [
        v.update_authorities().map(|_| ()),
        v.insert_authorities().map(|_| ()),
    ] {
        let err = result.unwrap_err();
        assert!(err.contains("can't be updated"), "refusal says why: {err}");
    }
    assert_eq!(body_text(&v), before, "blocker refusals mutate nothing");
    assert_eq!(
        v.content_revision(),
        content,
        "blocker refusals bump nothing"
    );
    v.set_paragraph_selection_bytes(0, "Smith v. Jones".len());
    assert_eq!(
        v.mark_authority_citation("Smith v. Jones").unwrap(),
        1,
        "marking is not a rebuild and still works"
    );

    // A locked main-text table refuses the rebuild
    // that would rewrite its result; marking still
    // works, and unlocking restores update.
    let mut v = view("Smith v. Jones held it.");
    v.set_paragraph_selection_bytes(0, "Smith v. Jones".len());
    v.mark_authority_citation("Smith v. Jones").unwrap();
    v.nav("caret.docEnd", false).unwrap();
    v.insert_authorities().unwrap();
    set_locked(&mut v, "TOA", true);
    assert!(v.authorities_state().locked);
    let before = body_text(&v);
    let content = v.content_revision();
    let err = v.update_authorities().unwrap_err();
    assert!(err.contains("locked"), "refusal says why: {err}");
    assert!(v.insert_authorities().is_err());
    assert_eq!(body_text(&v), before, "locked refusals mutate nothing");
    assert_eq!(v.content_revision(), content);
    v.nav("caret.docStart", false).unwrap();
    assert_eq!(
        v.mark_authority_citation("Doe v. Roe").unwrap(),
        1,
        "marking beside a locked table still works"
    );
    set_locked(&mut v, "TOA", false);
    assert!(v.update_authorities().unwrap(), "unlocked table updates");
    assert!(body_text(&v).contains("Doe v. Roe\t1"));

    // Marking or inserting inside the table's own
    // entries refuses: the next rebuild deletes the
    // old entries, new field included.
    let mut v = view("Smith v. Jones held it.\nDoe v. Roe agreed.");
    v.set_paragraph_selection_bytes(0, "Smith v. Jones".len());
    v.mark_authority_citation("Smith v. Jones").unwrap();
    v.nav("caret.docStart", false).unwrap();
    v.insert_authorities().unwrap();
    v.nav("caret.docStart", false).unwrap();
    v.nav("caret.paraDown", false).unwrap();
    v.set_paragraph_selection_bytes(0, 3);
    let before = body_text(&v);
    let content = v.content_revision();
    assert!(
        v.mark_authority_citation("Inside v. Entries").is_err(),
        "mark inside entries refused"
    );
    assert!(
        v.insert_authorities().is_err(),
        "insert inside entries refused"
    );
    assert_eq!(
        body_text(&v),
        before,
        "inside-entries refusals mutate nothing"
    );
    assert_eq!(v.content_revision(), content);

    // Imported marks as Word writes them: a category
    // switch does not group, a short form does not
    // rename, and a mark with no quoted entry counts
    // as the empty entry the rebuild lists — the
    // state mirrors the rebuild instead of hiding any
    // of them.
    let mut v = view("Alpha\nBeta\nGamma");
    append_object(
        &mut v,
        0,
        field("TA \\c 1 \\l \"Smith v. Jones\" \\s \"Smith\""),
    );
    append_object(&mut v, 1, field("TA \\c 2 \\l \"Smith v. Jones\""));
    append_object(&mut v, 2, field("TA"));
    let state = v.authorities_state();
    assert_eq!(state.marked, 3, "{state:?}");
    assert_eq!(
        state.entries,
        [("Smith v. Jones".to_string(), 2), (String::new(), 1)],
        "category ignored, empty entry counted: {state:?}"
    );
    v.nav("caret.docEnd", false).unwrap();
    v.insert_authorities().unwrap();
    let text = body_text(&v);
    assert_eq!(
        text.matches("Smith v. Jones\t").count(),
        1,
        "one entry across categories: {text:?}"
    );
}
