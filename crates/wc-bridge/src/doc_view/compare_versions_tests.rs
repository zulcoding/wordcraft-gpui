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
    let before = v.document_versions().unwrap();
    let outcome = v.save_document_version("v51").unwrap();
    assert!(outcome.evicted_oldest);
    assert_eq!(outcome.versions.len(), 50);
    assert_eq!(outcome.versions[0].label, "v2", "v1 was dropped");
    assert_eq!(outcome.versions[49].label, "v51");
    assert_eq!(outcome.versions[49].index, 49);
    // Survivors keep their stable ids across the
    // eviction's index shift; the new snapshot's
    // id is fresh, never the evicted one's.
    for (shifted, old) in outcome.versions[..49].iter().zip(&before[1..]) {
        assert_eq!(shifted.id, old.id, "{}", old.label);
        assert_eq!(shifted.index + 1, old.index);
        assert_eq!(shifted.generation, old.generation);
    }
    assert_ne!(outcome.versions[49].id, before[0].id);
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

/// Stamp every snapshot with one date, as the
/// engine's whole-second clock does for snapshots
/// saved under one label inside one second: the
/// rows become twins on index-shifting fields,
/// and only the bridge's stable id tells them
/// apart. Re-reading after the stamp re-syncs
/// the bridge, so the rows a test then captures
/// are the shown list.
fn stamp_one_second(v: &mut DocumentView) -> Vec<DocumentVersion> {
    for row in &mut v.session.versions {
        row.1 = "2026-12-17T10:00:00Z".into();
    }
    v.document_versions().unwrap()
}

fn set_body(v: &mut DocumentView, text: &str) {
    v.session.doc = wordcraft_engine::doc::Document::from_text(text);
}

#[test]
fn duplicate_label_same_second_snapshots_restore_by_id() {
    let mut v = view("snap-1");
    v.save_document_version("dup").unwrap();
    set_body(&mut v, "snap-2");
    v.save_document_version("dup").unwrap();
    let rows = stamp_one_second(&mut v);
    assert_eq!(rows[0].label, rows[1].label);
    assert_eq!(rows[0].date, rows[1].date);
    assert_ne!(rows[0].id, rows[1].id, "twins still carry distinct ids");
    assert_eq!(rows[0].generation, rows[1].generation);
    // Each twin restores its own snapshot, not the
    // first row that matches on label and date.
    v.restore_document_version(&rows[1]).unwrap();
    assert_eq!(body_text(&v).trim(), "snap-2");
    v.restore_document_version(&rows[0]).unwrap();
    assert_eq!(body_text(&v).trim(), "snap-1");
}

#[test]
fn eviction_twin_at_stale_index_refuses_restore() {
    let mut v = view("snap-0");
    for n in 1..=50 {
        set_body(&mut v, &format!("snap-{n}"));
        v.save_document_version("dup").unwrap();
    }
    let shown = stamp_one_second(&mut v);
    let stale = shown[0].clone();
    let second = shown[1].clone();
    // The fifty-first save evicts the shown first
    // row; its same-label, same-second twin slides
    // into index 0.
    set_body(&mut v, "snap-51");
    let current = v.save_document_version("dup").unwrap().versions;
    assert_eq!(current.len(), 50);
    assert_eq!(current[0].index, stale.index);
    assert_eq!(current[0].label, stale.label);
    assert_eq!(current[0].date, stale.date);
    assert_eq!(current[0].id, second.id, "the twin kept its own id");
    assert_ne!(current[0].id, stale.id);
    // Restoring the stale row refuses and mutates
    // nothing — under index+label+date alone it
    // would have restored snap-2 while claiming
    // the clicked snap-1.
    let revision = v.content_revision();
    let err = v.restore_document_version(&stale).unwrap_err();
    assert!(err.contains("reload"), "{err}");
    assert_eq!(body_text(&v).trim(), "snap-51");
    assert_eq!(v.content_revision(), revision);
    // The row as now shown restores the snapshot
    // it actually names.
    v.restore_document_version(&current[0]).unwrap();
    assert_eq!(body_text(&v).trim(), "snap-2");
}

#[test]
fn cleared_list_generation_refuses_the_old_row() {
    let mut v = view("snap-1");
    v.save_document_version("dup").unwrap();
    let old = stamp_one_second(&mut v)[0].clone();
    // A new-document compare clears the snapshots;
    // a fresh snapshot under the same label and
    // second then stands at the old row's index.
    v.compare_with_text("Other words entirely.", &CompareSettings::default())
        .unwrap();
    assert!(v.document_versions().unwrap().is_empty());
    set_body(&mut v, "snap-2");
    v.save_document_version("dup").unwrap();
    let rows = stamp_one_second(&mut v);
    assert_eq!(rows[0].index, old.index);
    assert_eq!(rows[0].label, old.label);
    assert_eq!(rows[0].date, old.date);
    assert_ne!(rows[0].id, old.id);
    assert_ne!(rows[0].generation, old.generation);
    let err = v.restore_document_version(&old).unwrap_err();
    assert!(err.contains("reload"), "{err}");
    assert_eq!(body_text(&v).trim(), "snap-2", "refusal mutates nothing");
    v.restore_document_version(&rows[0]).unwrap();
    assert_eq!(body_text(&v).trim(), "snap-2");
}

#[test]
fn raw_versions_save_outside_the_typed_api_stales_shown_rows() {
    let mut v = view("snap-1");
    v.save_document_version("dup").unwrap();
    set_body(&mut v, "snap-2");
    v.save_document_version("dup").unwrap();
    let shown = stamp_one_second(&mut v);
    // A save the bridge did not watch (the raw
    // command route) shifts nothing here, but the
    // bridge cannot prove that from label+date
    // twins after the fact, so shown rows stand
    // stale until reloaded — never a guess.
    set_body(&mut v, "snap-3");
    v.run("file.versions", serde_json::json!({ "save": "dup" }))
        .unwrap();
    let err = v.restore_document_version(&shown[0]).unwrap_err();
    assert!(err.contains("reload"), "{err}");
    assert_eq!(body_text(&v).trim(), "snap-3");
    let reloaded = v.document_versions().unwrap();
    assert_ne!(reloaded[0].generation, shown[0].generation);
    v.restore_document_version(&reloaded[0]).unwrap();
    assert_eq!(body_text(&v).trim(), "snap-1");
}
