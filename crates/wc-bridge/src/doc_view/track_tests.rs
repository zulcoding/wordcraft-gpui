//! Batch 22 tests: track changes accept/reject
//! (engine `review.trackChanges` / `review.changes` /
//! `review.accept*` / `review.reject*`) through the
//! bridge API the shell uses. A move-only Accept is
//! pure navigation; resolving nothing changes nothing,
//! redo included; the protected guard is the engine's.

use super::*;
use wordcraft_engine::doc::Document;

fn view(text: &str) -> DocumentView {
    let mut v = DocumentView::from_session(Session::new(Document::from_text(text)), "b22".into());
    v.nav("caret.docStart", false).unwrap();
    v
}

fn body_text(v: &DocumentView) -> String {
    v.session.doc.plain_text(StoryRef::Body)
}

fn kinds(v: &mut DocumentView) -> Vec<(TrackedChangeKind, String)> {
    v.tracked_changes()
        .into_iter()
        .map(|c| (c.kind, c.text))
        .collect()
}

#[test]
fn track_toggle_insert_delete_accept_reject_and_undo() {
    let mut v = view("Alpha beta gamma.");
    assert!(!v.track_changes_enabled());
    assert!(v.tracked_changes().is_empty());
    assert!(!v.navigate_change(true).unwrap(), "no changes: no jump");
    assert!(!v.dirty() && !v.can_undo(), "reading changes edits nothing");

    // Re-applying the current state is a no-op: no
    // checkpoint, no dirty flag, no revision bump.
    let content = v.content_revision();
    assert!(!v.set_track_changes(false).unwrap());
    assert_eq!(v.content_revision(), content, "toggle no-op bumps nothing");
    assert!(!v.dirty() && !v.can_undo());

    // A real toggle is a document edit: dirty and
    // undoable, and redo turns it back on.
    assert!(v.set_track_changes(true).unwrap());
    assert!(v.track_changes_enabled() && v.dirty() && v.can_undo());
    v.undo().unwrap();
    assert!(!v.track_changes_enabled(), "undo turns tracking back off");
    v.redo().unwrap();
    assert!(v.track_changes_enabled(), "redo turns tracking back on");

    // While tracking, an insertion and a deletion are
    // recorded, not applied silently: the deleted text
    // stays in the plain text until it is accepted.
    v.set_paragraph_selection_bytes(6, 6);
    v.insert_text("new ").unwrap();
    v.set_paragraph_selection_bytes(10, 14);
    v.delete_forward().unwrap();
    assert_eq!(
        kinds(&mut v),
        vec![
            (TrackedChangeKind::Insert, "new ".to_string()),
            (TrackedChangeKind::Delete, "beta".to_string()),
        ],
        "insert then delete, reading order"
    );
    assert!(
        body_text(&v).contains("Alpha new beta gamma."),
        "deleted text still present: {:?}",
        body_text(&v)
    );
    let changes = v.tracked_changes();
    assert!(
        changes.iter().all(|c| !c.author.is_empty()),
        "changes carry their author: {changes:?}"
    );

    // Next selects the insertion; Accept resolves it
    // and moves to the deletion; Reject restores beta.
    v.nav("caret.docStart", false).unwrap();
    let content = v.content_revision();
    assert!(v.navigate_change(true).unwrap());
    assert_eq!(v.paragraph_selection_bytes(), (6, 10), "insertion selected");
    assert_eq!(v.content_revision(), content, "navigation bumps nothing");
    assert_eq!(
        v.resolve_change(true, true).unwrap(),
        TrackedResolve::Resolved
    );
    assert_eq!(
        kinds(&mut v),
        vec![(TrackedChangeKind::Delete, "beta".to_string())],
        "insertion accepted, deletion remains"
    );
    assert_eq!(
        v.paragraph_selection_bytes(),
        (10, 14),
        "next change selected after accept"
    );
    assert_eq!(
        v.resolve_change(false, false).unwrap(),
        TrackedResolve::Resolved
    );
    assert!(v.tracked_changes().is_empty(), "deletion rejected");
    assert!(
        body_text(&v).contains("Alpha new beta gamma."),
        "beta restored: {:?}",
        body_text(&v)
    );

    // Undo brings both changes back; redo resolves
    // them again.
    for _ in 0..10 {
        if v.tracked_changes().len() == 2 {
            break;
        }
        v.undo().unwrap();
    }
    assert_eq!(v.tracked_changes().len(), 2, "undo restores the changes");
    for _ in 0..10 {
        if v.tracked_changes().is_empty() {
            break;
        }
        v.redo().unwrap();
    }
    assert!(v.tracked_changes().is_empty(), "redo resolves them again");
    assert!(body_text(&v).contains("Alpha new beta gamma."));
}

