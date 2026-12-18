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
fn refused_authorities_keep_autocap_pronoun_continuation() {
    // Batch 72 (the batch-68 class, the
    // authorities acts batch 71 named): the
    // AutoCorrect continuation behind an
    // auto-capitalised `I ` — Backspace restores
    // the lowercase `i` the user typed — is
    // engine-private state no snapshot covers.
    // Running a protected citation mark, table
    // insert, or table update into the guard and
    // rolling back cleared it (the insert and
    // update also checkpointed and probed the
    // selection first), so a refusal that
    // changed nothing ate the reversal and the
    // Backspace after it left `I` standing. The
    // guard's refusal is now asked for at the
    // selection each act would run from before
    // anything commits: no command runs, no
    // checkpoint or probe stands, no snapshot
    // restores, and the reversal survives all
    // three.
    let mut v = view("Tail");
    v.nav("caret.docEnd", false).unwrap();
    assert_eq!(v.insert_authorities().unwrap(), 0, "new table inserted");
    assert_eq!(v.authorities_state().present, 1, "table stands");
    v.nav("caret.docStart", false).unwrap();
    // Typed as the keyboard types it, letter
    // then space: the space is the trigger
    // AutoCorrect answers.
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
    let err = v.mark_authority_citation("Doe v. Roe").unwrap_err();
    assert!(
        err.contains("references.markCitation") && err.contains("protected"),
        "{err}"
    );
    let err = v.insert_authorities().unwrap_err();
    assert!(
        err.contains("references.tableOfAuthorities") && err.contains("protected"),
        "{err}"
    );
    let err = v.update_authorities().unwrap_err();
    assert!(
        err.contains("references.updateAuthorities") && err.contains("protected"),
        "{err}"
    );
    assert_eq!(v.authorities_state().present, 1, "the table still stands");
    assert_eq!(v.authorities_state().marked, 0, "no citation was marked");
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
    // The consumer: Backspace over the space
    // after `I` restores the typed lowercase.
    v.backspace().unwrap();
    assert_eq!(
        v.paragraph_text(),
        "iTail",
        "the lowercase-i reversal survives the refused authorities acts"
    );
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

fn block_of(v: &DocumentView, prefix: &str) -> usize {
    v.session
        .doc
        .body
        .iter()
        .position(|block| {
            block
                .as_para()
                .is_some_and(|para| para.plain_text().starts_with(prefix))
        })
        .unwrap_or_else(|| panic!("no block starting {prefix:?}: {:?}", body_text(v)))
}

fn para_text(v: &DocumentView, block: usize) -> String {
    v.session.doc.body[block]
        .as_para()
        .map(|para| para.plain_text())
        .unwrap_or_default()
}

/// The 1-based page the block starting `prefix`
/// actually stands on, from the layout.
fn actual_page(v: &mut DocumentView, prefix: &str) -> usize {
    let block = block_of(v, prefix);
    v.session.sel = Selection::caret(Pos {
        story: StoryRef::Body,
        path: Path::top(block),
        off: 0,
    });
    v.caret_rect().expect("caret rect").0 + 1
}

fn assert_no_probes(v: &DocumentView) {
    assert!(
        v.session
            .doc
            .bookmarks()
            .iter()
            .all(|(name, _)| !name.starts_with("_Bridge")),
        "no probe bookmark left: {:?}",
        v.session.doc.bookmarks()
    );
    assert!(
        v.session.doc.styles.get("_BridgeListPlaceholder").is_none()
            && v.session.doc.styles.get("_BridgeFrozenCarrier").is_none(),
        "no placeholder or frozen-carrier style left"
    );
    assert!(
        v.session.doc.body.iter().all(|block| {
            block.as_para().is_none_or(|para| {
                para.props.style.as_deref() != Some("_BridgeListPlaceholder")
                    && para.props.style.as_deref() != Some("_BridgeFrozenCarrier")
                    && para.objects.iter().all(|object| {
                        !matches!(object, InlineObject::Field { instr, .. }
                            if instr.contains("_BridgeFrozen"))
                    })
            })
        }),
        "no placeholder or frozen table left"
    );
}

#[test]
fn page_numbers_follow_repagnation_on_insert_and_update() {
    // Filler calibrated so the marked paragraph sits
    // low on page 1: a table inserted above it, and
    // entries added by a later update, each push it
    // across a page boundary. The engine alone lists
    // the page from a layout without the entries, so
    // both assertions fail without the fixpoint.
    let mut filler = 10;
    loop {
        let text = (0..filler)
            .map(|i| format!("Filler {i:02}"))
            .chain(["Smith v. Jones held it.".to_string(), "Tail".to_string()])
            .collect::<Vec<_>>()
            .join("\n");
        let mut probe = view(&text);
        let smith = block_of(&probe, "Smith v. Jones held");
        probe.session.sel = Selection::caret(Pos {
            story: StoryRef::Body,
            path: Path::top(smith),
            off: 0,
        });
        let (page, rect) = probe.caret_rect().expect("caret rect");
        let (_, page_height) = probe.page_size(page);
        if page == 0 && rect.y > page_height * 0.86 {
            break;
        }
        filler += 1;
        assert!(filler < 80, "fixture never nears the page foot");
    }
    let text = (0..filler)
        .map(|i| format!("Filler {i:02}"))
        .chain(["Smith v. Jones held it.".to_string(), "Tail".to_string()])
        .collect::<Vec<_>>()
        .join("\n");
    let mut v = view(&text);
    let smith = block_of(&v, "Smith v. Jones held");
    append_object(&mut v, smith, field("TA \\l \"Smith v. Jones\""));
    assert_eq!(actual_page(&mut v, "Smith v. Jones held"), 1);

    // Insert above the mark: heading and entry push
    // it on, and the entry lists the page it lands
    // on, not the page it stood on.
    v.nav("caret.docStart", false).unwrap();
    assert_eq!(v.insert_authorities().unwrap(), 0);
    let page = actual_page(&mut v, "Smith v. Jones held");
    assert!(page > 1, "insert repaginated the mark to page {page}");
    assert!(
        body_text(&v).contains(&format!("Smith v. Jones\t{page}")),
        "entry lists actual page {page}: {:?}",
        body_text(&v)
    );
    assert_no_probes(&v);

    // One undo takes the whole insert back, probes
    // and placeholders in neither direction; redo
    // restores the corrected page number.
    v.undo().unwrap();
    assert_eq!(v.authorities_state().present, 0);
    assert_no_probes(&v);
    v.redo().unwrap();
    assert_eq!(v.authorities_state().present, 1);
    assert!(
        body_text(&v).contains(&format!("Smith v. Jones\t{page}")),
        "redo restores corrected entry: {:?}",
        body_text(&v)
    );
    assert_no_probes(&v);

    // Mark thirty more authorities above the mark
    // and update: the grown table repaginates it
    // again, and the entry follows. A second table
    // inserted above the mark is corrected too —
    // neither table's pass may undo the other's.
    for i in 0..filler {
        let block = block_of(&v, &format!("Filler {i:02}"));
        append_object(
            &mut v,
            block,
            field(&format!("TA \\l \"Authority {i:02} v. Case\"")),
        );
    }
    let smith = block_of(&v, "Smith v. Jones held");
    v.session.sel = Selection::caret(Pos {
        story: StoryRef::Body,
        path: Path::top(smith),
        off: 0,
    });
    assert_eq!(v.insert_authorities().unwrap(), 1, "second table added");
    assert!(v.update_authorities().unwrap());
    let page = actual_page(&mut v, "Smith v. Jones held");
    assert!(page > 2, "grown tables repaginated the mark to page {page}");
    assert_eq!(
        body_text(&v)
            .matches(&format!("Smith v. Jones\t{page}"))
            .count(),
        2,
        "both tables list actual page {page}: {:?}",
        body_text(&v)
    );
    assert_eq!(
        body_text(&v).matches("Authority 00 v. Case\t").count(),
        2,
        "one entry per table, no placeholders left: {:?}",
        body_text(&v)
    );
    assert_no_probes(&v);
}

#[test]
fn selection_survives_grow_shrink_and_insert_rebuilds() {
    // Grow: a backward selection below the table
    // stays on its text, backward, when an update
    // adds entries above it; typing replaces exactly
    // the selected words.
    let mut v = view("Smith v. Jones held it.\nDoe v. Roe agreed.\nTail target words here");
    v.set_paragraph_selection_bytes(0, "Smith v. Jones".len());
    v.mark_authority_citation("Smith v. Jones").unwrap();
    v.nav("caret.docStart", false).unwrap();
    v.insert_authorities().unwrap();
    // Caret after the inserted table, at the text it
    // split from; typing there lands in that text.
    assert_eq!(
        v.session.sel.focus.path,
        Path::top(block_of(&v, "Smith v. Jones held")),
        "caret after table at split text: {:?}",
        body_text(&v)
    );
    v.nav("caret.paraDown", false).unwrap();
    v.set_paragraph_selection_bytes(0, "Doe v. Roe".len());
    v.mark_authority_citation("Doe v. Roe").unwrap();
    v.nav("caret.paraDown", false).unwrap();
    v.mark_authority_citation("Adams v. Bell").unwrap();
    let tail = block_of(&v, "Tail target");
    let target = v.session.doc.body[tail]
        .as_para()
        .unwrap()
        .text
        .find("target")
        .unwrap();
    v.session.sel = Selection {
        anchor: Pos {
            story: StoryRef::Body,
            path: Path::top(tail),
            off: target + "target".len(),
        },
        focus: Pos {
            story: StoryRef::Body,
            path: Path::top(tail),
            off: target,
        },
    };
    assert!(
        v.update_authorities().unwrap(),
        "table grows by two entries"
    );
    assert_eq!(v.selected_text(), "target", "selection kept its text");
    assert!(
        v.session.sel.anchor.off > v.session.sel.focus.off
            && v.session.sel.anchor.path == v.session.sel.focus.path,
        "backward selection stays backward: {:?}",
        v.session.sel
    );
    assert_no_probes(&v);
    v.insert_text("REPLACED").unwrap();
    assert_eq!(
        para_text(&v, block_of(&v, "Tail")),
        "Tail REPLACED words here",
        "typing replaced exactly the selection"
    );
    assert!(
        !body_text(&v).contains("REPLACED\t"),
        "typed text did not land in an entry: {:?}",
        body_text(&v)
    );

    // Shrink: removing two marks and updating pulls
    // the tail up; the backward selection follows.
    for prefix in ["Doe v. Roe agreed", "Smith v. Jones held"] {
        let block = block_of(&v, prefix);
        let para = v
            .session
            .doc
            .para_mut(StoryRef::Body, &Path::top(block))
            .unwrap();
        let offsets: Vec<usize> = para
            .objects_with_offsets()
            .filter(|(_, object)| {
                matches!(object, InlineObject::Field { instr, .. }
                    if instr.trim_start().starts_with("TA"))
            })
            .map(|(off, _)| off)
            .collect();
        for off in offsets.into_iter().rev() {
            para.delete(off, off + wordcraft_engine::doc::para::OBJ.len_utf8())
                .unwrap();
        }
    }
    let tail = block_of(&v, "Tail REPLACED");
    let words = v.session.doc.body[tail]
        .as_para()
        .unwrap()
        .text
        .find("words")
        .unwrap();
    v.session.sel = Selection {
        anchor: Pos {
            story: StoryRef::Body,
            path: Path::top(tail),
            off: words + "words".len(),
        },
        focus: Pos {
            story: StoryRef::Body,
            path: Path::top(tail),
            off: words,
        },
    };
    assert!(
        v.update_authorities().unwrap(),
        "table shrinks by two entries"
    );
    assert_eq!(v.selected_text(), "words", "selection kept its text");
    assert!(
        v.session.sel.anchor.off > v.session.sel.focus.off,
        "backward selection stays backward after shrink"
    );
    assert_no_probes(&v);
    v.insert_text("terms").unwrap();
    assert_eq!(
        para_text(&v, block_of(&v, "Tail")),
        "Tail REPLACED terms here"
    );

    // Insert rebuild: a second table inserted at a
    // backward selection's end, while the first
    // table above grows in the same rebuild, leaves
    // the caret at the split text after the new
    // table; typing lands there, not in an entry.
    let tail = block_of(&v, "Tail REPLACED");
    v.session.sel = Selection::caret(Pos {
        story: StoryRef::Body,
        path: Path::top(tail),
        off: v.session.doc.body[tail].as_para().unwrap().text.len(),
    });
    v.mark_authority_citation("Zebra v. Yak").unwrap();
    let tail_text = v.session.doc.body[tail].as_para().unwrap().text.clone();
    v.session.sel = Selection {
        anchor: Pos {
            story: StoryRef::Body,
            path: Path::top(tail),
            off: tail_text.find(" REPLACED").unwrap(),
        },
        focus: Pos {
            story: StoryRef::Body,
            path: Path::top(tail),
            off: tail_text.find("Tail").unwrap(),
        },
    };
    assert_eq!(v.insert_authorities().unwrap(), 1);
    assert_eq!(
        v.session.sel.anchor, v.session.sel.focus,
        "insert collapses to a caret"
    );
    assert_no_probes(&v);
    v.insert_text("MARKER ").unwrap();
    assert!(
        body_text(&v).contains("MARKER  REPLACED terms here"),
        "typing lands at the split text after the new table: {:?}",
        body_text(&v)
    );
    assert!(
        !body_text(&v).contains("MARKER\t"),
        "typed text did not land in an entry: {:?}",
        body_text(&v)
    );

    // A caret inside the entries moves to the text
    // after the table on update, so typing cannot
    // land in an entry the next update deletes.
    let mut v = view("Smith v. Jones held it.\nTail");
    v.set_paragraph_selection_bytes(0, "Smith v. Jones".len());
    v.mark_authority_citation("Smith v. Jones").unwrap();
    v.nav("caret.docStart", false).unwrap();
    v.insert_authorities().unwrap();
    let entry = block_of(&v, "Smith v. Jones\t");
    v.session.sel = Selection::caret(Pos {
        story: StoryRef::Body,
        path: Path::top(entry),
        off: 3,
    });
    assert!(v.update_authorities().unwrap());
    v.insert_text("MARKER ").unwrap();
    assert!(
        para_text(&v, block_of(&v, "MARKER Smith")).starts_with("MARKER Smith"),
        "typing after entry-caret update lands after the table: {:?}",
        body_text(&v)
    );
    assert_no_probes(&v);

    // Inserting into an empty paragraph leaves no
    // extra empty paragraph above the heading, and
    // the caret stands in the paragraph after the
    // entries.
    let mut v = view("Smith v. Jones held it.\n\nTail");
    v.set_paragraph_selection_bytes(0, "Smith v. Jones".len());
    v.mark_authority_citation("Smith v. Jones").unwrap();
    let empty = block_of(&v, "Tail") - 1;
    v.session.sel = Selection::caret(Pos {
        story: StoryRef::Body,
        path: Path::top(empty),
        off: 0,
    });
    let empties_before = v
        .session
        .doc
        .body
        .iter()
        .filter(|block| block.as_para().is_some_and(|para| para.is_empty()))
        .count();
    v.insert_authorities().unwrap();
    let empties_after = v
        .session
        .doc
        .body
        .iter()
        .filter(|block| block.as_para().is_some_and(|para| para.is_empty()))
        .count();
    assert_eq!(
        empties_after,
        empties_before,
        "no extra empty paragraph: {:?}",
        body_text(&v)
    );
    v.insert_text("MARKER").unwrap();
    assert!(
        body_text(&v).contains("MARKER"),
        "typing lands after the table: {:?}",
        body_text(&v)
    );
    assert!(
        !para_text(&v, block_of(&v, "Table of Authorities")).contains("MARKER"),
        "typing did not land in the heading: {:?}",
        body_text(&v)
    );
    assert_no_probes(&v);
}

#[test]
fn empty_paragraph_insert_lists_page_without_the_probe_head() {
    // The probe split off an empty head above the
    // heading; removing it after the page numbers
    // settled listed the page the mark stood on with
    // the head still standing (Dot PR #44, second P2
    // round). Calibrate filler so the mark stands on
    // the last line of page 1 in the finished
    // document, where one extra empty paragraph above
    // the heading would push it to page 2: the entry
    // must list page 1, the page the mark is on.
    use wordcraft_engine::doc::{Block, Paragraph};
    let build = |filler: usize| -> (DocumentView, Pos) {
        let text = (0..filler)
            .map(|i| format!("Filler {i:02}"))
            .chain([
                String::new(),
                "Smith v. Jones held it.".to_string(),
                "Tail".to_string(),
            ])
            .collect::<Vec<_>>()
            .join("\n");
        let mut v = view(&text);
        let smith = block_of(&v, "Smith v. Jones held");
        append_object(&mut v, smith, field("TA \\l \"Smith v. Jones\""));
        v.session.sel = Selection::caret(Pos {
            story: StoryRef::Body,
            path: Path::top(smith - 1),
            off: 0,
        });
        assert_eq!(v.insert_authorities().unwrap(), 0);
        let caret = v.session.sel.focus.clone();
        (v, caret)
    };
    let mut chosen = None;
    for filler in 0..80 {
        let (mut v, caret) = build(filler);
        if actual_page(&mut v, "Smith v. Jones held") != 1 {
            continue;
        }
        // Sensitivity: the same document with the
        // empty head put back above the heading
        // repaginates the mark to page 2, so a label
        // settled before the head came out would say 2.
        let (mut probe, _) = build(filler);
        let heading = block_of(&probe, "Table of Authorities");
        probe
            .session
            .doc
            .insert_block(
                StoryRef::Body,
                &Path::top(heading),
                Block::Para(Paragraph::new()),
            )
            .unwrap();
        probe.session.touch();
        if actual_page(&mut probe, "Smith v. Jones held") == 2 {
            chosen = Some((v, caret));
            break;
        }
    }
    let (mut v, caret) = chosen.expect("fixture never puts the mark on page 1's last line");
    assert_eq!(actual_page(&mut v, "Smith v. Jones held"), 1);
    assert!(
        body_text(&v).contains("Smith v. Jones\t1") && !body_text(&v).contains("Smith v. Jones\t2"),
        "entry lists the page without the probe head: {:?}",
        body_text(&v)
    );
    assert_no_probes(&v);

    // One undo takes the whole insert back, the extra
    // rebuild after the head removal included; redo
    // restores the corrected label.
    v.undo().unwrap();
    assert_eq!(v.authorities_state().present, 0);
    assert_no_probes(&v);
    v.redo().unwrap();
    assert_eq!(v.authorities_state().present, 1);
    assert!(
        body_text(&v).contains("Smith v. Jones\t1"),
        "redo restores corrected entry: {:?}",
        body_text(&v)
    );
    assert_no_probes(&v);

    // Typing at the caret the insert left lands after
    // the table, not in the heading or an entry.
    v.session.sel = Selection::caret(caret);
    v.insert_text("MARKER").unwrap();
    assert!(
        body_text(&v).contains("MARKER"),
        "typing lands after the table: {:?}",
        body_text(&v)
    );
    assert!(
        !body_text(&v).contains("MARKER\t")
            && !para_text(&v, block_of(&v, "Table of Authorities")).contains("MARKER"),
        "typing did not land in the heading or an entry: {:?}",
        body_text(&v)
    );
}

#[test]
fn entry_caret_before_a_table_lands_in_its_first_cell_and_at_doc_end_refuses() {
    // A table follows the entries: there is no
    // paragraph after the list at the top level, and
    // the old fallback kept the engine's pre-rebuild
    // selection path, which the grown entries had
    // shifted (Dot PR #44, second P2 round). The
    // caret moves to the following table's first
    // cell, and typing lands there.
    let mut v = view("Smith v. Jones held it.\nDoe v. Roe agreed.\n\nCellHost");
    v.set_paragraph_selection_bytes(0, "Smith v. Jones".len());
    v.mark_authority_citation("Smith v. Jones").unwrap();
    let empty = block_of(&v, "CellHost") - 1;
    v.session.sel = Selection::caret(Pos {
        story: StoryRef::Body,
        path: Path::top(empty),
        off: 0,
    });
    v.insert_authorities().unwrap();
    // A second mark, so the update grows the entries
    // and shifts every path below them.
    let doe = block_of(&v, "Doe v. Roe agreed");
    v.session.sel = Selection::caret(Pos {
        story: StoryRef::Body,
        path: Path::top(doe),
        off: 0,
    });
    v.set_paragraph_selection_bytes(0, "Doe v. Roe".len());
    v.mark_authority_citation("Doe v. Roe").unwrap();
    let host = block_of(&v, "CellHost");
    v.session.sel = Selection::caret(Pos {
        story: StoryRef::Body,
        path: Path::top(host),
        off: 0,
    });
    v.insert_table(1, 1).unwrap();
    v.insert_text("Cell").unwrap();
    // Take out the empty paragraph between the
    // entries and the table, so the table follows
    // the entries directly.
    let entry = block_of(&v, "Smith v. Jones\t");
    assert!(
        v.session.doc.body[entry + 1]
            .as_para()
            .is_some_and(|para| para.is_empty()),
        "empty paragraph stands between entries and table: {:?}",
        body_text(&v)
    );
    v.session
        .doc
        .remove_block(StoryRef::Body, &Path::top(entry + 1))
        .unwrap();
    v.session.touch();
    v.session.sel = Selection::caret(Pos {
        story: StoryRef::Body,
        path: Path::top(entry),
        off: 3,
    });
    assert!(v.update_authorities().unwrap(), "entries grow to two");
    assert!(
        body_text(&v).contains("Doe v. Roe\t1"),
        "grown entry listed: {:?}",
        body_text(&v)
    );
    assert_eq!(
        v.session.sel.focus.path.depth(),
        1,
        "caret moved into the following table: {:?}",
        v.session.sel
    );
    assert_no_probes(&v);
    v.insert_text("MARKER ").unwrap();
    assert!(
        body_text(&v).contains("MARKER Cell"),
        "typing lands in the first cell after the entries: {:?}",
        body_text(&v)
    );
    assert!(
        !body_text(&v).contains("MARKER\t"),
        "typed text did not land in an entry: {:?}",
        body_text(&v)
    );

    // The entries end the document: no paragraph
    // after them stands for the caret to move to, so
    // the update refuses and changes nothing instead
    // of restoring a stale path into the grown
    // entries. Moving the caret into the main text
    // makes the same update work.
    let mut v = view("Smith v. Jones held it.\nDoe v. Roe agreed.\n");
    v.set_paragraph_selection_bytes(0, "Smith v. Jones".len());
    v.mark_authority_citation("Smith v. Jones").unwrap();
    v.nav("caret.docEnd", false).unwrap();
    v.insert_authorities().unwrap();
    let doe = block_of(&v, "Doe v. Roe agreed");
    v.session.sel = Selection::caret(Pos {
        story: StoryRef::Body,
        path: Path::top(doe),
        off: 0,
    });
    v.set_paragraph_selection_bytes(0, "Doe v. Roe".len());
    v.mark_authority_citation("Doe v. Roe").unwrap();
    // Take out the paragraph after the entries, so
    // the entries end the document.
    let last = v.session.doc.body.len() - 1;
    assert!(
        v.session.doc.body[last]
            .as_para()
            .is_some_and(|para| para.is_empty()),
        "empty paragraph after the entries: {:?}",
        body_text(&v)
    );
    v.session
        .doc
        .remove_block(StoryRef::Body, &Path::top(last))
        .unwrap();
    v.session.touch();
    let entry = block_of(&v, "Smith v. Jones\t");
    assert_eq!(
        entry,
        v.session.doc.body.len() - 1,
        "entries end the document"
    );
    v.session.sel = Selection::caret(Pos {
        story: StoryRef::Body,
        path: Path::top(entry),
        off: 3,
    });
    let before = body_text(&v);
    let content = v.content_revision();
    let selection = v.session.sel.clone();
    let err = v.update_authorities().unwrap_err();
    assert!(err.contains("end the document"), "refusal says why: {err}");
    assert_eq!(body_text(&v), before, "doc-end refusal mutates nothing");
    assert_eq!(v.content_revision(), content);
    assert_eq!(v.session.sel, selection, "selection stands exactly");
    assert_no_probes(&v);
    let smith = block_of(&v, "Smith v. Jones held");
    v.session.sel = Selection::caret(Pos {
        story: StoryRef::Body,
        path: Path::top(smith),
        off: 0,
    });
    assert!(
        v.update_authorities().unwrap(),
        "update works from main text"
    );
    assert!(
        body_text(&v).contains("Doe v. Roe\t1"),
        "grown entry listed: {:?}",
        body_text(&v)
    );
    v.insert_text("MARKER ").unwrap();
    assert!(
        para_text(&v, block_of(&v, "MARKER Smith")).starts_with("MARKER Smith"),
        "typing lands in the main text: {:?}",
        body_text(&v)
    );
    assert_no_probes(&v);
}

#[test]
fn mixed_lists_recompute_when_a_corrected_entry_wraps() {
    // Dot PR #44 P2, third round: correcting only the
    // table of authorities left the other generated
    // lists frozen at labels computed before the
    // correction. Here every list stands at the top:
    // the authority and the index entry each gain a
    // second page on correction, the index entry's
    // comma page list wraps it to another line, and
    // that extra line pushes the figure caption
    // across the page boundary — after the table of
    // figures has already had its pass in the
    // sequence. The figure entry must therefore be
    // recomputed in a later sequence, on the final
    // layout, and the bibliography must stand rebuilt
    // beside them. Every label below is literal —
    // page 2, not whatever page the layout happens to
    // report back. (A table-of-authorities entry
    // itself does not wrap this way in the engine's
    // layout: its right-tab page list stays on the
    // entry's line past the stop. The index's comma
    // list is the entry that wraps, and the fixpoint
    // must carry the repagination to every list
    // whichever list's height changes.)
    use wordcraft_engine::doc::props::{ParaProps, TabAlign, TabLeader, TabStop};
    use wordcraft_engine::doc::{Source, Style, StyleKind};

    // A standing document with all four generated
    // lists at the top, filler, then the caption and
    // the late marked paragraph. `toa_entry` and
    // `index_entry` are the standing entries, or
    // `None` for the entry-less layout the engine
    // first computes that list from.
    let build = |index_name: &str,
                 filler: usize,
                 spacer: f32,
                 toa_entry: Option<String>,
                 index_entry: Option<String>| {
        let mut lines = vec!["Table of Authorities".to_string()];
        if let Some(entry) = toa_entry {
            lines.push(entry);
        }
        lines.extend([
            String::new(),
            "Figure 1: The bridge\t1".to_string(),
            "Index".to_string(),
        ]);
        if let Some(entry) = index_entry {
            lines.push(entry);
        }
        lines.extend([
            "References".to_string(),
            "Rivera, Alex (2021). Shared Spaces.".to_string(),
        ]);
        lines.extend((0..filler).map(|i| format!("Filler {i:02}")));
        lines.extend([
            "Figure 1: The bridge".to_string(),
            "Late holding paragraph.".to_string(),
            "Tail".to_string(),
        ]);
        let mut v = view(&lines.join("\n"));
        if v.session.doc.styles.get("ListEntry").is_none() {
            std::sync::Arc::make_mut(&mut v.session.doc.styles).upsert(Style {
                id: "ListEntry".into(),
                name: "List Entry".into(),
                kind: StyleKind::Paragraph,
                based_on: Some("Normal".into()),
                para: ParaProps {
                    space_after: Some(4.0),
                    ..Default::default()
                },
                hidden: true,
                ..Default::default()
            });
        }
        let entry_tabs = vec![TabStop {
            pos: 467.5,
            align: TabAlign::Right,
            leader: TabLeader::Hyphen,
        }];
        for index in 0..v.session.doc.body.len() {
            let Some(text) = v
                .session
                .doc
                .para(StoryRef::Body, &Path::top(index))
                .map(|para| para.plain_text())
            else {
                continue;
            };
            let Ok(para) = v.session.doc.para_mut(StoryRef::Body, &Path::top(index)) else {
                continue;
            };
            if matches!(
                text.as_str(),
                "Table of Authorities" | "Index" | "References"
            ) {
                para.props.style = Some("Heading1".into());
            } else if text.starts_with("Smith v. Jones\t")
                || text == "Figure 1: The bridge\t1"
                || text.starts_with(index_name)
                || text.starts_with("Rivera, Alex")
            {
                para.props.style = Some("ListEntry".into());
                if text.contains('\t') {
                    para.props.tabs = Some(entry_tabs.clone());
                }
                if text.starts_with(index_name) {
                    para.props.indent_left = Some(18.0);
                    para.props.indent_first = Some(-18.0);
                }
            } else if text == "Figure 1: The bridge" {
                para.props.style = Some("Caption".into());
            } else if text == format!("Filler {:02}", filler - 1) {
                // A few points of extra space after the
                // last filler line, so calibration can
                // step the caption toward the page foot
                // more finely than a whole filler line.
                para.props.space_after = Some(spacer);
            }
            para.touch();
        }
        append_object(&mut v, 0, field("TOA"));
        let figures = block_of(&v, "Figure 1: The bridge\t1") - 1;
        append_object(&mut v, figures, field("TOC \\c \"Figure\""));
        let index = block_of(&v, "Index");
        append_object(&mut v, index, field("INDEX"));
        let references = block_of(&v, "References");
        append_object(&mut v, references, field("BIBLIOGRAPHY"));
        let early = block_of(&v, "Filler 00");
        append_object(&mut v, early, field("TA \\l \"Smith v. Jones\""));
        append_object(&mut v, early, field(&format!("XE \"{index_name}\"")));
        let late = block_of(&v, "Late holding paragraph.");
        append_object(&mut v, late, field("TA \\l \"Smith v. Jones\""));
        append_object(&mut v, late, field(&format!("XE \"{index_name}\"")));
        v.session.doc.sources.push(Source {
            tag: "Riv21".into(),
            kind: "book".into(),
            author: "Rivera, Alex".into(),
            title: "Shared Spaces".into(),
            year: "2021".into(),
            ..Default::default()
        });
        v.session.touch();
        v.nav("caret.docStart", false).unwrap();
        v
    };
    let block_y = |v: &mut DocumentView, block: usize| {
        v.session.sel = Selection::caret(Pos {
            story: StoryRef::Body,
            path: Path::top(block),
            off: 0,
        });
        v.caret_rect().expect("caret rect").1.y
    };

    // Calibrate the index entry's length: listing
    // page 1 alone fits one line, listing pages 1 and
    // 2 wraps to a second. The figure entry above it
    // is one line; its height is the single-line
    // baseline for this layout.
    let mut index_name = String::new();
    for pad in 0..120 {
        let candidate = format!("Bridge case{}", "x".repeat(pad));
        let mut standing = build(
            &candidate,
            1,
            0.0,
            Some("Smith v. Jones\t1".into()),
            Some(format!("{candidate}, 1")),
        );
        let one_line = block_y(&mut standing, 6) - block_y(&mut standing, 5);
        let baseline = block_y(&mut standing, 4) - block_y(&mut standing, 3);
        let mut wrapped = build(
            &candidate,
            1,
            0.0,
            Some("Smith v. Jones\t1".into()),
            Some(format!("{candidate}, 1, 2")),
        );
        let two_lines = block_y(&mut wrapped, 6) - block_y(&mut wrapped, 5);
        if one_line <= baseline + 2.0 && two_lines > one_line + 8.0 {
            index_name = candidate;
            break;
        }
    }
    assert!(
        !index_name.is_empty(),
        "no index entry length wraps on the second page"
    );

    // Calibrate the filler: standing, the caption is
    // on page 1 and the late marks on page 2; without
    // either the authority entry or the index entry
    // the late marks are back on page 1 (so each
    // list's first pass lists page 1 alone); with the
    // wrapped index entry the caption itself is
    // pushed to page 2. The caption is the last such
    // paragraph, paged by its block, not by text
    // search (the figure entry shares its text).
    let caption_page = |v: &mut DocumentView| {
        let block = v
            .session
            .doc
            .body
            .iter()
            .rposition(|block| {
                block
                    .as_para()
                    .is_some_and(|para| para.plain_text() == "Figure 1: The bridge")
            })
            .unwrap();
        v.session.sel = Selection::caret(Pos {
            story: StoryRef::Body,
            path: Path::top(block),
            off: 0,
        });
        v.caret_rect().expect("caret rect").0 + 1
    };
    let mut fixture = None;
    'search: for count in 1..80 {
        for spacer in [0.0, 3.0, 6.0, 9.0, 12.0] {
            let mut standing = build(
                &index_name,
                count,
                spacer,
                Some("Smith v. Jones\t1".into()),
                Some(format!("{index_name}, 1")),
            );
            if caption_page(&mut standing) != 1 || actual_page(&mut standing, "Late holding") != 2 {
                continue;
            }
            let mut toa_entryless = build(
                &index_name,
                count,
                spacer,
                None,
                Some(format!("{index_name}, 1")),
            );
            if actual_page(&mut toa_entryless, "Late holding") != 1 {
                continue;
            }
            let mut index_entryless = build(
                &index_name,
                count,
                spacer,
                Some("Smith v. Jones\t1".into()),
                None,
            );
            if actual_page(&mut index_entryless, "Late holding") != 1 {
                continue;
            }
            let mut wrapped = build(
                &index_name,
                count,
                spacer,
                Some("Smith v. Jones\t1, 2".into()),
                Some(format!("{index_name}, 1, 2")),
            );
            if caption_page(&mut wrapped) == 2 && actual_page(&mut wrapped, "Late holding") == 2 {
                fixture = Some((count, spacer));
                break 'search;
            }
        }
    }
    let (filler, spacer) = fixture.expect("fixture never straddles the page boundary");

    let mut v = build(
        &index_name,
        filler,
        spacer,
        Some("Smith v. Jones\t1".into()),
        Some(format!("{index_name}, 1")),
    );
    let standing = body_text(&v);
    assert!(
        standing.contains("Smith v. Jones\t1\n")
            && standing.contains("Figure 1: The bridge\t1\n")
            && standing.contains(&format!("{index_name}, 1\n")),
        "standing labels list page 1: {standing:?}"
    );
    assert!(v.update_authorities().unwrap(), "table updated");
    let text = body_text(&v);
    assert!(
        text.contains("Smith v. Jones\t1, 2\n"),
        "authority lists both literal pages: {text:?}"
    );
    assert!(
        text.contains("Figure 1: The bridge\t2\n") && !text.contains("Figure 1: The bridge\t1"),
        "figure entry recomputed to literal page 2, not frozen at 1: {text:?}"
    );
    assert!(
        text.contains(&format!("{index_name}, 1, 2\n"))
            && !text.contains(&format!("{index_name}, 1\n")),
        "index entry wraps listing literal pages 1 and 2: {text:?}"
    );
    assert_eq!(
        text.matches("Shared Spaces").count(),
        1,
        "bibliography rebuilt once beside them: {text:?}"
    );
    assert_eq!(caption_page(&mut v), 2, "caption stands on literal page 2");
    assert_eq!(actual_page(&mut v, "Late holding"), 2);
    let leaders: Vec<_> = v
        .session
        .doc
        .body
        .iter()
        .filter_map(|block| block.as_para())
        .filter(|para| para.props.style.as_deref() == Some("ListEntry"))
        .filter_map(|para| para.props.tabs.as_ref()?.last().map(|tab| tab.leader))
        .collect();
    assert_eq!(
        leaders,
        [TabLeader::Hyphen, TabLeader::Hyphen],
        "chosen hyphen leaders survive every list's pass"
    );
    assert_no_probes(&v);

    // One undo restores the standing page-1 labels;
    // redo restores the recomputed page-2 labels.
    v.undo().unwrap();
    let text = body_text(&v);
    assert!(
        text.contains("Smith v. Jones\t1\n")
            && text.contains("Figure 1: The bridge\t1\n")
            && text.contains(&format!("{index_name}, 1\n")),
        "undo restores standing labels: {text:?}"
    );
    assert_no_probes(&v);
    v.redo().unwrap();
    let text = body_text(&v);
    assert!(
        text.contains("Smith v. Jones\t1, 2\n")
            && text.contains("Figure 1: The bridge\t2\n")
            && text.contains(&format!("{index_name}, 1, 2\n")),
        "redo restores recomputed labels: {text:?}"
    );
    assert_no_probes(&v);
}

