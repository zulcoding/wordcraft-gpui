//! Batch 36 tests: compare / versions (engine
//! `file.versions` + `review.compare`) through the
//! bridge API the shell uses. Session snapshots
//! (save/list/restore, the fifty cap, stale-row
//! and protected refusals, undo) and comparison
//! (tracked changes, honoured-settings honesty,
//! untitled-vs-original identity, file refusals)
//! are all pinned here.

use super::*;

fn view(text: &str) -> DocumentView {
    let mut v = DocumentView::from_session(
        Session::new(wordcraft_engine::doc::Document::from_text(text)),
        "b36".into(),
    );
    v.nav("caret.docStart", false).unwrap();
    v
}

fn body_text(v: &DocumentView) -> String {
    v.session.doc.plain_text(StoryRef::Body)
}

fn temp_dir(tag: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!(
        "wc-bridge-compare-versions-{tag}-{}",
        std::process::id()
    ));
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

#[test]
fn save_and_list_versions_without_mutating() {
    let mut v = view("First draft.");
    assert!(v.document_versions().unwrap().is_empty());
    let revision = v.content_revision();
    let outcome = v.save_document_version("  Before review  ").unwrap();
    assert!(!outcome.evicted_oldest);
    assert_eq!(outcome.versions.len(), 1);
    assert_eq!(outcome.versions[0].index, 0);
    assert_eq!(
        outcome.versions[0].label, "Before review",
        "label is trimmed"
    );
    assert!(!outcome.versions[0].date.is_empty());
    // A snapshot is not an edit.
    assert_eq!(v.content_revision(), revision);
    assert!(!v.dirty());
    assert!(!v.can_undo());
    assert_eq!(v.document_versions().unwrap(), outcome.versions);
    // An empty label refuses and saves nothing.
    assert!(v.save_document_version("   ").is_err());
    assert_eq!(v.document_versions().unwrap().len(), 1);
}

#[test]
fn restore_version_is_undoable_and_keeps_the_list() {
    let mut v = view("Original text.");
    v.save_document_version("v1").unwrap();
    v.nav("caret.docEnd", false).unwrap();
    v.insert_text(" Edited.").unwrap();
    assert!(body_text(&v).contains("Edited."));
    let row = v.document_versions().unwrap()[0].clone();
    let revision = v.content_revision();
    let versions = v.restore_document_version(&row).unwrap();
    assert_eq!(versions.len(), 1, "the list stands after a restore");
    assert_eq!(body_text(&v).trim(), "Original text.");
    assert!(v.dirty(), "a restore is an unsaved edit");
    assert!(
        v.content_revision() > revision,
        "the pure command still moves the content revision"
    );
    // Undo returns to the edited document; redo
    // restores the snapshot again.
    v.undo().unwrap();
    assert!(body_text(&v).contains("Edited."));
    v.redo().unwrap();
    assert_eq!(body_text(&v).trim(), "Original text.");
    assert_eq!(v.document_versions().unwrap().len(), 1);
}

#[test]
fn restore_refuses_a_stale_row() {
    let mut v = view("Keep me.");
    v.save_document_version("real").unwrap();
    let mut stale = v.document_versions().unwrap()[0].clone();
    stale.label = "not the shown row".into();
    let revision = v.content_revision();
    let err = v.restore_document_version(&stale).unwrap_err();
    assert!(err.contains("reload"), "{err}");
    assert_eq!(body_text(&v).trim(), "Keep me.");
    assert_eq!(v.content_revision(), revision);
    stale.index = 9;
    assert!(v.restore_document_version(&stale).is_err());
    assert_eq!(body_text(&v).trim(), "Keep me.");
}

#[test]
fn fifty_first_version_drops_the_oldest_and_says_so() {
    let mut v = view("Cap.");
    for n in 1..=50 {
        let outcome = v.save_document_version(&format!("v{n}")).unwrap();
        assert!(!outcome.evicted_oldest, "v{n} fits");
    }
    let outcome = v.save_document_version("v51").unwrap();
    assert!(outcome.evicted_oldest);
    assert_eq!(outcome.versions.len(), 50);
    assert_eq!(outcome.versions[0].label, "v2", "v1 was dropped");
    assert_eq!(outcome.versions[49].label, "v51");
    assert_eq!(outcome.versions[49].index, 49);
}