#[test]
fn accept_reject_no_change_move_only_and_all() {
    // Nothing to resolve: Accept, Reject, and both
    // Alls change nothing — content revision, dirty
    // flag, and the armed redo all survive.
    let mut v = view("Alpha beta.");
    v.nav("caret.docEnd", false).unwrap();
    v.insert_text(" More.").unwrap();
    v.undo().unwrap();
    assert!(v.can_redo(), "edit undone, redo armed");
    let content = v.content_revision();
    let dirty = v.dirty();
    for outcome in [
        v.resolve_change(true, true).unwrap(),
        v.resolve_change(false, true).unwrap(),
        v.resolve_all_changes(true).unwrap(),
        v.resolve_all_changes(false).unwrap(),
    ] {
        assert_eq!(outcome, TrackedResolve::NoChange);
    }
    assert_eq!(v.content_revision(), content, "no-change bumps nothing");
    assert_eq!(v.dirty(), dirty, "no-change dirties nothing");
    assert!(v.can_redo(), "no-change keeps redo");
    v.redo().unwrap();
    assert!(body_text(&v).contains("More."), "redo still applies");

    // Accept with no change at the caret only moves to
    // the next change, like Word — and the move is
    // pure: after a save it does not dirty, bump, or
    // eat the redo stack. Accepting again resolves.
    let dir = std::env::temp_dir().join(format!("wc-track22-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let mut v = view("Alpha beta gamma.");
    v.set_track_changes(true).unwrap();
    v.set_paragraph_selection_bytes(6, 6);
    v.insert_text("new ").unwrap();
    v.set_track_changes(false).unwrap();
    v.nav("caret.docEnd", false).unwrap();
    v.insert_text(" Tail.").unwrap();
    v.undo().unwrap();
    assert!(v.can_redo(), "untracked edit undone, redo armed");
    v.save_to(&dir.join("move.docx")).unwrap();
    assert!(!v.dirty(), "saved clean");
    v.nav("caret.docStart", false).unwrap();
    let content = v.content_revision();
    assert_eq!(
        v.resolve_change(true, true).unwrap(),
        TrackedResolve::MovedToChange,
        "no change at the caret: move only"
    );
    assert_eq!(v.paragraph_selection_bytes(), (6, 10), "change selected");
    assert_eq!(v.content_revision(), content, "move bumps nothing");
    assert!(!v.dirty(), "move does not dirty");
    assert!(v.can_redo(), "move keeps redo");
    assert_eq!(v.tracked_changes().len(), 1, "move resolved nothing");
    assert_eq!(
        v.resolve_change(true, true).unwrap(),
        TrackedResolve::Resolved,
        "second accept resolves the selected change"
    );
    assert!(v.tracked_changes().is_empty());

    // Accept All: insertion kept, deletion removed,
    // formatting kept — and tracking stays on, because
    // stopping it is a separate choice.
    let mut v = view("Alpha beta gamma.");
    v.set_track_changes(true).unwrap();
    v.set_paragraph_selection_bytes(6, 6);
    v.insert_text("new ").unwrap();
    v.set_paragraph_selection_bytes(10, 14);
    v.delete_forward().unwrap();
    v.set_paragraph_selection_bytes(0, 5);
    v.toggle_bold().unwrap();
    let changes = v.tracked_changes();
    assert_eq!(changes.len(), 3, "{changes:?}");
    let format = changes
        .iter()
        .find(|c| c.kind == TrackedChangeKind::Format)
        .expect("tracked formatting change");
    assert!(
        format
            .description
            .as_deref()
            .is_some_and(|d| d.contains("Bold")),
        "format description: {format:?}"
    );
    assert_eq!(
        v.resolve_all_changes(true).unwrap(),
        TrackedResolve::Resolved
    );
    assert!(v.tracked_changes().is_empty(), "all accepted");
    assert!(
        body_text(&v).contains("Alpha new  gamma."),
        "deletion accepted away: {:?}",
        body_text(&v)
    );
    v.set_paragraph_selection_bytes(0, 5);
    assert!(v.format_state().bold, "formatting accepted");
    assert!(v.track_changes_enabled(), "accept all keeps tracking on");
    assert_eq!(
        v.resolve_all_changes(true).unwrap(),
        TrackedResolve::NoChange,
        "accept all again resolves nothing"
    );

    // Reject All on the same shape restores the
    // original text and formatting.
    let mut v = view("Alpha beta gamma.");
    v.set_track_changes(true).unwrap();
    v.set_paragraph_selection_bytes(6, 6);
    v.insert_text("new ").unwrap();
    v.set_paragraph_selection_bytes(10, 14);
    v.delete_forward().unwrap();
    v.set_paragraph_selection_bytes(0, 5);
    v.toggle_bold().unwrap();
    assert_eq!(v.tracked_changes().len(), 3);
    assert_eq!(
        v.resolve_all_changes(false).unwrap(),
        TrackedResolve::Resolved
    );
    assert!(v.tracked_changes().is_empty(), "all rejected");
    assert!(
        body_text(&v).contains("Alpha beta gamma."),
        "original restored: {:?}",
        body_text(&v)
    );
    v.set_paragraph_selection_bytes(0, 5);
    assert!(!v.format_state().bold, "formatting rejected");

    std::fs::remove_dir_all(&dir).ok();
}

#[test]
fn track_round_trip_and_protected_honesty() {
    // Pending changes and the tracking setting itself
    // survive .docx save/reopen, and resolve there.
    let dir = std::env::temp_dir().join(format!("wc-track22-rt-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let mut v = view("Alpha beta gamma.");
    v.set_track_changes(true).unwrap();
    v.set_paragraph_selection_bytes(6, 6);
    v.insert_text("new ").unwrap();
    v.set_paragraph_selection_bytes(10, 14);
    v.delete_forward().unwrap();
    let target = dir.join("tracked.docx");
    v.save_to(&target).unwrap();
    let mut reopened = DocumentView::open_path(&target).unwrap();
    assert!(reopened.track_changes_enabled(), "tracking setting saved");
    assert_eq!(
        kinds(&mut reopened),
        vec![
            (TrackedChangeKind::Insert, "new ".to_string()),
            (TrackedChangeKind::Delete, "beta".to_string()),
        ],
        "pending changes round-trip"
    );
    assert_eq!(
        reopened.resolve_all_changes(true).unwrap(),
        TrackedResolve::Resolved
    );
    assert!(body_text(&reopened).contains("Alpha new  gamma."));
    let target = dir.join("accepted.docx");
    reopened.save_to(&target).unwrap();
    let mut again = DocumentView::open_path(&target).unwrap();
    assert!(
        again.tracked_changes().is_empty(),
        "accepted stays accepted"
    );

    // Protected for tracked changes: Accept/Reject and
    // turning tracking off refuse through the engine
    // guard and change nothing; typing is still
    // recorded as a tracked insertion.
    let mut v = view("Alpha beta gamma.");
    v.set_track_changes(true).unwrap();
    v.set_paragraph_selection_bytes(6, 6);
    v.insert_text("new ").unwrap();
    v.session.doc.settings.protection = Some("trackedChanges".into());
    v.set_paragraph_selection_bytes(6, 10);
    let content = v.content_revision();
    assert!(v.set_track_changes(false).is_err(), "tracking stays on");
    assert!(v.resolve_change(true, true).is_err(), "accept refused");
    assert!(v.resolve_change(false, true).is_err(), "reject refused");
    assert!(v.resolve_all_changes(true).is_err(), "accept all refused");
    assert_eq!(v.content_revision(), content, "refusals bump nothing");
    assert!(v.track_changes_enabled());
    assert_eq!(v.tracked_changes().len(), 1, "change still pending");
    v.nav("caret.docEnd", false).unwrap();
    v.insert_text(" Tail.").unwrap();
    assert_eq!(
        v.tracked_changes().len(),
        2,
        "typing under tracked-changes protection is recorded"
    );

    // Read-only: turning tracking on and accepting
    // both refuse and record nothing.
    let mut doc = Document::from_text("Protected.");
    doc.settings.protection = Some("readOnly".into());
    let mut v = DocumentView::from_session(Session::new(doc), "b22".into());
    v.nav("caret.docStart", false).unwrap();
    let content = v.content_revision();
    assert!(v.set_track_changes(true).is_err());
    assert!(v.resolve_all_changes(true).is_err());
    assert_eq!(v.content_revision(), content, "refusals bump nothing");
    assert!(!v.track_changes_enabled());
    assert!(!v.dirty() && !v.can_undo(), "refusals record nothing");

    std::fs::remove_dir_all(&dir).ok();
}
