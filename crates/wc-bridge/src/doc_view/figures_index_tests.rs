//! Batch 25 tests: table of figures and index
//! (engine `references.tableOfFigures` /
//! `references.updateFigures` / `references.markEntry`
//! / `references.index` / `references.updateIndex`)
//! through the bridge API the shell uses. Options,
//! update, wrapped-range conversion, locked and
//! unreachable generated-list refusals, protected
//! honesty, and `.docx` round-trips included.

use super::*;
use wordcraft_engine::doc::props::CharProps;
use wordcraft_engine::doc::{Document, InlineObject, Path};

fn view(text: &str) -> DocumentView {
    let mut v = DocumentView::from_session(Session::new(Document::from_text(text)), "b25".into());
    v.nav("caret.docStart", false).unwrap();
    v
}

fn body_text(v: &DocumentView) -> String {
    v.session.doc.plain_text(StoryRef::Body)
}

fn caption(label: &str, text: &str) -> CaptionOptions {
    CaptionOptions {
        label: label.to_string(),
        text: text.to_string(),
        ..CaptionOptions::default()
    }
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

#[test]
fn figures_insert_update_options_and_honesty() {
    // Two Figure captions and a Table caption; the
    // table of figures lists only its label's, with
    // page numbers, and a selection is never deleted
    // by the insert.
    let mut v = view("Alpha\nBeta\nGamma");
    v.insert_caption(&caption("Figure", "The kiln")).unwrap();
    v.nav("caret.paraDown", false).unwrap();
    v.insert_caption(&caption("Figure", "The lid")).unwrap();
    v.nav("caret.paraDown", false).unwrap();
    v.insert_caption(&caption("Table", "The grid")).unwrap();
    v.nav("caret.docStart", false).unwrap();
    v.set_paragraph_selection_bytes(0, 5);
    v.insert_figures(&FiguresOptions::default()).unwrap();
    let text = body_text(&v);
    assert!(
        text.contains("Alpha")
            && text.contains("Figure 1: The kiln\t1")
            && text.contains("Figure 2: The lid\t1")
            && !text.contains("Table 1: The grid\t1"),
        "figure entries only, selection kept: {text:?}"
    );
    assert_eq!(v.figures_state().labels, ["Figure"]);
    assert!(!v.figures_state().unreachable && !v.figures_state().locked);

    // A caption added later stands stale until Update;
    // one undo of the insert removes the whole table.
    v.nav("caret.docEnd", false).unwrap();
    v.insert_caption(&caption("Figure", "The yard")).unwrap();
    assert!(
        !body_text(&v).contains("Figure 3: The yard\t1"),
        "new caption not listed before update"
    );
    assert!(v.update_figures().unwrap(), "table updated");
    assert!(
        body_text(&v).contains("Figure 3: The yard\t1"),
        "update lists the new caption: {:?}",
        body_text(&v)
    );
    v.undo().unwrap();
    assert!(
        !body_text(&v).contains("Figure 3: The yard\t1"),
        "undo of the update restores the stale entries"
    );
    v.redo().unwrap();
    assert!(body_text(&v).contains("Figure 3: The yard\t1"));

    // Options: a second table for Table, without label
    // and number and without page numbers; and a
    // right-align-off Figure table whose page follows
    // the text after a space. Inserting again adds a
    // table, never replaces one.
    v.nav("caret.docStart", false).unwrap();
    let bare = FiguresOptions {
        label: "Table".to_string(),
        include_label: false,
        page_numbers: false,
        ..FiguresOptions::default()
    };
    v.insert_figures(&bare).unwrap();
    let text = body_text(&v);
    assert!(
        text.contains("\nThe grid\n") && !text.contains("The grid\t"),
        "bare entry without page number: {text:?}"
    );
    assert_eq!(v.figures_state().labels, ["Table", "Figure"]);
    let spaced = FiguresOptions {
        right_align: false,
        leader: ListTabLeader::Hyphen,
        ..FiguresOptions::default()
    };
    v.insert_figures(&spaced).unwrap();
    assert!(
        body_text(&v).contains("Figure 1: The kiln 1"),
        "page number after the text: {:?}",
        body_text(&v)
    );
    assert_eq!(v.figures_state().labels, ["Figure", "Table", "Figure"]);

    // The hyphen leader lands in the entries' tab stops
    // when page numbers are right-aligned.
    let mut v = view("Alpha");
    v.insert_caption(&caption("Figure", "The kiln")).unwrap();
    v.nav("caret.docStart", false).unwrap();
    v.insert_figures(&FiguresOptions {
        leader: ListTabLeader::Hyphen,
        ..FiguresOptions::default()
    })
    .unwrap();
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
        [wordcraft_engine::doc::props::TabLeader::Hyphen],
        "entry tab leader is the chosen one"
    );

    // Refusals change nothing: a label the engine would
    // silently rewrite, a caret in a header or a table,
    // and a protected document.
    let before = body_text(&v);
    let content = v.content_revision();
    for bad in ["", "   ", "Fig\"ure", "Fig\\ure"] {
        let options = FiguresOptions {
            label: bad.to_string(),
            ..FiguresOptions::default()
        };
        assert!(v.insert_figures(&options).is_err(), "refused: {bad:?}");
    }
    let long = FiguresOptions {
        label: "x".repeat(41),
        ..FiguresOptions::default()
    };
    assert!(v.insert_figures(&long).is_err(), "over-long label refused");
    assert_eq!(v.content_revision(), content, "label refusals bump nothing");
    v.edit_header_footer(HeaderFooterKind::Header).unwrap();
    assert!(
        v.insert_figures(&FiguresOptions::default()).is_err(),
        "header table of figures refused"
    );
    v.close_header_footer().unwrap();
    assert_eq!(body_text(&v), before, "refusals mutate nothing");

    let mut v = view("Alpha\nBeta");
    v.insert_table(1, 1).unwrap();
    let before = body_text(&v);
    let content = v.content_revision();
    let err = v.insert_figures(&FiguresOptions::default()).unwrap_err();
    assert!(err.contains("main text"), "refusal says why: {err}");
    assert_eq!(body_text(&v), before, "table refusal mutates nothing");
    assert_eq!(v.content_revision(), content);

    // Update with no table is an exact no-op, and a
    // protected document refuses insert and update.
    let mut v = view("Alpha");
    v.insert_caption(&caption("Figure", "The kiln")).unwrap();
    let content = v.content_revision();
    assert!(!v.update_figures().unwrap(), "no table to update");
    assert_eq!(v.content_revision(), content, "no-op bumps nothing");
    v.session.doc.settings.protection = Some("readOnly".into());
    let before = body_text(&v);
    assert!(
        v.insert_figures(&FiguresOptions::default()).is_err(),
        "protected insert refused"
    );
    assert_eq!(body_text(&v), before, "protected refusal mutates nothing");
    v.session.doc.settings.protection = None;
    v.nav("caret.docStart", false).unwrap();
    v.insert_figures(&FiguresOptions::default()).unwrap();
    v.session.doc.settings.protection = Some("readOnly".into());
    let before = body_text(&v);
    let content = v.content_revision();
    assert!(v.update_figures().is_err(), "protected update refused");
    assert_eq!(body_text(&v), before, "protected update mutates nothing");
    assert_eq!(v.content_revision(), content);

    // The table round-trips .docx: labels and entries
    // survive, and the reopened document still updates.
    let dir = std::env::temp_dir().join(format!("wc-bridge-figures-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("figures.docx");
    v.session.doc.settings.protection = None;
    v.save_to(&path).unwrap();
    let mut reopened = DocumentView::open_path(&path).unwrap();
    assert_eq!(reopened.figures_state().labels, ["Figure"]);
    assert!(body_text(&reopened).contains("Figure 1: The kiln\t1"));
    reopened.nav("caret.docEnd", false).unwrap();
    reopened
        .insert_caption(&caption("Figure", "The yard"))
        .unwrap();
    assert!(reopened.update_figures().unwrap());
    assert!(
        body_text(&reopened).contains("Figure 2: The yard\t1"),
        "reopened table updates: {:?}",
        body_text(&reopened)
    );
    std::fs::remove_dir_all(&dir).ok();
}

#[test]
fn refused_toc_figures_index_keep_autocap_pronoun_continuation() {
    // Batch 70 (the batch-68 class, the
    // collapse-then-run inserts batch 69 named):
    // the AutoCorrect continuation behind an
    // auto-capitalised `I ` — Backspace restores
    // the lowercase `i` the user typed — is
    // engine-private state no snapshot covers.
    // Collapsing the selection, running a table
    // of contents / table of figures / index
    // insert into the protected guard, and
    // rolling back cleared it, so a refused
    // insert that changed nothing ate the
    // reversal and the Backspace after it left
    // `I` standing. The guard's refusal is now
    // asked for at the selection the insert
    // would run from before anything commits:
    // no command runs, no snapshot restores,
    // and the reversal survives all three.
    let mut v = view("Tail");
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
    let redo = v.can_redo();
    let dirty = v.dirty();
    let undo = v.can_undo();
    let content = v.content_revision();
    let text = body_text(&v);
    v.session.also_selected = vec![Pos::body(0, 0)];
    v.session.doc.settings.protection = Some("readOnly".into());
    let err = v.insert_toc(3).unwrap_err();
    assert!(err.contains("protected"), "{err}");
    let err = v.insert_figures(&FiguresOptions::default()).unwrap_err();
    assert!(err.contains("protected"), "{err}");
    let err = v.insert_index(&IndexOptions::default()).unwrap_err();
    assert!(err.contains("protected"), "{err}");
    assert!(!v.has_toc(), "no table of contents was inserted");
    assert!(
        v.figures_state().labels.is_empty(),
        "no table of figures was inserted"
    );
    assert!(!v.index_state().present, "no index was inserted");
    assert_eq!(body_text(&v), text, "refusals edit nothing");
    assert_eq!(
        v.paragraph_selection_bytes(),
        selection,
        "refusals leave the caret where they found it"
    );
    assert_eq!(v.can_redo(), redo, "refusals keep redo");
    assert_eq!(v.dirty(), dirty, "refusals keep dirty");
    assert_eq!(v.can_undo(), undo, "refusals keep undo");
    assert_eq!(v.content_revision(), content, "refusals bump nothing");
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
        "the lowercase-i reversal survives the refused inserts"
    );

    // The standing-list acts refuse the same way:
    // replacing a table of contents (probe before
    // shared text is split) and re-setting an index
    // (probe at the standing selection, nothing
    // collapses) keep the reversal too.
    for replace_toc in [true, false] {
        let mut v = view("Tail");
        v.nav("caret.docEnd", false).unwrap();
        if replace_toc {
            assert!(!v.insert_toc(3).unwrap(), "new table inserted");
        } else {
            assert!(
                !v.insert_index(&IndexOptions::default()).unwrap(),
                "new index inserted"
            );
        }
        v.nav("caret.docStart", false).unwrap();
        v.insert_text("i").unwrap();
        v.insert_text(" ").unwrap();
        assert_eq!(v.paragraph_text(), "I Tail");
        let text = body_text(&v);
        let content = v.content_revision();
        v.session.doc.settings.protection = Some("readOnly".into());
        let err = if replace_toc {
            v.insert_toc(3).unwrap_err()
        } else {
            v.insert_index(&IndexOptions::default()).unwrap_err()
        };
        assert!(err.contains("protected"), "{err}");
        assert_eq!(body_text(&v), text, "refusal edits nothing");
        assert_eq!(v.content_revision(), content, "refusal bumps nothing");
        v.session.doc.settings.protection = None;
        v.backspace().unwrap();
        assert_eq!(
            v.paragraph_text(),
            "iTail",
            "the reversal survives the refused {}",
            if replace_toc {
                "table-of-contents replace"
            } else {
                "index re-set"
            }
        );
    }
}

#[test]
fn refused_update_remove_mark_keep_autocap_pronoun_continuation() {
    // Batch 71 (the batch-68 class, the
    // update/remove/mark acts batch 70 named):
    // the AutoCorrect continuation behind an
    // auto-capitalised `I ` — Backspace restores
    // the lowercase `i` the user typed — is
    // engine-private state no snapshot covers.
    // Running a protected table-of-contents
    // update or remove, table-of-figures or
    // index update, or index-entry mark into
    // the guard and rolling back cleared it,
    // so a refusal that changed nothing ate
    // the reversal and the Backspace after it
    // left `I` standing. The guard's refusal
    // is now asked for at the standing
    // selection before anything commits: no
    // command runs, no shared text splits, no
    // snapshot restores, and the reversal
    // survives all five.
    let mut v = view("Tail");
    v.nav("caret.docEnd", false).unwrap();
    assert!(!v.insert_toc(3).unwrap(), "new table inserted");
    v.insert_figures(&FiguresOptions::default()).unwrap();
    // The insert leaves the caret in the table's
    // entries; the index goes in the main text
    // after them, never inside a generated list.
    v.nav("caret.docEnd", false).unwrap();
    assert!(
        !v.insert_index(&IndexOptions::default()).unwrap(),
        "new index inserted"
    );
    assert!(v.has_toc(), "table of contents stands");
    assert_eq!(v.figures_state().labels, ["Figure"]);
    assert!(v.index_state().present, "index stands");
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
    let redo = v.can_redo();
    let dirty = v.dirty();
    let undo = v.can_undo();
    let content = v.content_revision();
    let text = body_text(&v);
    v.session.also_selected = vec![Pos::body(0, 0)];
    v.session.doc.settings.protection = Some("readOnly".into());
    let err = v.update_toc().unwrap_err();
    assert!(err.contains("protected"), "{err}");
    let err = v.remove_toc().unwrap_err();
    assert!(
        err.contains("references.removeToc") && err.contains("protected"),
        "{err}"
    );
    let err = v.update_figures().unwrap_err();
    assert!(err.contains("protected"), "{err}");
    let err = v.update_index().unwrap_err();
    assert!(err.contains("protected"), "{err}");
    let err = v
        .mark_index_entry(&IndexEntryOptions {
            entry: "Tail".to_string(),
            ..IndexEntryOptions::default()
        })
        .unwrap_err();
    assert!(err.contains("protected"), "{err}");
    assert!(v.has_toc(), "the table of contents still stands");
    assert_eq!(
        v.figures_state().labels,
        ["Figure"],
        "the table of figures still stands"
    );
    assert!(v.index_state().present, "the index still stands");
    assert_eq!(v.index_state().marked, 0, "no entry was marked");
    assert_eq!(body_text(&v), text, "refusals edit nothing");
    assert_eq!(
        v.paragraph_selection_bytes(),
        selection,
        "refusals leave the caret where they found it"
    );
    assert_eq!(v.can_redo(), redo, "refusals keep redo");
    assert_eq!(v.dirty(), dirty, "refusals keep dirty");
    assert_eq!(v.can_undo(), undo, "refusals keep undo");
    assert_eq!(v.content_revision(), content, "refusals bump nothing");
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
        "the lowercase-i reversal survives the refused acts"
    );

    // An imported TOC range removes by
    // conversion first, so its remove (and its
    // update) ask the guard of the conversion
    // command, before the checkpoint and the
    // shared-text split: the refusal names
    // that command and the reversal survives.
    let mut doc = Document::from_text("Tail\nOld entry\t9\nAlpha");
    {
        let entry = doc.para_mut(StoryRef::Body, &Path::top(1)).unwrap();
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
    let mut v = DocumentView::from_session(Session::new(doc), "b71".into());
    v.nav("caret.docStart", false).unwrap();
    assert!(v.has_toc(), "imported range counts as a table");
    v.insert_text("i").unwrap();
    v.insert_text(" ").unwrap();
    assert_eq!(v.paragraph_text(), "I Tail");
    let text = body_text(&v);
    let content = v.content_revision();
    v.session.doc.settings.protection = Some("readOnly".into());
    let err = v.update_toc().unwrap_err();
    assert!(
        err.contains("references.updateToc") && err.contains("protected"),
        "{err}"
    );
    let err = v.remove_toc().unwrap_err();
    assert!(
        err.contains("references.updateToc") && err.contains("protected"),
        "the imported remove names its conversion: {err}"
    );
    assert!(v.has_toc(), "the imported range still stands");
    assert_eq!(body_text(&v), text, "refusals edit nothing");
    assert_eq!(v.content_revision(), content, "refusals bump nothing");
    v.session.doc.settings.protection = None;
    v.backspace().unwrap();
    assert_eq!(
        v.paragraph_text(),
        "iTail",
        "the reversal survives the refused imported acts"
    );
}

#[test]
fn index_mark_insert_update_and_honesty() {
    // Mark a selection with a subentry and bold page
    // number; the text is kept and the mark counted.
    let mut v = view("The kiln fires.\nThe oven cools.\nKilns everywhere.");
    v.set_paragraph_selection_bytes(4, 8);
    let marked = v
        .mark_index_entry(&IndexEntryOptions {
            entry: "Kilns".to_string(),
            subentry: "firing".to_string(),
            bold: true,
            ..IndexEntryOptions::default()
        })
        .unwrap();
    assert_eq!(marked, 1);
    assert_eq!(v.selected_text(), "kiln", "selection kept");
    assert_eq!(v.index_state().marked, 1);
    assert!(!v.index_state().present);

    // Mark All from a caret searches the entry text:
    // first whole-word same-case match per paragraph.
    let mut v = view("kiln one\nkiln two\noven kiln three\nKiln four");
    let marked = v
        .mark_index_entry(&IndexEntryOptions {
            entry: "kiln".to_string(),
            all: true,
            ..IndexEntryOptions::default()
        })
        .unwrap();
    assert_eq!(marked, 3, "same-case whole-word matches only");
    assert_eq!(v.index_state().marked, 3);
    // Marking all again finds every paragraph already
    // carrying the entry: zero, reported as zero.
    let marked = v
        .mark_index_entry(&IndexEntryOptions {
            entry: "kiln".to_string(),
            all: true,
            ..IndexEntryOptions::default()
        })
        .unwrap();
    assert_eq!(marked, 0, "already marked everywhere");
    assert_eq!(v.index_state().marked, 3, "no duplicate marks");

    // Cross-reference and bookmark page-range entries;
    // both together, a colon, a quote, an over-long
    // entry, and hidden/missing bookmarks refuse.
    let mut v = view("Alpha beta gamma.\nDelta epsilon.");
    v.set_paragraph_selection_bytes(6, 10);
    assert!(v.add_bookmark("Spot").unwrap());
    v.nav("caret.docEnd", false).unwrap();
    assert_eq!(
        v.mark_index_entry(&IndexEntryOptions {
            entry: "Beta".to_string(),
            bookmark: Some("Spot".to_string()),
            ..IndexEntryOptions::default()
        })
        .unwrap(),
        1
    );
    assert_eq!(
        v.mark_index_entry(&IndexEntryOptions {
            entry: "Alpha".to_string(),
            cross_reference: "See Beta".to_string(),
            ..IndexEntryOptions::default()
        })
        .unwrap(),
        1
    );
    let before = body_text(&v);
    let content = v.content_revision();
    for bad in [
        IndexEntryOptions {
            entry: "Both".to_string(),
            cross_reference: "See Beta".to_string(),
            bookmark: Some("Spot".to_string()),
            ..IndexEntryOptions::default()
        },
        IndexEntryOptions {
            entry: "Main:Sub".to_string(),
            ..IndexEntryOptions::default()
        },
        IndexEntryOptions {
            entry: "Say \"hi\"".to_string(),
            ..IndexEntryOptions::default()
        },
        IndexEntryOptions {
            entry: "Back\\slash".to_string(),
            ..IndexEntryOptions::default()
        },
        IndexEntryOptions {
            entry: "x".repeat(201),
            ..IndexEntryOptions::default()
        },
        IndexEntryOptions {
            entry: "Ghost".to_string(),
            bookmark: Some("Missing".to_string()),
            ..IndexEntryOptions::default()
        },
        IndexEntryOptions {
            entry: "Hidden".to_string(),
            bookmark: Some("_Toc1".to_string()),
            ..IndexEntryOptions::default()
        },
        IndexEntryOptions::default(),
    ] {
        assert!(v.mark_index_entry(&bad).is_err(), "refused: {bad:?}");
    }
    assert_eq!(body_text(&v), before, "refusals mutate nothing");
    assert_eq!(v.content_revision(), content, "refusals bump nothing");
    v.edit_header_footer(HeaderFooterKind::Header).unwrap();
    assert!(
        v.mark_index_entry(&IndexEntryOptions {
            entry: "Header".to_string(),
            ..IndexEntryOptions::default()
        })
        .is_err(),
        "header mark refused"
    );
    v.close_header_footer().unwrap();
    assert_eq!(body_text(&v), before, "header refusal mutates nothing");

    // Insert the index: letter headings, sorted entries
    // with page numbers, the selection kept; inserting
    // again re-sets its settings in place (run-in, two
    // columns, no headings, comma page numbers) and
    // leaves the selection where it is.
    v.nav("caret.docStart", false).unwrap();
    v.set_paragraph_selection_bytes(0, 5);
    assert!(
        !v.insert_index(&IndexOptions::default()).unwrap(),
        "new index inserted"
    );
    let text = body_text(&v);
    assert!(
        text.contains("Alpha") && text.contains("Beta\t1"),
        "index entries with pages: {text:?}"
    );
    assert!(v.index_state().present);
    assert_eq!(v.index_state().marked, 2);
    v.nav("caret.docEnd", false).unwrap();
    v.set_paragraph_selection_bytes(0, 5);
    let selected = v.selected_text();
    assert!(
        v.insert_index(&IndexOptions {
            kind: IndexType::RunIn,
            columns: 2,
            right_align: false,
            headings: false,
            ..IndexOptions::default()
        })
        .unwrap(),
        "existing index re-set"
    );
    assert_eq!(v.selected_text(), selected, "selection kept on re-set");
    let text = body_text(&v);
    assert!(
        text.contains("Beta, 1"),
        "comma page number after re-set: {text:?}"
    );
    let index_fields = v
        .session
        .doc
        .body
        .iter()
        .filter_map(|block| block.as_para())
        .flat_map(|para| para.objects.iter())
        .filter(|object| {
            matches!(object, InlineObject::Field { instr, .. }
                if wordcraft_engine::cmd::references::FieldCode::parse(instr).name
                    == "INDEX")
        })
        .count();
    assert_eq!(index_fields, 1, "re-set never adds a second index");

    // A mark added later stands stale until Update.
    v.nav("caret.docStart", false).unwrap();
    v.mark_index_entry(&IndexEntryOptions {
        entry: "Gamma".to_string(),
        ..IndexEntryOptions::default()
    })
    .unwrap();
    assert!(
        !body_text(&v).contains("Gamma, 1"),
        "new mark not listed before update"
    );
    assert!(v.update_index().unwrap(), "index updated");
    assert!(
        body_text(&v).contains("Gamma, 1"),
        "update lists the new mark: {:?}",
        body_text(&v)
    );

    // Bad columns refuse; update with no index is an
    // exact no-op; a protected document refuses mark,
    // insert, and update.
    for columns in [0, 5] {
        assert!(
            v.insert_index(&IndexOptions {
                columns,
                ..IndexOptions::default()
            })
            .is_err(),
            "columns {columns} refused"
        );
    }
    let mut v = view("Alpha kiln.");
    let content = v.content_revision();
    assert!(!v.update_index().unwrap(), "no index to update");
    assert_eq!(v.content_revision(), content, "no-op bumps nothing");
    v.session.doc.settings.protection = Some("readOnly".into());
    let before = body_text(&v);
    assert!(
        v.mark_index_entry(&IndexEntryOptions {
            entry: "Kiln".to_string(),
            ..IndexEntryOptions::default()
        })
        .is_err(),
        "protected mark refused"
    );
    assert!(
        v.insert_index(&IndexOptions::default()).is_err(),
        "protected insert refused"
    );
    assert_eq!(body_text(&v), before, "protected refusals mutate nothing");
    v.session.doc.settings.protection = None;
    v.mark_index_entry(&IndexEntryOptions {
        entry: "Kiln".to_string(),
        ..IndexEntryOptions::default()
    })
    .unwrap();
    v.nav("caret.docEnd", false).unwrap();
    v.insert_index(&IndexOptions::default()).unwrap();
    v.session.doc.settings.protection = Some("readOnly".into());
    let before = body_text(&v);
    let content = v.content_revision();
    assert!(v.update_index().is_err(), "protected update refused");
    assert_eq!(body_text(&v), before, "protected update mutates nothing");
    assert_eq!(v.content_revision(), content);

    // The index round-trips .docx: present, marks
    // counted, entries survive, update still works.
    let dir = std::env::temp_dir().join(format!("wc-bridge-index-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("index.docx");
    v.session.doc.settings.protection = None;
    v.save_to(&path).unwrap();
    let mut reopened = DocumentView::open_path(&path).unwrap();
    assert!(reopened.index_state().present);
    assert_eq!(reopened.index_state().marked, 1);
    assert!(body_text(&reopened).contains("Kiln\t1"));
    reopened.nav("caret.docStart", false).unwrap();
    reopened
        .mark_index_entry(&IndexEntryOptions {
            entry: "Alpha".to_string(),
            ..IndexEntryOptions::default()
        })
        .unwrap();
    assert!(reopened.update_index().unwrap());
    assert!(
        body_text(&reopened).contains("Alpha\t1"),
        "reopened index updates: {:?}",
        body_text(&reopened)
    );
    std::fs::remove_dir_all(&dir).ok();
}

#[test]
fn generated_list_blockers_and_wrapped_ranges() {
    // An imported table of figures held as a range
    // field converts and rebuilds on update, keeping
    // the text after its field end.
    let mut v = view("Alpha\nFigure 9: Old entry\t9 KeepAfter\nBeta");
    v.insert_caption(&caption("Figure", "The kiln")).unwrap();
    // Wrap block 2 (the old entry) in a TOC \c range.
    {
        let para = v
            .session
            .doc
            .para_mut(StoryRef::Body, &Path::top(2))
            .unwrap();
        let end = para.len() - " KeepAfter".len();
        para.insert_object(end, InlineObject::FieldEnd, &CharProps::default())
            .unwrap();
        para.insert_object(
            0,
            InlineObject::FieldStart {
                instr: "TOC \\c \"Figure\"".to_string(),
                locked: false,
                dirty: false,
            },
            &CharProps::default(),
        )
        .unwrap();
    }
    assert_eq!(v.figures_state().labels, ["Figure"]);
    assert!(v.update_figures().unwrap(), "wrapped table updated");
    let text = body_text(&v);
    assert!(
        text.contains("Figure 1: The kiln\t1")
            && text.contains("KeepAfter")
            && !text.contains("Old entry"),
        "converted, rebuilt, suffix kept: {text:?}"
    );

    // An imported index range likewise.
    let mut v = view("Alpha kiln.\nOld entry, 9\nBeta");
    v.mark_index_entry(&IndexEntryOptions {
        entry: "Kiln".to_string(),
        ..IndexEntryOptions::default()
    })
    .unwrap();
    {
        let para = v
            .session
            .doc
            .para_mut(StoryRef::Body, &Path::top(1))
            .unwrap();
        let end = para.len();
        para.insert_object(end, InlineObject::FieldEnd, &CharProps::default())
            .unwrap();
        para.insert_object(
            0,
            InlineObject::FieldStart {
                instr: "INDEX \\h \"A\"".to_string(),
                locked: false,
                dirty: false,
            },
            &CharProps::default(),
        )
        .unwrap();
    }
    assert!(v.index_state().present);
    assert!(v.update_index().unwrap(), "wrapped index updated");
    let text = body_text(&v);
    assert!(
        text.contains("Kiln, 1") && !text.contains("Old entry"),
        "converted and rebuilt: {text:?}"
    );

    // A table of figures in a table cell is unreachable:
    // the heading never claims it, insert/update of
    // either list refuse and mutate nothing, and
    // marking an entry still works.
    let mut v = view("Alpha kiln.\nBeta");
    v.insert_table(1, 1).unwrap();
    {
        let path = v.session.sel.focus.path.clone();
        let para = v.session.doc.para_mut(StoryRef::Body, &path).unwrap();
        para.insert_object(0, field("TOC \\c \"Figure\""), &CharProps::default())
            .unwrap();
    }
    v.nav("caret.docEnd", false).unwrap();
    let state = v.figures_state();
    assert!(state.labels.is_empty() && state.unreachable, "{state:?}");
    let before = body_text(&v);
    let content = v.content_revision();
    for result in [
        v.update_figures().map(|_| ()),
        v.insert_figures(&FiguresOptions::default()),
        v.insert_index(&IndexOptions::default()).map(|_| ()),
        v.update_index().map(|_| ()),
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
    assert_eq!(
        v.mark_index_entry(&IndexEntryOptions {
            entry: "Kiln".to_string(),
            ..IndexEntryOptions::default()
        })
        .unwrap(),
        1,
        "marking is not a rebuild and still works"
    );

    // A locked main-text list refuses the rebuild that
    // would rewrite its result — another list's insert
    // included — and unlocking restores update.
    let mut v = view("Alpha");
    v.insert_caption(&caption("Figure", "The kiln")).unwrap();
    v.nav("caret.docStart", false).unwrap();
    v.insert_figures(&FiguresOptions::default()).unwrap();
    for block in 0..v.session.doc.body.len() {
        let para = v
            .session
            .doc
            .para_mut(StoryRef::Body, &Path::top(block))
            .unwrap();
        for object in &mut para.objects {
            if let InlineObject::Field { instr, locked, .. } = object
                && instr.contains("\\c")
            {
                *locked = true;
            }
        }
    }
    assert!(v.figures_state().locked);
    let before = body_text(&v);
    let content = v.content_revision();
    let err = v.update_figures().unwrap_err();
    assert!(err.contains("locked"), "refusal says why: {err}");
    assert!(v.insert_index(&IndexOptions::default()).is_err());
    assert_eq!(body_text(&v), before, "locked refusals mutate nothing");
    assert_eq!(v.content_revision(), content);
    for block in 0..v.session.doc.body.len() {
        let para = v
            .session
            .doc
            .para_mut(StoryRef::Body, &Path::top(block))
            .unwrap();
        for object in &mut para.objects {
            if let InlineObject::Field { locked, .. } = object {
                *locked = false;
            }
        }
    }
    assert!(v.update_figures().unwrap(), "unlocked table updates");

    // A locked bibliography in the main text blocks a
    // figures update too: the rebuild covers it, so
    // its lock is honored here, not only in its own
    // (not yet offered) panel.
    append_object(
        &mut v,
        0,
        InlineObject::Field {
            instr: "BIBLIOGRAPHY".to_string(),
            result: String::new(),
            locked: true,
            dirty: false,
            code: false,
            form: String::new(),
        },
    );
    assert!(
        v.update_figures().is_err(),
        "locked bibliography blocks the shared rebuild"
    );

    // Two generated fields sharing one paragraph: only
    // the first would rebuild, so both insert and
    // update refuse instead of leaving the second stale.
    let mut v = view("Alpha");
    v.insert_caption(&caption("Figure", "The kiln")).unwrap();
    v.nav("caret.docStart", false).unwrap();
    v.insert_figures(&FiguresOptions::default()).unwrap();
    let head = v
        .session
        .doc
        .body
        .iter()
        .position(|block| {
            block.as_para().is_some_and(|para| {
                para.objects.iter().any(|object| {
                    matches!(object, InlineObject::Field { instr, .. }
                        if instr.contains("\\c"))
                })
            })
        })
        .unwrap();
    append_object(&mut v, head, field("INDEX"));
    assert!(v.figures_state().unreachable);
    assert!(v.update_figures().is_err(), "shared paragraph refuses");
    assert!(v.update_index().is_err(), "shared paragraph refuses");

    // An index range following text in its paragraph is
    // not claimed as present and refuses update with
    // the reason, never a no-op success.
    let mut v = view("Keep this\nAlpha kiln.");
    append_object(
        &mut v,
        0,
        InlineObject::FieldStart {
            instr: "INDEX".to_string(),
            locked: false,
            dirty: false,
        },
    );
    append_object(&mut v, 0, InlineObject::FieldEnd);
    assert!(!v.index_state().present && v.index_state().unreachable);
    let err = v.update_index().unwrap_err();
    assert!(err.contains("can't be updated"), "refusal says why: {err}");

    // A locked table of figures in the header is frozen
    // as its lock asks: it blocks nothing in the main
    // text.
    let mut v = view("Alpha");
    v.insert_caption(&caption("Figure", "The kiln")).unwrap();
    v.edit_header_footer(HeaderFooterKind::Header).unwrap();
    {
        let story = v.session.sel.focus.story;
        let path = v.session.sel.focus.path.clone();
        let para = v.session.doc.para_mut(story, &path).unwrap();
        para.insert_object(
            0,
            InlineObject::Field {
                instr: "TOC \\c \"Figure\"".to_string(),
                result: "Frozen".to_string(),
                locked: true,
                dirty: false,
                code: false,
                form: String::new(),
            },
            &CharProps::default(),
        )
        .unwrap();
    }
    v.close_header_footer().unwrap();
    assert!(!v.figures_state().unreachable && !v.figures_state().locked);
    v.nav("caret.docStart", false).unwrap();
    v.insert_figures(&FiguresOptions::default()).unwrap();
    assert_eq!(v.figures_state().labels, ["Figure"]);

    // Two locked tables sharing one paragraph (Dot
    // PR #42 P2): the rebuild picks the first carrier
    // and clears both cached results, so the lock
    // blocks even though neither list is reachable
    // alone — cache, selection, and revision exact.
    let mut v = view("Alpha\nBeta");
    v.insert_caption(&caption("Figure", "The kiln")).unwrap();
    for _ in 0..2 {
        append_object(
            &mut v,
            0,
            InlineObject::Field {
                instr: "TOC \\c \"Figure\"".to_string(),
                result: "Frozen entry".to_string(),
                locked: true,
                dirty: false,
                code: false,
                form: String::new(),
            },
        );
    }
    v.nav("caret.docEnd", false).unwrap();
    let state = v.figures_state();
    assert!(state.locked, "shared locked carrier blocks: {state:?}");
    let before = body_text(&v);
    let content = v.content_revision();
    let selection = v.save_selection();
    for result in [
        v.insert_figures(&FiguresOptions::default()),
        v.update_figures().map(|_| ()),
        v.insert_index(&IndexOptions::default()).map(|_| ()),
    ] {
        let err = result.unwrap_err();
        assert!(err.contains("locked"), "refusal says why: {err}");
    }
    assert_eq!(body_text(&v), before, "locked cache stands exact");
    assert_eq!(v.content_revision(), content);
    assert_eq!(v.save_selection(), selection, "selection exact");

    // Inserting inside a wrapped range's entries (Dot
    // PR #42 P2) refuses: the conversion would delete
    // the new carrier with the old entries and report
    // success for a list that no longer stands. The
    // field count, text, selection, and revision stand
    // exact; marking there refuses likewise, and Mark
    // All landing a match in the entries rolls back.
    let mut v = view("Alpha\nFigure 9: Old kiln entry\t9\nBeta kiln");
    v.insert_caption(&caption("Figure", "The kiln")).unwrap();
    {
        let para = v
            .session
            .doc
            .para_mut(StoryRef::Body, &Path::top(2))
            .unwrap();
        let end = para.len();
        para.insert_object(end, InlineObject::FieldEnd, &CharProps::default())
            .unwrap();
        para.insert_object(
            0,
            InlineObject::FieldStart {
                instr: "TOC \\c \"Figure\"".to_string(),
                locked: false,
                dirty: false,
            },
            &CharProps::default(),
        )
        .unwrap();
    }
    // Caret inside the range's entry paragraph.
    v.nav("caret.docStart", false).unwrap();
    v.nav("caret.paraDown", false).unwrap();
    v.nav("caret.paraDown", false).unwrap();
    let fields = |v: &DocumentView| {
        v.session
            .doc
            .body
            .iter()
            .filter_map(|block| block.as_para())
            .flat_map(|para| para.objects.iter())
            .filter(|object| {
                matches!(object, InlineObject::Field { instr, .. }
                    if instr.contains("\\c"))
                    || matches!(object, InlineObject::FieldStart { instr, .. }
                        if instr.contains("\\c"))
            })
            .count()
    };
    assert_eq!(fields(&v), 1);
    let before = body_text(&v);
    let content = v.content_revision();
    let selection = v.save_selection();
    let err = v.insert_figures(&FiguresOptions::default()).unwrap_err();
    assert!(err.contains("outside a generated list"), "why: {err}");
    assert!(v.insert_index(&IndexOptions::default()).is_err());
    assert!(
        v.mark_index_entry(&IndexEntryOptions {
            entry: "Kiln".to_string(),
            ..IndexEntryOptions::default()
        })
        .is_err(),
        "mark inside entries refuses"
    );
    assert_eq!(fields(&v), 1, "no phantom list inserted");
    assert_eq!(body_text(&v), before);
    assert_eq!(v.content_revision(), content);
    assert_eq!(v.save_selection(), selection);
    // Mark All from outside: the match inside the
    // range entries would be deleted on update, so
    // the whole mark rolls back — and publishes
    // nothing (Dot PR #88 P2): the bridge mutation
    // finishes only once a mark is accepted, so
    // layout/scene, content/paint revisions, and
    // save counters stand where they stood and a
    // selection saved before the refusal still
    // restores after it.
    v.nav("caret.docEnd", false).unwrap();
    let content = v.content_revision();
    let paint = v.paint_generation();
    let edits = v.edits_since_save();
    let undo = v.can_undo();
    let dirty = v.dirty();
    let saved = v.save_selection();
    let scene = v.scene(0).expect("first page scene");
    let err = v
        .mark_index_entry(&IndexEntryOptions {
            entry: "kiln".to_string(),
            all: true,
            ..IndexEntryOptions::default()
        })
        .unwrap_err();
    assert!(err.contains("outside a generated list"), "why: {err}");
    assert_eq!(v.index_state().marked, 0, "mark all rolled back");
    assert_eq!(body_text(&v), before);
    assert_eq!(
        v.content_revision(),
        content,
        "refused mark all bumps no content revision"
    );
    assert_eq!(
        v.paint_generation(),
        paint,
        "refused mark all bumps no paint generation"
    );
    assert_eq!(
        v.edits_since_save(),
        edits,
        "refused mark all counts no edit since save"
    );
    assert_eq!(v.can_undo(), undo, "refused mark all keeps undo");
    assert_eq!(v.dirty(), dirty, "refused mark all keeps dirty");
    assert!(
        std::sync::Arc::ptr_eq(&scene, &v.scene(0).expect("first page scene")),
        "refused mark all leaves the cached scene standing"
    );
    assert!(
        v.restore_selection(&saved),
        "a selection saved before the refusal still restores"
    );
    // Outside the entries the insert works and the
    // range converts on the shared rebuild.
    v.nav("caret.docStart", false).unwrap();
    v.insert_figures(&FiguresOptions::default()).unwrap();
    assert_eq!(v.figures_state().labels, ["Figure", "Figure"]);

    // A wrapped range closed beyond the engine's
    // 10,000-block search (Dot PR #42 P2) is
    // unreachable: update refuses instead of returning
    // true over a stale cache. Closed at the last
    // block the search reaches, it converts.
    for (fillers, reachable) in [(9_999usize, true), (10_000usize, false)] {
        let mut text = String::from("Alpha");
        for _ in 0..fillers {
            text.push_str("\nFiller");
        }
        text.push_str("\nOld entry");
        let mut v = view(&text);
        v.insert_caption(&caption("Figure", "The kiln")).unwrap();
        // Caption lands after block 0; wrap from block 2
        // (first filler) to the last block, so the
        // closing block stands `fillers` blocks after
        // the start.
        let last = v.session.doc.body.len() - 1;
        {
            let para = v
                .session
                .doc
                .para_mut(StoryRef::Body, &Path::top(last))
                .unwrap();
            let end = para.len();
            para.insert_object(end, InlineObject::FieldEnd, &CharProps::default())
                .unwrap();
        }
        {
            let para = v
                .session
                .doc
                .para_mut(StoryRef::Body, &Path::top(2))
                .unwrap();
            para.insert_object(
                0,
                InlineObject::FieldStart {
                    instr: "TOC \\c \"Figure\"".to_string(),
                    locked: false,
                    dirty: false,
                },
                &CharProps::default(),
            )
            .unwrap();
        }
        let state = v.figures_state();
        if reachable {
            assert_eq!(state.labels, ["Figure"], "boundary inside: {state:?}");
            assert!(v.update_figures().unwrap());
            assert!(
                body_text(&v).contains("Figure 1: The kiln\t1"),
                "boundary range rebuilt"
            );
        } else {
            assert!(
                state.labels.is_empty() && state.unreachable,
                "boundary outside: {state:?}"
            );
            let before = body_text(&v);
            let content = v.content_revision();
            let err = v.update_figures().unwrap_err();
            assert!(err.contains("can't be updated"), "why: {err}");
            assert_eq!(body_text(&v), before, "stale cache not claimed updated");
            assert_eq!(v.content_revision(), content);
        }
    }

    // A locked list in a table cell inside a wrapped
    // range's result (Dot PR #42 round 2 P2): the
    // conversion deletes every block between the
    // range's ends, table and locked field included,
    // so the lock blocks. The same locked field in an
    // independent table is frozen and blocks nothing.
    for wrapped in [true, false] {
        let mut v = view("Alpha\nBeta\nGamma");
        v.insert_caption(&caption("Figure", "The kiln")).unwrap();
        v.nav("caret.docEnd", false).unwrap();
        v.insert_table(1, 1).unwrap();
        {
            let path = v.session.sel.focus.path.clone();
            let para = v.session.doc.para_mut(StoryRef::Body, &path).unwrap();
            para.insert_object(
                0,
                InlineObject::Field {
                    instr: "INDEX".to_string(),
                    result: "Frozen".to_string(),
                    locked: true,
                    dirty: false,
                    code: false,
                    form: String::new(),
                },
                &CharProps::default(),
            )
            .unwrap();
        }
        if wrapped {
            let last = v.session.doc.body.len() - 1;
            {
                let para = v
                    .session
                    .doc
                    .para_mut(StoryRef::Body, &Path::top(last))
                    .unwrap();
                let end = para.len();
                para.insert_object(end, InlineObject::FieldEnd, &CharProps::default())
                    .unwrap();
            }
            append_object(
                &mut v,
                0,
                InlineObject::FieldStart {
                    instr: "TOC \\c \"Figure\"".to_string(),
                    locked: false,
                    dirty: false,
                },
            );
            // FieldStart must open the paragraph to be a
            // wrapped list; move it to the front.
            let para = v
                .session
                .doc
                .para_mut(StoryRef::Body, &Path::top(0))
                .unwrap();
            let start = para.objects.pop().unwrap();
            para.objects.insert(0, start);
            para.text = format!("\u{fffc}{}", para.text.trim_end_matches('\u{fffc}'));
        }
        v.nav("caret.docStart", false).unwrap();
        if wrapped {
            assert!(v.figures_state().locked, "locked in range result blocks");
            let before = body_text(&v);
            let content = v.content_revision();
            let selection = v.save_selection();
            for result in [
                v.update_figures().map(|_| ()),
                v.insert_figures(&FiguresOptions::default()),
                v.insert_index(&IndexOptions::default()).map(|_| ()),
            ] {
                let err = result.unwrap_err();
                assert!(err.contains("locked"), "refusal says why: {err}");
            }
            assert_eq!(body_text(&v), before, "table and cache stand exact");
            assert_eq!(v.content_revision(), content);
            assert_eq!(v.save_selection(), selection);
        } else {
            assert!(
                !v.figures_state().locked && !v.figures_state().unreachable,
                "independent locked table list blocks nothing: {:?}",
                v.figures_state()
            );
            v.insert_figures(&FiguresOptions::default()).unwrap();
            assert_eq!(v.figures_state().labels, ["Figure"]);
        }
    }

    // Span identity includes the story (Dot PR #42
    // round 3 P2): a locked header index whose
    // (path, offset) overlaps a valid body range's
    // coordinates is not inside that range — update
    // succeeds and the header cache/lock stand exact.
    let mut v = view("Alpha\nOld entry\nBeta\nGamma");
    v.insert_caption(&caption("Figure", "The kiln")).unwrap();
    // Wrap blocks 2..3 (old entry) in a TOC \c range
    // spanning body paragraphs 2 to 3.
    {
        let para = v
            .session
            .doc
            .para_mut(StoryRef::Body, &Path::top(3))
            .unwrap();
        let end = para.len();
        para.insert_object(end, InlineObject::FieldEnd, &CharProps::default())
            .unwrap();
    }
    {
        let para = v
            .session
            .doc
            .para_mut(StoryRef::Body, &Path::top(2))
            .unwrap();
        para.insert_object(
            0,
            InlineObject::FieldStart {
                instr: "TOC \\c \"Figure\"".to_string(),
                locked: false,
                dirty: false,
            },
            &CharProps::default(),
        )
        .unwrap();
    }
    v.edit_header_footer(HeaderFooterKind::Header).unwrap();
    let header_story = v.session.sel.focus.story;
    {
        let path = v.session.sel.focus.path.clone();
        let para = v.session.doc.para_mut(header_story, &path).unwrap();
        // After text in header paragraph 0: coordinates
        // inside the body span's (path, offset) interval
        // if story is ignored.
        let at = para.len();
        para.insert_object(
            at,
            InlineObject::Field {
                instr: "INDEX".to_string(),
                result: "Frozen".to_string(),
                locked: true,
                dirty: false,
                code: false,
                form: String::new(),
            },
            &CharProps::default(),
        )
        .unwrap();
    }
    v.close_header_footer().unwrap();
    assert!(
        !v.figures_state().locked && !v.figures_state().unreachable,
        "locked header beside body range blocks nothing: {:?}",
        v.figures_state()
    );
    assert!(v.update_figures().unwrap(), "body range updates");
    assert!(body_text(&v).contains("Figure 1: The kiln\t1"));
    let header = v.session.doc.plain_text(header_story);
    assert!(header.contains("Frozen"), "header cache exact: {header:?}");
}