#[test]
fn adjacent_listentry_carrier_survives_the_fixpoint() {
    // Dot PR #44 P2, frozen-carrier round: an imported
    // table of figures or index whose carrier
    // paragraph is styled `ListEntry` and stands
    // immediately after the table of authorities'
    // entries. While the authorities pass corrects
    // its list, the other list stands frozen under a
    // prefixed instruction neither boundary
    // recognizes: the bridge entry scan ran through
    // the carrier and its entries, placeholdering
    // them and stripping the frozen field, and the
    // engine rebuild — whose entry test is likewise
    // `ListEntry` with no recognized list field —
    // would delete the carrier as the authorities'
    // next entry. Both variants must survive with
    // their carrier style and field exact, their
    // labels recomputed to the final page, and the
    // whole update one undo step.
    use wordcraft_engine::doc::props::ParaProps;
    use wordcraft_engine::doc::{Style, StyleKind};

    for (heading, instr, stale_entry, final_entry) in [
        (
            "List of Figures",
            "TOC \\c \"Figure\"",
            "Figure 1: The bridge\t9",
            "Figure 1: The bridge\t1",
        ),
        ("Index", "INDEX", "Bridge case, 9", "Bridge case, 1"),
    ] {
        let mut v = view(&format!(
            "Table of Authorities\n\
             Smith v. Jones\t9\n\
             {heading}\n\
             {stale_entry}\n\
             Smith v. Jones held it.\n\
             Figure 1: The bridge\n\
             Tail"
        ));
        if v.session.doc.styles.get("ListEntry").is_none() {
            std::sync::Arc::make_mut(&mut v.session.doc.styles).upsert(Style {
                id: "ListEntry".into(),
                name: "List Entry".into(),
                kind: StyleKind::Paragraph,
                based_on: Some("Normal".into()),
                para: ParaProps {
                    space_after: Some(4.0),
                    ..Default::default()
                },
                hidden: true,
                ..Default::default()
            });
        }
        for index in 0..v.session.doc.body.len() {
            let Some(text) = v
                .session
                .doc
                .para(StoryRef::Body, &Path::top(index))
                .map(|para| para.plain_text())
            else {
                continue;
            };
            let Ok(para) = v.session.doc.para_mut(StoryRef::Body, &Path::top(index)) else {
                continue;
            };
            if text == "Table of Authorities" {
                para.props.style = Some("Heading1".into());
            } else if text.starts_with("Smith v. Jones\t") || text == heading || text == stale_entry
            {
                // The carrier takes the entry style, as
                // an imported list's heading can: that
                // is the boundary under test, and it
                // stands immediately after the
                // authorities entry with nothing
                // between.
                para.props.style = Some("ListEntry".into());
            } else if text == "Figure 1: The bridge" {
                para.props.style = Some("Caption".into());
            }
            para.touch();
        }
        append_object(&mut v, 0, field("TOA"));
        let carrier = block_of(&v, heading);
        assert_eq!(
            carrier,
            block_of(&v, "Smith v. Jones\t9") + 1,
            "{heading} carrier stands immediately after the authorities entry"
        );
        append_object(&mut v, carrier, field(instr));
        let held = block_of(&v, "Smith v. Jones held");
        append_object(&mut v, held, field("TA \\l \"Smith v. Jones\""));
        if instr == "INDEX" {
            append_object(&mut v, held, field("XE \"Bridge case\""));
        }
        v.session.touch();
        v.nav("caret.docStart", false).unwrap();

        let carrier_intact = |v: &DocumentView| {
            let carrier = block_of(v, heading);
            let para = v.session.doc.body[carrier].as_para().unwrap();
            para.props.style.as_deref() == Some("ListEntry")
                && para.objects.iter().any(|object| {
                    matches!(object, InlineObject::Field { instr: field_instr, .. }
                        if field_instr == instr)
                })
        };
        assert!(carrier_intact(&v), "{heading} carrier stands as imported");
        let standing = body_text(&v);
        assert!(
            standing.contains("Smith v. Jones\t9") && standing.contains(stale_entry),
            "standing labels are the stale page 9: {standing:?}"
        );

        assert!(v.update_authorities().unwrap(), "table updated");
        let text = body_text(&v);
        assert!(
            text.contains("Smith v. Jones\t1")
                && text.contains(final_entry)
                && !text.contains("\t9")
                && !text.contains(", 9"),
            "both lists recomputed to the final literal page 1: {text:?}"
        );
        assert!(
            carrier_intact(&v),
            "{heading} carrier survives with style and field exact: {text:?}"
        );
        let carrier = block_of(&v, heading);
        assert_eq!(
            carrier,
            block_of(&v, "Smith v. Jones\t1") + 1,
            "{heading} carrier still stands immediately after the authorities entry"
        );
        assert_eq!(
            para_text(&v, carrier + 1),
            final_entry,
            "{heading} entry stands after its carrier"
        );
        assert_eq!(v.authorities_state().present, 1);
        if instr == "INDEX" {
            assert!(v.index_state().present, "index still present");
        } else {
            assert_eq!(v.figures_state().labels, ["Figure"]);
        }
        assert_no_probes(&v);

        // One undo restores the standing stale labels
        // with the carrier intact; redo restores the
        // final labels, carrier still intact.
        v.undo().unwrap();
        let text = body_text(&v);
        assert!(
            text.contains("Smith v. Jones\t9") && text.contains(stale_entry),
            "one undo restores the standing labels: {text:?}"
        );
        assert!(carrier_intact(&v), "{heading} carrier intact after undo");
        assert_no_probes(&v);
        v.redo().unwrap();
        let text = body_text(&v);
        assert!(
            text.contains("Smith v. Jones\t1") && text.contains(final_entry),
            "redo restores the final labels: {text:?}"
        );
        assert!(carrier_intact(&v), "{heading} carrier intact after redo");
        assert_no_probes(&v);
    }
}