#[test]
fn protected_document_refuses_restore_but_keeps_snapshot() {
    let mut v = view("Locked text.");
    v.save_document_version("before lock").unwrap();
    v.nav("caret.docEnd", false).unwrap();
    v.insert_text(" More.").unwrap();
    v.session.doc.settings.protection = Some("readOnly".into());
    let row = v.document_versions().unwrap()[0].clone();
    let err = v.restore_document_version(&row).unwrap_err();
    assert!(err.contains("stop protection"), "{err}");
    assert!(body_text(&v).contains("More."), "refusal mutates nothing");
    assert_eq!(v.document_versions().unwrap().len(), 1);
    // Saving a snapshot only reads the document, so
    // protection does not refuse it.
    assert!(v.save_document_version("while locked").is_ok());
    v.session.doc.settings.protection = None;
    v.restore_document_version(&row).unwrap();
    assert_eq!(body_text(&v).trim(), "Locked text.");
}

#[test]
fn compare_text_marks_tracked_changes_in_a_new_document() {
    let mut v = view("The quick brown fox.");
    v.save_document_version("before compare").unwrap();
    let settings = CompareSettings {
        author: "Reviewer".into(),
        ..CompareSettings::default()
    };
    let outcome = v
        .compare_with_text("The quick red fox jumps.", &settings)
        .unwrap();
    assert!(outcome.changes > 0, "{outcome:?}");
    assert_eq!(outcome.author, "Reviewer");
    assert!(outcome.not_honoured.is_empty(), "{outcome:?}");
    assert_eq!(outcome.character_fallback, 0);
    assert!(outcome.untitled);
    assert_eq!(v.name, "Comparison");
    assert!(v.path().is_none());
    assert!(v.dirty());
    let changes = v.tracked_changes();
    assert!(!changes.is_empty(), "differences stand as tracked changes");
    assert!(changes.iter().all(|change| change.author == "Reviewer"));
    // The snapshots belonged to the original
    // document; the new result starts with none.
    assert!(v.document_versions().unwrap().is_empty());
    // Undo restores the original content but the
    // document stays untitled — Save As names it.
    v.undo().unwrap();
    assert_eq!(body_text(&v).trim(), "The quick brown fox.");
    assert!(v.path().is_none());
    assert_eq!(v.name, "Comparison");
}

#[test]
fn compare_identical_text_reports_zero_changes() {
    let mut v = view("Same words here.");
    let outcome = v
        .compare_with_text("Same words here.", &CompareSettings::default())
        .unwrap();
    assert_eq!(outcome.changes, 0);
    assert_eq!(outcome.author, v.author(), "blank author is the session's");
    assert!(v.tracked_changes().is_empty());
}

#[test]
fn case_and_white_space_settings_are_honoured() {
    let settings = CompareSettings {
        case_changes: false,
        white_space: false,
        show_in: CompareShowIn::Original,
        ..CompareSettings::default()
    };
    let mut v = view("Hello world.");
    let outcome = v.compare_with_text("hello  world.", &settings).unwrap();
    assert_eq!(outcome.changes, 0, "case/space-only differences ignored");
    assert!(!outcome.untitled);

    let mut v = view("Hello world.");
    let outcome = v
        .compare_with_text("hello  world.", &CompareSettings::default())
        .unwrap();
    assert!(outcome.changes > 0, "the defaults count them");
}

#[test]
fn character_level_fallback_is_reported_not_hidden() {
    let original = "a".repeat(2100);
    let mut revised = "a".repeat(2099);
    revised.push('b');
    let mut v = view(&original);
    let settings = CompareSettings {
        character_level: true,
        ..CompareSettings::default()
    };
    let outcome = v.compare_with_text(&revised, &settings).unwrap();
    assert_eq!(outcome.character_fallback, 1);
    assert!(
        outcome.not_honoured.iter().any(|item| item == "level"),
        "{outcome:?}"
    );
}

