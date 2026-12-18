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

/// Two style revisions by two authors, both collapsed
/// at the document start (Dot PR #39 P2).
fn two_style_revisions() -> DocumentView {
    let mut v = view("Alpha beta gamma.");
    v.set_track_changes(true).unwrap();
    v.session.author = "Ana".into();
    v.run(
        "styles.modify",
        serde_json::json!({ "style": "Heading1", "chr": { "bold": true } }),
    )
    .unwrap();
    v.session.author = "Bo".into();
    v.run(
        "styles.modify",
        serde_json::json!({ "style": "Heading2", "chr": { "italic": true } }),
    )
    .unwrap();
    v.nav("caret.docStart", false).unwrap();
    v
}

fn authors(v: &mut DocumentView) -> Vec<String> {
    v.tracked_changes().into_iter().map(|c| c.author).collect()
}

#[test]
fn style_revisions_at_doc_start_target_identity_and_accept_sequence() {
    // Both revisions anchor collapsed at the document
    // start: the selection cannot tell them apart, so
    // navigation must advance the targeted identity —
    // and say so — instead of reporting no move.
    let mut v = two_style_revisions();
    assert_eq!(authors(&mut v), ["Ana", "Bo"]);
    let changes = v.tracked_changes();
    assert!(
        changes.iter().all(|c| c.start == c.end),
        "style revisions are collapsed-anchor: {changes:?}"
    );
    assert_eq!(changes[0].start, changes[1].start, "same anchor");
    assert_eq!(v.paragraph_selection_bytes(), (0, 0), "caret at doc start");
    assert_eq!(v.tracked_change_target(), None, "plain caret targets none");

    let content = v.content_revision();
    assert!(v.navigate_change(true).unwrap(), "next targets Ana");
    assert_eq!(v.tracked_change_target(), Some(0));
    assert_eq!(
        v.paragraph_selection_bytes(),
        (0, 0),
        "selection cannot move"
    );
    assert!(v.navigate_change(true).unwrap(), "next advances to Bo");
    assert_eq!(v.tracked_change_target(), Some(1));
    assert!(v.navigate_change(true).unwrap(), "next wraps to Ana");
    assert_eq!(v.tracked_change_target(), Some(0));
    assert!(v.navigate_change(false).unwrap(), "previous wraps to Bo");
    assert_eq!(v.tracked_change_target(), Some(1));
    assert!(v.navigate_change(false).unwrap(), "previous back to Ana");
    assert_eq!(v.tracked_change_target(), Some(0));
    assert_eq!(v.content_revision(), content, "navigation bumps nothing");
    assert_eq!(
        authors(&mut v),
        ["Ana", "Bo"],
        "navigation resolves nothing"
    );

    // Accept resolves the targeted revision alone and
    // moves the target to the one left.
    assert_eq!(
        v.resolve_change(true, true).unwrap(),
        TrackedResolve::Resolved
    );
    assert_eq!(authors(&mut v), ["Bo"], "only Ana accepted");
    assert_eq!(
        v.session.doc.styles.get("Heading1").unwrap().chr.bold,
        Some(true),
        "Ana's style kept"
    );
    assert_eq!(v.tracked_change_target(), Some(0), "Bo is now targeted");
    assert_eq!(
        v.resolve_change(true, true).unwrap(),
        TrackedResolve::Resolved
    );
    assert!(v.tracked_changes().is_empty(), "Bo accepted");
    assert_eq!(
        v.session.doc.styles.get("Heading2").unwrap().chr.italic,
        Some(true),
        "Bo's style kept"
    );
    assert_eq!(v.tracked_change_target(), None);

    // Accept from a plain caret at the document start
    // is a move onto the first revision — reported as
    // a move, pure, and targeting Ana — not a
    // no-change that silently arms her revision for
    // the next click. The sequence is then move, Ana,
    // Bo: three clicks, each doing what it says.
    let dir = std::env::temp_dir().join(format!("wc-track22-style-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let mut v = two_style_revisions();
    v.save_to(&dir.join("styles.docx")).unwrap();
    assert!(!v.dirty(), "saved clean");
    let content = v.content_revision();
    assert_eq!(
        v.resolve_change(true, true).unwrap(),
        TrackedResolve::MovedToChange,
        "accept at doc start moves onto Ana"
    );
    assert_eq!(v.tracked_change_target(), Some(0), "Ana targeted");
    assert_eq!(authors(&mut v), ["Ana", "Bo"], "move resolved nothing");
    assert_eq!(v.content_revision(), content, "move bumps nothing");
    assert!(!v.dirty(), "move does not dirty");
    assert_eq!(
        v.resolve_change(true, true).unwrap(),
        TrackedResolve::Resolved,
        "second accept resolves Ana, not Bo"
    );
    assert_eq!(authors(&mut v), ["Bo"]);
    assert_eq!(v.tracked_change_target(), Some(0), "Bo targeted next");
    assert_eq!(
        v.resolve_change(false, true).unwrap(),
        TrackedResolve::Resolved,
        "reject resolves Bo alone"
    );
    assert!(v.tracked_changes().is_empty());
    assert_eq!(
        v.session.doc.styles.get("Heading2").unwrap().chr.italic,
        None,
        "Bo's style rejected away"
    );
    assert_eq!(
        v.session.doc.styles.get("Heading1").unwrap().chr.bold,
        Some(true),
        "Ana's accepted style stands"
    );

    // Moving away and back to the document start ends
    // the target: Accept there moves onto Ana again
    // instead of resolving whichever revision was
    // targeted before the move.
    let mut v = two_style_revisions();
    assert!(v.navigate_change(true).unwrap());
    assert!(v.navigate_change(true).unwrap());
    assert_eq!(v.tracked_change_target(), Some(1), "Bo targeted");
    v.nav("caret.docEnd", false).unwrap();
    assert_eq!(v.tracked_change_target(), None, "moving away forgets");
    v.nav("caret.docStart", false).unwrap();
    assert_eq!(v.tracked_change_target(), None, "plain caret again");
    assert_eq!(
        v.resolve_change(true, true).unwrap(),
        TrackedResolve::MovedToChange
    );
    assert_eq!(v.tracked_change_target(), Some(0), "move lands on Ana");
    assert_eq!(authors(&mut v), ["Ana", "Bo"]);

    // One style revision: Next targets it, Next again
    // honestly reports already there.
    let mut v = view("Alpha beta.");
    v.set_track_changes(true).unwrap();
    v.session.author = "Ana".into();
    v.run(
        "styles.modify",
        serde_json::json!({ "style": "Heading1", "chr": { "bold": true } }),
    )
    .unwrap();
    v.nav("caret.docStart", false).unwrap();
    assert!(
        v.navigate_change(true).unwrap(),
        "next targets the revision"
    );
    assert_eq!(v.tracked_change_target(), Some(0));
    assert!(
        !v.navigate_change(true).unwrap(),
        "already at the only change"
    );
    assert_eq!(v.tracked_change_target(), Some(0), "still targeted");
    assert_eq!(
        v.resolve_change(true, true).unwrap(),
        TrackedResolve::Resolved
    );
    assert!(v.tracked_changes().is_empty());

    std::fs::remove_dir_all(&dir).ok();
}

#[test]
fn no_change_and_next_false_collapse_preserve_exact_state() {
    // Dot PR #39 r2 P2: the engine collapses a ranged
    // selection to its start even when it resolves
    // nothing. That collapse is not navigation, and a
    // NoChange outcome must preserve the exact state —
    // backward selection, content revision, dirty flag,
    // and undo/redo stacks — so a panel pinned to the
    // selection stays current for the next click.
    fn state(v: &DocumentView) -> ((usize, usize), u64, bool, bool, bool) {
        (
            v.paragraph_selection_bytes(),
            v.content_revision(),
            v.dirty(),
            v.can_undo(),
            v.can_redo(),
        )
    }

    // No changes at all, backward selection, redo armed:
    // every Accept/Reject/All flavour is an exact no-op,
    // repeatedly, and redo still applies afterwards.
    let mut v = view("Alpha beta gamma.");
    v.nav("caret.docEnd", false).unwrap();
    v.insert_text(" More.").unwrap();
    v.undo().unwrap();
    v.set_paragraph_selection_bytes(16, 6);
    let before = state(&v);
    assert!(before.4, "redo armed: {before:?}");
    for outcome in [
        v.resolve_change(true, true).unwrap(),
        v.resolve_change(true, false).unwrap(),
        v.resolve_change(false, true).unwrap(),
        v.resolve_change(false, false).unwrap(),
        v.resolve_all_changes(true).unwrap(),
        v.resolve_all_changes(false).unwrap(),
    ] {
        assert_eq!(outcome, TrackedResolve::NoChange);
        assert_eq!(state(&v), before, "no-change preserves exact state");
    }
    v.redo().unwrap();
    assert!(body_text(&v).contains("More."), "redo still applies");

    // Saved clean with an undo step standing: NoChange
    // neither dirties nor eats the undo.
    let dir = std::env::temp_dir().join(format!("wc-track22-r2-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let mut v = view("Alpha beta gamma.");
    v.nav("caret.docEnd", false).unwrap();
    v.insert_text(" More.").unwrap();
    v.save_to(&dir.join("clean.docx")).unwrap();
    v.set_paragraph_selection_bytes(16, 6);
    let before = state(&v);
    assert!(!before.2 && before.3, "clean, undo standing: {before:?}");
    assert_eq!(
        v.resolve_change(true, true).unwrap(),
        TrackedResolve::NoChange
    );
    assert_eq!(state(&v), before, "clean no-change preserves exact state");
    v.undo().unwrap();
    assert!(!body_text(&v).contains("More."), "undo still applies");

    // A change exists elsewhere, but a ranged selection
    // with no change inside it and next=false only
    // collapses in the engine — that is NoChange with
    // the selection (backward or forward) intact, never
    // a claimed move. The same selection with next=true
    // genuinely navigates onto the change, purely.
    let mut v = view("Alpha beta gamma.");
    v.set_track_changes(true).unwrap();
    v.set_paragraph_selection_bytes(6, 6);
    v.insert_text("new ").unwrap();
    v.set_track_changes(false).unwrap();
    v.nav("caret.docEnd", false).unwrap();
    v.insert_text(" Tail.").unwrap();
    v.undo().unwrap();
    v.save_to(&dir.join("ranged.docx")).unwrap();
    for sel in [(5, 0), (0, 5), (16, 11)] {
        v.set_paragraph_selection_bytes(sel.0, sel.1);
        let before = state(&v);
        assert!(!before.2 && before.4, "clean, redo armed: {before:?}");
        for outcome in [
            v.resolve_change(true, false).unwrap(),
            v.resolve_change(false, false).unwrap(),
        ] {
            assert_eq!(
                outcome,
                TrackedResolve::NoChange,
                "next=false collapse from {sel:?} is not navigation"
            );
            assert_eq!(state(&v), before, "collapse preserves exact state");
            assert_eq!(v.tracked_changes().len(), 1, "nothing resolved");
            assert_eq!(v.tracked_change_target(), None, "nothing targeted");
        }
    }
    v.set_paragraph_selection_bytes(5, 0);
    let content = v.content_revision();
    assert_eq!(
        v.resolve_change(true, true).unwrap(),
        TrackedResolve::MovedToChange,
        "next=true from a ranged selection navigates"
    );
    assert_eq!(v.paragraph_selection_bytes(), (6, 10), "change selected");
    assert_eq!(v.content_revision(), content, "move bumps nothing");
    assert!(!v.dirty() && v.can_redo(), "move stays pure");

    // next=false only suppresses the move after a
    // resolution: a caret with no change around it
    // still moves onto the next change (Word/engine),
    // the following Accept resolves it and stays put
    // instead of selecting the change after, and a
    // style revision at a plain caret is armed in
    // place then resolved alone, targeting nothing next.
    let mut v = view("Alpha beta gamma.");
    v.set_track_changes(true).unwrap();
    v.set_paragraph_selection_bytes(6, 6);
    v.insert_text("new ").unwrap();
    v.set_paragraph_selection_bytes(14, 14);
    v.insert_text("fresh ").unwrap();
    v.set_track_changes(false).unwrap();
    assert_eq!(v.tracked_changes().len(), 2);
    v.nav("caret.docStart", false).unwrap();
    assert_eq!(
        v.resolve_change(true, false).unwrap(),
        TrackedResolve::MovedToChange,
        "caret next=false still moves onto the change"
    );
    assert_eq!(v.paragraph_selection_bytes(), (6, 10));
    assert_eq!(
        v.resolve_change(true, false).unwrap(),
        TrackedResolve::Resolved
    );
    assert_eq!(
        v.paragraph_selection_bytes(),
        (6, 6),
        "next=false stays put after resolving"
    );
    assert_eq!(v.tracked_changes().len(), 1, "second change not selected");

    let mut v = two_style_revisions();
    assert_eq!(
        v.resolve_change(true, false).unwrap(),
        TrackedResolve::MovedToChange,
        "plain caret next=false arms the first revision"
    );
    assert_eq!(v.tracked_change_target(), Some(0), "Ana targeted");
    assert_eq!(
        v.resolve_change(true, false).unwrap(),
        TrackedResolve::Resolved
    );
    assert_eq!(authors(&mut v), ["Bo"], "only Ana resolved");
    assert_eq!(
        v.tracked_change_target(),
        None,
        "next=false targets nothing after resolving"
    );

    std::fs::remove_dir_all(&dir).ok();
}

#[test]
fn accept_all_header_and_note_revisions_with_clean_body() {
    // P3 (Dot PR #39): revisions only in a header and a
    // footnote, body clean. The body-anchored change
    // list is empty, but Accept All must still resolve
    // those stories and report Resolved — never a
    // NoChange that leaves header/note markup pending
    // while claiming nothing was there. Reject All
    // after an undo restores them the same way.
    use wordcraft_engine::doc::{PartKind, Path};

    fn part_text(v: &DocumentView, kind: PartKind) -> String {
        let (id, _) = v
            .session
            .doc
            .parts
            .iter()
            .find(|(_, part)| part.kind == kind)
            .expect("part exists");
        v.session.doc.plain_text(StoryRef::Part(*id))
    }

    let dir = std::env::temp_dir().join(format!("wc-track23-p3-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let mut v = view("Alpha beta gamma.");
    // Header and footnote first, untracked, so the body
    // (note mark included) carries no revision at all.
    v.edit_header_footer(HeaderFooterKind::Header).unwrap();
    v.insert_text("Header draft").unwrap();
    v.close_header_footer().unwrap();
    v.nav("caret.docEnd", false).unwrap();
    v.insert_note(NoteKind::Footnote).unwrap();
    v.insert_text("Note draft.").unwrap();
    assert!(v.return_to_body());

    // Tracked edits in the header and the note only:
    // an insertion and a deletion in each.
    v.set_track_changes(true).unwrap();
    v.edit_header_footer(HeaderFooterKind::Header).unwrap();
    v.set_paragraph_selection_bytes(0, 0);
    v.insert_text("Final ").unwrap();
    v.set_paragraph_selection_bytes(13, 18);
    assert_eq!(v.selected_text(), "draft");
    v.delete_forward().unwrap();
    v.close_header_footer().unwrap();
    let note_id = *v
        .session
        .doc
        .parts
        .iter()
        .find(|(_, part)| part.kind == PartKind::Footnote)
        .map(|(id, _)| id)
        .expect("footnote part");
    v.session.sel = Selection::caret(Pos {
        story: StoryRef::Part(note_id),
        path: Path::top(0),
        off: 0,
    });
    v.insert_text("Final ").unwrap();
    // The note paragraph starts with its 3-byte mark
    // object: "draft" sits at 15..20.
    v.set_paragraph_selection_bytes(15, 20);
    assert_eq!(v.selected_text(), "draft");
    v.delete_forward().unwrap();
    assert!(v.return_to_body());
    v.nav("caret.docStart", false).unwrap();

    // Body clean: the list the panel shows is empty,
    // and the pending markup sits in header and note.
    assert!(
        v.tracked_changes().is_empty(),
        "no body changes: {:?}",
        v.tracked_changes()
    );
    assert!(body_text(&v).contains("Alpha beta gamma."));
    assert!(
        part_text(&v, PartKind::Header).contains("Final Header draft"),
        "header markup pending: {:?}",
        part_text(&v, PartKind::Header)
    );
    assert!(
        v.notes()[0].text.contains("Final") && v.notes()[0].text.contains("Note draft."),
        "note markup pending: {:?}",
        v.notes()
    );

    // Accept All from the clean body resolves both
    // stories: insertions kept, deletions gone.
    v.save_to(&dir.join("clean-body.docx")).unwrap();
    assert!(!v.dirty(), "saved clean");
    let content = v.content_revision();
    assert_eq!(
        v.resolve_all_changes(true).unwrap(),
        TrackedResolve::Resolved,
        "accept all resolves header/note revisions"
    );
    assert!(v.content_revision() > content, "resolution bumps");
    assert!(v.dirty(), "resolution dirties");
    assert!(v.tracked_changes().is_empty());
    assert!(
        part_text(&v, PartKind::Header).contains("Final Header"),
        "header accepted: {:?}",
        part_text(&v, PartKind::Header)
    );
    assert!(
        !part_text(&v, PartKind::Header).contains("draft"),
        "header deletion accepted away"
    );
    assert!(
        v.notes()[0].text.contains("Final") && v.notes()[0].text.contains("Note"),
        "note accepted: {:?}",
        v.notes()
    );
    assert!(!v.notes()[0].text.contains("draft"));
    assert!(
        body_text(&v).contains("Alpha beta gamma."),
        "body untouched"
    );

    // Accept All again, with nothing pending anywhere,
    // is the exact no-op.
    let content = v.content_revision();
    assert_eq!(
        v.resolve_all_changes(true).unwrap(),
        TrackedResolve::NoChange
    );
    assert_eq!(
        v.content_revision(),
        content,
        "second accept all bumps nothing"
    );

    // Undo brings the header/note revisions back (body
    // still clean), and Reject All restores the
    // original header and note text.
    v.undo().unwrap();
    assert!(
        v.tracked_changes().is_empty(),
        "body still clean after undo"
    );
    assert!(
        part_text(&v, PartKind::Header).contains("Final Header draft"),
        "undo restores header markup"
    );
    assert_eq!(
        v.resolve_all_changes(false).unwrap(),
        TrackedResolve::Resolved,
        "reject all resolves header/note revisions"
    );
    assert!(
        part_text(&v, PartKind::Header).contains("Header draft"),
        "header rejected to original: {:?}",
        part_text(&v, PartKind::Header)
    );
    assert!(!part_text(&v, PartKind::Header).contains("Final"));
    assert!(
        v.notes()[0].text.contains("Note draft."),
        "note rejected to original: {:?}",
        v.notes()
    );
    assert!(!v.notes()[0].text.contains("Final"));

    std::fs::remove_dir_all(&dir).ok();
}

#[test]
fn move_only_resolve_drops_carried_formatting() {
    // Batch 66 (raw-selection audit): a move-only
    // Accept runs under a snapshot and rolls back
    // to it, pending carried formatting included,
    // then landed the change it navigated to by
    // raw assignment — so Esc in the find bar,
    // restoring the caret the move left by raw
    // assignment too, resurrected bold Backspace
    // had carried there and the next character
    // typed bold. Both landings are committed
    // user moves and go through the engine's
    // front-end selection move, which drops the
    // carry; the NoChange rollback stays exact.
    let mut v = view("Alpha beta gamma.");
    v.set_track_changes(true).unwrap();
    v.set_paragraph_selection_bytes(6, 6);
    v.insert_text("new ").unwrap();
    v.set_track_changes(false).unwrap();
    assert_eq!(
        kinds(&mut v),
        vec![(TrackedChangeKind::Insert, "new ".to_string())]
    );
    // Bold waits anchored at the document start,
    // where no change stands.
    v.nav("caret.docStart", false).unwrap();
    v.toggle_bold().unwrap();
    v.insert_text("B").unwrap();
    v.backspace().unwrap();
    assert!(
        v.session
            .waiting()
            .is_some_and(|props| props.bold == Some(true)),
        "bold waits anchored at the document start"
    );
    let saved = v.save_selection();
    let redo = v.can_redo();
    let dirty = v.dirty();
    assert_eq!(
        v.resolve_change(true, true).unwrap(),
        TrackedResolve::MovedToChange,
        "no change at the caret: Accept only moves"
    );
    assert_eq!(v.paragraph_selection_bytes(), (6, 10), "insertion selected");
    assert_eq!(v.selected_text(), "new ");
    assert_eq!(v.can_redo(), redo, "move-only resolve keeps redo");
    assert_eq!(v.dirty(), dirty, "move-only resolve keeps dirty");
    // Esc returns to the saved caret; the carried
    // bold does not come back with it. (No
    // tracked_changes() read before this assert:
    // it runs a command at the selected insertion
    // and would drop the carry itself, masking a
    // raw landing — Dot PR #83 P3.)
    assert!(v.restore_selection(&saved), "same revision restores");
    assert_eq!(v.paragraph_selection_bytes(), (0, 0));
    assert!(
        v.session.waiting().is_none(),
        "returning does not resurrect the carried bold"
    );
    assert_eq!(v.tracked_changes().len(), 1, "nothing resolved");
    v.insert_text("X").unwrap();
    v.nav("caret.left", true).unwrap();
    assert!(
        !v.format_state().bold,
        "typed at the document start after the move and return: regular"
    );
    assert!(body_text(&v).starts_with("XAlpha new beta"));
}

#[test]
fn refused_resolve_keeps_autocap_pronoun_continuation() {
    // Batch 75 (the batch-68 class): the AutoCorrect
    // continuation behind an auto-capitalised `I ` —
    // Backspace restores the lowercase `i` the user
    // typed — is engine-private state no snapshot
    // covers. Running a tracked-changes-protected
    // Accept/Reject or a read-only Accept/Reject All
    // into the guard cleared it, so a refusal that
    // changed nothing ate the reversal and the
    // Backspace after it left `I` standing. The
    // guard's refusal is now asked for at the
    // standing selection before anything runs, so no
    // command runs, no snapshot restores, and the
    // reversal survives all four acts under both
    // protections.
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
    let text = body_text(&v);
    v.session.also_selected = vec![Pos::body(0, 0)];
    v.session.doc.settings.protection = Some("trackedChanges".into());
    for (command, err) in [
        ("review.accept", v.resolve_change(true, true).unwrap_err()),
        ("review.reject", v.resolve_change(false, true).unwrap_err()),
        ("review.acceptAll", v.resolve_all_changes(true).unwrap_err()),
        (
            "review.rejectAll",
            v.resolve_all_changes(false).unwrap_err(),
        ),
    ] {
        assert!(
            err.contains(command) && err.contains("tracked"),
            "{command}: {err}"
        );
    }
    v.session.doc.settings.protection = Some("readOnly".into());
    for (command, err) in [
        ("review.accept", v.resolve_change(true, false).unwrap_err()),
        ("review.reject", v.resolve_change(false, false).unwrap_err()),
        ("review.acceptAll", v.resolve_all_changes(true).unwrap_err()),
        (
            "review.rejectAll",
            v.resolve_all_changes(false).unwrap_err(),
        ),
    ] {
        assert!(
            err.contains(command) && err.contains("protected"),
            "{command}: {err}"
        );
    }
    assert!(v.tracked_changes().is_empty(), "nothing resolved");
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
        "iTail",
        "the lowercase-i reversal survives the refused resolves"
    );
}

#[test]
fn no_change_resolve_keeps_autocap_pronoun_continuation() {
    // Batch 77 (Dot PR #92 P3): with no tracked
    // changes at all, Accept/Reject/All reported
    // NoChange only after running the mutating
    // engine command and rolling back to a snapshot
    // — and both clear the engine-private
    // AutoCorrect continuation behind an
    // auto-capitalised `I `, which no snapshot
    // covers. A no-change outcome that changed
    // nothing ate the lowercase-`i` reversal, and
    // the Backspace after it left `I` standing. No
    // revision entry standing anywhere guarantees
    // the outcome (header/note markup references
    // the same table, so the body-only list being
    // empty is never the test — see
    // `accept_all_header_and_note_revisions_with_clean_body`),
    // so it now returns before anything runs.
    let mut v = view("Tail");
    v.insert_text("i").unwrap();
    v.insert_text(" ").unwrap();
    assert_eq!(
        v.paragraph_text(),
        "I Tail",
        "AutoCorrect capitalised the pronoun"
    );
    assert!(
        v.session.doc.revisions.is_empty(),
        "no revision entry stands anywhere"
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
    for outcome in [
        v.resolve_change(true, true).unwrap(),
        v.resolve_change(true, false).unwrap(),
        v.resolve_change(false, true).unwrap(),
        v.resolve_change(false, false).unwrap(),
        v.resolve_all_changes(true).unwrap(),
        v.resolve_all_changes(false).unwrap(),
    ] {
        assert_eq!(outcome, TrackedResolve::NoChange);
    }
    assert!(v.tracked_changes().is_empty(), "nothing resolved");
    assert_eq!(body_text(&v), text, "no-change resolves edit nothing");
    assert_eq!(
        v.paragraph_selection_bytes(),
        selection,
        "no-change resolves leave the caret where they found it"
    );
    assert_eq!(v.save_selection(), saved, "saved selection stays exact");
    assert_eq!(v.can_redo(), redo, "no-change resolves keep redo");
    assert_eq!(v.dirty(), dirty, "no-change resolves keep dirty");
    assert_eq!(v.can_undo(), undo, "no-change resolves keep undo");
    assert_eq!(v.content_revision(), content, "no-change bumps nothing");
    assert_eq!(v.paint_generation(), paint, "no-change repaints nothing");
    assert_eq!(v.edits_since_save(), edits, "no-change save-counts nothing");
    assert_eq!(
        v.session.also_selected,
        vec![Pos::body(0, 0)],
        "the secondary selection stands through the no-change resolves"
    );
    v.session.also_selected.clear();
    // The consumer: Backspace over the space after
    // `I` restores the typed lowercase.
    v.backspace().unwrap();
    assert_eq!(
        v.paragraph_text(),
        "iTail",
        "the lowercase-i reversal survives the no-change resolves"
    );
}