#[test]
fn adjacent_carrier_contextual_spacing_keeps_the_final_page_label() {
    // Dot PR #44, 89/100 round: `ListEntry` carries a
    // 12 pt gap with contextual spacing, so the gap
    // stands only where a paragraph of another style
    // bounds the entries. The placeholders and the
    // frozen adjacent carrier wore clone styles with
    // different ids, and layout suppresses the gap
    // only between paragraphs of the *same* style:
    // the authorities pass therefore laid the mark
    // out below two gaps the restored document does
    // not have (placeholder to frozen carrier, frozen
    // carrier to its entry), listed the page after
    // the one the mark stands on, and the wrong label
    // was stable — every sequence recomputed it from
    // the same over-tall placeholder layout. The
    // fixture is calibrated so the mark stands on
    // page 1 with less than one gap of headroom: one
    // invented gap pushes it to page 2, so a label of
    // page 1 can only come from a pass layout whose
    // style identity matches the restored document.
    use wordcraft_engine::doc::props::ParaProps;
    use wordcraft_engine::doc::{Style, StyleKind};

    let build = |filler: usize, spacer: f32| {
        let mut lines = vec![
            "Table of Authorities".to_string(),
            "Smith v. Jones\t9".to_string(),
            "List of Figures".to_string(),
            "Figure 1: The bridge\t9".to_string(),
        ];
        lines.extend((0..filler).map(|i| format!("Filler {i:02}")));
        lines.extend([
            "Figure 1: The bridge".to_string(),
            "Smith v. Jones held it.".to_string(),
            "Tail".to_string(),
        ]);
        let mut v = view(&lines.join("\n"));
        std::sync::Arc::make_mut(&mut v.session.doc.styles).upsert(Style {
            id: "ListEntry".into(),
            name: "List Entry".into(),
            kind: StyleKind::Paragraph,
            based_on: Some("Normal".into()),
            para: ParaProps {
                space_before: Some(12.0),
                space_after: Some(12.0),
                contextual_spacing: Some(true),
                ..Default::default()
            },
            hidden: true,
            ..Default::default()
        });
        for index in 0..v.session.doc.body.len() {
            let Some(text) = v
                .session
                .doc
                .para(StoryRef::Body, &Path::top(index))
                .map(|para| para.plain_text())
            else {
                continue;
            };
            let Ok(para) = v.session.doc.para_mut(StoryRef::Body, &Path::top(index)) else {
                continue;
            };
            if text == "Table of Authorities" {
                para.props.style = Some("Heading1".into());
            } else if text.starts_with("Smith v. Jones\t")
                || text == "List of Figures"
                || text.starts_with("Figure 1: The bridge\t")
            {
                // The figures carrier takes the entry
                // style and stands immediately after
                // the authorities entry: both bounds
                // of the carrier are same-style bounds
                // whose gaps contextual spacing drops.
                para.props.style = Some("ListEntry".into());
            } else if text == "Figure 1: The bridge" {
                para.props.style = Some("Caption".into());
            } else if text == format!("Filler {:02}", filler - 1) {
                para.props.space_after = Some(spacer);
            }
            para.touch();
        }
        append_object(&mut v, 0, field("TOA"));
        let carrier = block_of(&v, "List of Figures");
        assert_eq!(
            carrier,
            block_of(&v, "Smith v. Jones\t9") + 1,
            "figures carrier stands immediately after the authorities entry"
        );
        append_object(&mut v, carrier, field("TOC \\c \"Figure\""));
        let held = block_of(&v, "Smith v. Jones held");
        append_object(&mut v, held, field("TA \\l \"Smith v. Jones\""));
        v.session.touch();
        // Rebuild the view so its layout is the mutated
        // document's, not the plain text's: calibration
        // below reads pages from that layout, and the
        // entry gap is the whole point of the fixture.
        let mut v = DocumentView::from_session(v.session, "b27".into());
        v.nav("caret.docStart", false).unwrap();
        v
    };
    let caption_page = |v: &mut DocumentView| {
        let block = v
            .session
            .doc
            .body
            .iter()
            .rposition(|block| {
                block
                    .as_para()
                    .is_some_and(|para| para.plain_text() == "Figure 1: The bridge")
            })
            .unwrap();
        v.session.sel = Selection::caret(Pos {
            story: StoryRef::Body,
            path: Path::top(block),
            off: 0,
        });
        v.caret_rect().expect("caret rect").0 + 1
    };

    // Calibrate: standing, caption and mark are on
    // page 1; one more 12 pt gap above them — the
    // gap a placeholder or frozen-carrier clone
    // invents at a same-style bound — puts the mark
    // on page 2.
    let mut fixture = None;
    'search: for count in 1..80 {
        for spacer in [8.0, 11.0, 14.0, 17.0, 20.0] {
            let mut standing = build(count, spacer);
            if caption_page(&mut standing) != 1
                || actual_page(&mut standing, "Smith v. Jones held") != 1
            {
                continue;
            }
            let mut pushed = build(count, spacer + 12.0);
            if actual_page(&mut pushed, "Smith v. Jones held") == 2 {
                fixture = Some((count, spacer));
                break 'search;
            }
        }
    }
    let (filler, spacer) = fixture.expect("fixture never straddles the page boundary");

    let mut v = build(filler, spacer);
    let standing = body_text(&v);
    assert!(
        standing.contains("Smith v. Jones\t9") && standing.contains("Figure 1: The bridge\t9"),
        "standing labels are the stale page 9: {standing:?}"
    );
    assert!(v.update_authorities().unwrap(), "table updated");
    let text = body_text(&v);
    assert!(
        text.contains("Smith v. Jones\t1\n") && text.contains("Figure 1: The bridge\t1\n"),
        "both lists list the literal final page 1, not the placeholder layout's page 2: {text:?}"
    );
    assert!(
        !text.contains("\t9") && !text.contains("\t2"),
        "no stale or invented-gap label stands: {text:?}"
    );
    assert_eq!(caption_page(&mut v), 1, "caption stands on literal page 1");
    assert_eq!(actual_page(&mut v, "Smith v. Jones held"), 1);
    let carrier = block_of(&v, "List of Figures");
    assert_eq!(
        carrier,
        block_of(&v, "Smith v. Jones\t1") + 1,
        "figures carrier still stands immediately after the authorities entry"
    );
    let para = v.session.doc.body[carrier].as_para().unwrap();
    assert_eq!(
        para.props.style.as_deref(),
        Some("ListEntry"),
        "carrier style restored exactly"
    );
    assert!(
        para.objects.iter().any(|object| {
            matches!(object, InlineObject::Field { instr, .. } if instr == "TOC \\c \"Figure\"")
        }),
        "carrier field restored exactly"
    );
    assert_eq!(para_text(&v, carrier + 1), "Figure 1: The bridge\t1");
    let entry_style = v.session.doc.styles.get("ListEntry").expect("entry style");
    assert_eq!(entry_style.para.space_before, Some(12.0));
    assert_eq!(entry_style.para.space_after, Some(12.0));
    assert_eq!(entry_style.para.contextual_spacing, Some(true));
    assert_no_probes(&v);

    // One undo restores the standing stale labels;
    // redo restores the final page-1 labels.
    v.undo().unwrap();
    let text = body_text(&v);
    assert!(
        text.contains("Smith v. Jones\t9") && text.contains("Figure 1: The bridge\t9"),
        "one undo restores the standing labels: {text:?}"
    );
    assert_no_probes(&v);
    v.redo().unwrap();
    let text = body_text(&v);
    assert!(
        text.contains("Smith v. Jones\t1\n") && text.contains("Figure 1: The bridge\t1\n"),
        "redo restores the final labels: {text:?}"
    );
    assert_no_probes(&v);
}