#[test]
fn compare_with_file_original_keeps_path_and_versions() {
    let dir = temp_dir("original");
    let original = dir.join("original.docx");
    let revised = dir.join("revised.md");
    std::fs::write(&revised, "The quick red fox.\n").unwrap();
    let mut v = view("The quick brown fox.");
    v.save_to(&original).unwrap();
    v.save_document_version("kept").unwrap();
    let settings = CompareSettings {
        show_in: CompareShowIn::Original,
        ..CompareSettings::default()
    };
    let outcome = v.compare_with_path(&revised, &settings).unwrap();
    assert!(outcome.changes > 0);
    assert!(!outcome.untitled);
    assert_eq!(v.path(), Some(original.as_path()));
    assert_eq!(v.name, "original.docx");
    assert!(v.dirty(), "the result stands unsaved in this document");
    assert_eq!(v.document_versions().unwrap().len(), 1);
    assert!(!v.tracked_changes().is_empty());
}

#[test]
fn compare_new_document_never_overwrites_the_original_file() {
    let dir = temp_dir("new");
    let original = dir.join("original.docx");
    let revised = dir.join("revised.md");
    std::fs::write(&revised, "Changed words entirely.\n").unwrap();
    let mut v = view("Original words stand.");
    v.save_to(&original).unwrap();
    let bytes_before = std::fs::read(&original).unwrap();
    let outcome = v
        .compare_with_path(&revised, &CompareSettings::default())
        .unwrap();
    assert!(outcome.untitled);
    assert!(v.path().is_none(), "Ctrl+S cannot aim at the original");
    assert!(v.save().is_err(), "no file yet — Save As names it");
    assert_eq!(
        std::fs::read(&original).unwrap(),
        bytes_before,
        "the original file is untouched"
    );
}

#[test]
fn compare_refuses_unsupported_and_missing_files_without_mutating() {
    let dir = temp_dir("refuse");
    let mut v = view("Stand still.");
    v.save_document_version("kept").unwrap();
    let revision = v.content_revision();
    for name in ["revised.pdf", "revised.txt", "missing.docx"] {
        let err = v
            .compare_with_path(&dir.join(name), &CompareSettings::default())
            .unwrap_err();
        assert!(!err.is_empty(), "{name}");
        assert_eq!(body_text(&v).trim(), "Stand still.", "{name}");
        assert_eq!(v.content_revision(), revision, "{name}");
        assert_eq!(v.document_versions().unwrap().len(), 1, "{name}");
        assert!(v.tracked_changes().is_empty(), "{name}");
    }
}

#[test]
fn formatting_setting_decides_formatting_only_differences() {
    let dir = temp_dir("formatting");
    let revised = dir.join("revised.docx");
    let mut revised_view = view("Same words.");
    revised_view.set_paragraph_selection_bytes(0, "Same words.".len());
    revised_view.toggle_bold().unwrap();
    revised_view.save_to(&revised).unwrap();

    let mut v = view("Same words.");
    let outcome = v
        .compare_with_path(&revised, &CompareSettings::default())
        .unwrap();
    assert!(outcome.changes > 0, "bold counts by default: {outcome:?}");

    let mut v = view("Same words.");
    let settings = CompareSettings {
        formatting: false,
        ..CompareSettings::default()
    };
    let outcome = v.compare_with_path(&revised, &settings).unwrap();
    assert_eq!(outcome.changes, 0, "formatting ignored when off");
}

#[test]
fn footnotes_setting_decides_note_differences() {
    // Same body and footnote marker on both sides;
    // only the note text differs, so the toggle is
    // the whole difference. (A revised side with no
    // marker at all still differs in the body.)
    let make = |note: &str| {
        let mut v = view("Body text.");
        v.nav("caret.docEnd", false).unwrap();
        v.insert_note(NoteKind::Footnote).unwrap();
        v.insert_text(note).unwrap();
        assert!(v.return_to_body());
        v
    };
    let dir = temp_dir("footnotes");
    let revised = dir.join("revised.docx");
    make("revised note words").save_to(&revised).unwrap();

    let mut v = make("original note words");
    let outcome = v
        .compare_with_path(&revised, &CompareSettings::default())
        .unwrap();
    assert!(
        outcome.changes > 0,
        "the note difference counts: {outcome:?}"
    );

    let mut v = make("original note words");
    let settings = CompareSettings {
        footnotes: false,
        ..CompareSettings::default()
    };
    let outcome = v.compare_with_path(&revised, &settings).unwrap();
    assert_eq!(outcome.changes, 0, "note text ignored when off");
}
