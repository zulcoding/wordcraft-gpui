//! Batch 21 tests: footnotes/endnotes and comments
//! (engine `references.*` / `review.*Comment*`) through
//! the bridge API the shell uses. Refusals and no-ops
//! change nothing; navigation is pure; a selection is
//! never deleted by inserting a note.

use super::*;
use wordcraft_engine::doc::Document;

fn view(text: &str) -> DocumentView {
    let mut v = DocumentView::from_session(Session::new(Document::from_text(text)), "b21".into());
    v.nav("caret.docStart", false).unwrap();
    v
}

fn body_text(v: &DocumentView) -> String {
    v.session.doc.plain_text(StoryRef::Body)
}

#[test]
fn footnote_insert_type_return_next_undo_and_round_trip() {
    let dir = super::test_support::temp_dir("notes21");

    let mut v = view("Alpha beta gamma.");
    assert_eq!(v.note_kind_at_caret(), None);
    assert!(v.notes().is_empty());
    assert_eq!(v.next_footnote().unwrap(), NextFootnoteOutcome::NoFootnotes);
    assert!(!v.return_to_body(), "not in a note: no-op");
    assert!(!v.dirty() && !v.can_undo(), "reading notes edits nothing");

    // Insert with "beta" selected backward (anchor
    // after focus): the selected text stays, the mark
    // lands after it, and the caret moves into the
    // note like Word.
    v.set_paragraph_selection_bytes(10, 6);
    v.insert_note(NoteKind::Footnote).unwrap();
    assert_eq!(v.note_kind_at_caret(), Some(NoteKind::Footnote));
    assert!(
        body_text(&v).contains("Alpha beta") && body_text(&v).contains("gamma."),
        "selection kept: {:?}",
        body_text(&v)
    );
    v.insert_text("First note.").unwrap();
    let notes = v.notes();
    assert_eq!(notes.len(), 1, "{notes:?}");
    assert_eq!(notes[0].kind, NoteKind::Footnote);
    assert_eq!(notes[0].text, "First note.");

    // A second footnote cannot be inserted from inside
    // the first, and the refusal changes nothing.
    let content = v.content_revision();
    assert!(v.insert_note(NoteKind::Footnote).is_err());
    assert_eq!(v.content_revision(), content, "refusal bumps nothing");
    assert_eq!(v.notes().len(), 1);

    // Return lands in the body just after the mark:
    // typing there continues the body sentence.
    assert!(v.return_to_body());
    assert_eq!(v.note_kind_at_caret(), None);
    // Batch 449 (Dot PR #467 P3): with exactly one
    // footnote, a walk that cannot move the caret
    // is NoFurther, never NoFootnotes. Step onto
    // the only reference first, then repeat.
    v.nav("caret.docStart", false).unwrap();
    assert_eq!(v.next_footnote().unwrap(), NextFootnoteOutcome::Moved);
    let only = v.paragraph_selection_bytes();
    assert_eq!(
        v.next_footnote().unwrap(),
        NextFootnoteOutcome::NoFurther,
        "one footnote, caret already on it"
    );
    assert_eq!(v.paragraph_selection_bytes(), only, "no move claimed");
    let content = v.content_revision();
    assert!(!v.return_to_body(), "already in the body");
    assert_eq!(v.content_revision(), content, "return is navigation");

    // Second footnote at the end; Next wraps in
    // reading order and is pure navigation.
    v.nav("caret.docEnd", false).unwrap();
    v.insert_note(NoteKind::Footnote).unwrap();
    v.insert_text("Second note.").unwrap();
    assert!(v.return_to_body());
    v.nav("caret.docStart", false).unwrap();
    let content = v.content_revision();
    assert_eq!(v.next_footnote().unwrap(), NextFootnoteOutcome::Moved);
    let first = v.paragraph_selection_bytes().1;
    assert_eq!(
        v.next_footnote().unwrap(),
        NextFootnoteOutcome::Moved,
        "second reference"
    );
    assert!(v.paragraph_selection_bytes().1 > first);
    assert_eq!(
        v.next_footnote().unwrap(),
        NextFootnoteOutcome::Moved,
        "wraps to the first"
    );
    assert_eq!(v.paragraph_selection_bytes().1, first);
    assert_eq!(v.content_revision(), content, "next is navigation");

    // Undo removes the second note (its typing first,
    // then the insert); redo restores it.
    while v.notes().len() > 1 {
        v.undo().unwrap();
    }
    assert_eq!(v.notes()[0].text, "First note.");
    for _ in 0..10 {
        if v.notes().len() == 2 && v.notes()[1].text == "Second note." {
            break;
        }
        v.redo().unwrap();
    }
    assert_eq!(v.notes().len(), 2);
    assert_eq!(v.notes()[1].text, "Second note.");

    // .docx round-trip: both notes, kinds, and text.
    let target = dir.join("notes.docx");
    v.save_to(&target).unwrap();
    let mut reopened = DocumentView::open_path(&target).unwrap();
    let notes = reopened.notes();
    assert_eq!(notes.len(), 2, "{notes:?}");
    assert!(notes.iter().all(|n| n.kind == NoteKind::Footnote));
    assert_eq!(notes[0].text, "First note.");
    assert_eq!(notes[1].text, "Second note.");
}

#[test]
fn endnote_and_insert_refused_outside_body() {
    let mut v = view("Body text here.");
    v.nav("caret.docEnd", false).unwrap();
    v.insert_note(NoteKind::Endnote).unwrap();
    assert_eq!(v.note_kind_at_caret(), Some(NoteKind::Endnote));
    v.insert_text("End note.").unwrap();
    let notes = v.notes();
    assert_eq!(notes.len(), 1);
    assert_eq!(notes[0].kind, NoteKind::Endnote);
    assert_eq!(notes[0].text, "End note.");
    assert!(v.return_to_body(), "endnote returns by its mark too");

    // From a header the insert refuses before any
    // command runs; the header and body are untouched.
    v.edit_header_footer(HeaderFooterKind::Header).unwrap();
    let content = v.content_revision();
    assert!(v.insert_note(NoteKind::Footnote).is_err());
    assert!(v.insert_note(NoteKind::Endnote).is_err());
    assert_eq!(v.content_revision(), content, "refusals bump nothing");
    assert_eq!(v.notes().len(), 1);
    v.close_header_footer().unwrap();
}

#[test]
fn comments_add_reply_edit_resolve_delete_and_navigate() {
    let dir = super::test_support::temp_dir("comments21");

    let mut v = view("Alpha beta gamma delta.");
    assert!(v.comments().unwrap().is_empty());
    assert!(!v.navigate_comment(true).unwrap(), "no comments: no jump");
    assert!(!v.navigate_comment(false).unwrap());
    assert!(
        !v.dirty() && !v.can_undo(),
        "reading comments edits nothing"
    );

    // Empty text and unknown ids refuse before any
    // command runs.
    let content = v.content_revision();
    assert!(v.add_comment("   ").is_err());
    assert!(v.reply_comment(99, "hi").is_err());
    assert!(v.edit_comment(99, "hi").is_err());
    assert!(v.delete_comment(99).is_err());
    assert!(v.toggle_comment_resolved(99).is_err());
    assert_eq!(v.content_revision(), content, "refusals bump nothing");
    assert!(!v.dirty() && !v.can_undo());

    // Comment on "beta"; the selection does not move.
    v.set_paragraph_selection_bytes(6, 10);
    let first = v.add_comment("Check beta.").unwrap();
    assert_eq!(v.paragraph_selection_bytes(), (6, 10));
    let comments = v.comments().unwrap();
    assert_eq!(comments.len(), 1, "{comments:?}");
    assert_eq!(comments[0].id, first);
    assert_eq!(comments[0].text, "Check beta.");
    assert_eq!(comments[0].parent, None);
    assert!(!comments[0].resolved);
    assert!(comments[0].anchored);
    assert!(
        body_text(&v).contains("Alpha beta gamma delta."),
        "anchored text stays: {:?}",
        body_text(&v)
    );

    // Reply joins the thread; a second comment anchors
    // "delta" at a collapsed caret's word.
    let reply = v.reply_comment(first, "Beta checked.").unwrap();
    v.set_paragraph_selection_bytes(18, 18);
    let second = v.add_comment("Delta?").unwrap();
    let comments = v.comments().unwrap();
    assert_eq!(comments.len(), 3, "{comments:?}");
    let reply_entry = comments.iter().find(|c| c.id == reply).unwrap();
    assert_eq!(reply_entry.parent, Some(first));
    assert_eq!(reply_entry.text, "Beta checked.");

    // Edit: same text is a no-op, new text applies.
    let content = v.content_revision();
    v.edit_comment(first, "Check beta.").unwrap();
    assert_eq!(v.content_revision(), content, "edit no-op bumps nothing");
    v.edit_comment(first, "Check beta twice.").unwrap();
    assert_eq!(
        v.comments()
            .unwrap()
            .iter()
            .find(|c| c.id == first)
            .unwrap()
            .text,
        "Check beta twice."
    );

    // Resolve toggles the whole thread, reply included;
    // reopening from the reply toggles it back.
    assert!(v.toggle_comment_resolved(first).unwrap());
    assert!(
        v.comments()
            .unwrap()
            .iter()
            .filter(|c| c.id == first || c.id == reply)
            .all(|c| c.resolved),
        "thread resolved together"
    );
    assert!(
        !v.comments()
            .unwrap()
            .iter()
            .find(|c| c.id == second)
            .unwrap()
            .resolved,
        "other thread untouched"
    );
    assert!(!v.toggle_comment_resolved(reply).unwrap());
    assert!(
        v.comments()
            .unwrap()
            .iter()
            .filter(|c| c.id == first || c.id == reply)
            .all(|c| !c.resolved)
    );

    // Previous/Next land on anchors in reading order,
    // wrapping, as pure navigation.
    v.nav("caret.docStart", false).unwrap();
    let content = v.content_revision();
    assert!(v.navigate_comment(true).unwrap());
    let at_first = v.paragraph_selection_bytes().1;
    assert!(v.navigate_comment(true).unwrap());
    assert!(v.paragraph_selection_bytes().1 > at_first);
    assert!(v.navigate_comment(true).unwrap(), "wraps");
    assert_eq!(v.paragraph_selection_bytes().1, at_first);
    assert!(v.navigate_comment(false).unwrap(), "previous wraps back");
    assert!(v.paragraph_selection_bytes().1 > at_first);
    assert_eq!(v.content_revision(), content, "navigation bumps nothing");

    // .docx round-trip keeps thread, parent, resolved.
    v.toggle_comment_resolved(second).unwrap();
    let target = dir.join("comments.docx");
    v.save_to(&target).unwrap();
    let mut reopened = DocumentView::open_path(&target).unwrap();
    let comments = reopened.comments().unwrap();
    assert_eq!(comments.len(), 3, "{comments:?}");
    assert_eq!(
        comments.iter().find(|c| c.id == reply).unwrap().parent,
        Some(first)
    );
    assert!(comments.iter().find(|c| c.id == second).unwrap().resolved);

    // Deleting the root deletes its replies; the other
    // thread and the anchored text stay. Undo restores.
    v.delete_comment(first).unwrap();
    let comments = v.comments().unwrap();
    assert_eq!(comments.len(), 1, "{comments:?}");
    assert_eq!(comments[0].id, second);
    assert!(body_text(&v).contains("Alpha beta gamma delta."));
    v.undo().unwrap();
    assert_eq!(v.comments().unwrap().len(), 3, "undo restores the thread");
}

#[test]
fn notes_and_comments_protected_honesty() {
    // Read-only: note and comment inserts refuse
    // through the engine guard and change nothing.
    let mut doc = Document::from_text("Protected.");
    doc.settings.protection = Some("readOnly".into());
    let mut v = DocumentView::from_session(Session::new(doc), "b21".into());
    v.nav("caret.docStart", false).unwrap();
    // Dot PR #38 P2: the bridge collapses the
    // selection before the insert, so a protected
    // refusal must restore it exactly — backward
    // (anchor 9, focus 2) included, not collapsed to
    // its end.
    v.set_paragraph_selection_bytes(9, 2);
    let content = v.content_revision();
    assert!(v.insert_note(NoteKind::Footnote).is_err());
    assert_eq!(
        v.paragraph_selection_bytes(),
        (9, 2),
        "refused footnote preserves the backward selection"
    );
    assert!(v.insert_note(NoteKind::Endnote).is_err());
    assert_eq!(
        v.paragraph_selection_bytes(),
        (9, 2),
        "refused endnote preserves the backward selection"
    );
    assert_eq!(v.content_revision(), content, "refusals bump nothing");
    assert!(v.add_comment("No.").is_err());
    assert!(v.notes().is_empty() && v.comments().unwrap().is_empty());
    assert!(!v.dirty() && !v.can_undo(), "refusals record nothing");

    // Comments-only protection: comments are exactly
    // what it allows; a footnote is still refused —
    // and its refusal preserves the backward
    // selection the comment then anchors on.
    let mut doc = Document::from_text("Comment please.");
    doc.settings.protection = Some("comments".into());
    let mut v = DocumentView::from_session(Session::new(doc), "b21".into());
    v.nav("caret.docStart", false).unwrap();
    v.set_paragraph_selection_bytes(7, 0);
    assert!(v.insert_note(NoteKind::Footnote).is_err());
    assert_eq!(
        v.paragraph_selection_bytes(),
        (7, 0),
        "comments-only refusal preserves the backward selection"
    );
    let id = v.add_comment("Allowed.").unwrap();
    assert_eq!(
        v.paragraph_selection_bytes(),
        (7, 0),
        "the preserved selection is what the comment anchored"
    );
    assert_eq!(v.comments().unwrap().len(), 1);
    let reply = v.reply_comment(id, "Also allowed.").unwrap();
    assert_eq!(v.comments().unwrap().len(), 2);
    assert!(v.notes().is_empty(), "footnote refusal left no note");

    // Batch 80 (Dot PR #96 P3): comments-only is not
    // add/reply only — edit, resolve, reopen, and
    // delete are comment acts too, and each lands
    // through the same bridge calls the panel makes
    // while the body and the protection stand. The
    // batch-79 probe asks the guard before each act
    // runs, so a guard that wrongly refused one of
    // these in comments-only mode would surface here
    // as an error, not a silent no-op.
    let body = body_text(&v);
    v.edit_comment(id, "Allowed, edited.").unwrap();
    v.edit_comment(reply, "Also allowed, edited.").unwrap();
    let comments = v.comments().unwrap();
    assert_eq!(comments.len(), 2, "{comments:?}");
    assert_eq!(
        comments.iter().find(|c| c.id == id).unwrap().text,
        "Allowed, edited."
    );
    let reply_entry = comments.iter().find(|c| c.id == reply).unwrap();
    assert_eq!(reply_entry.text, "Also allowed, edited.");
    assert_eq!(reply_entry.parent, Some(id));
    assert!(
        comments.iter().find(|c| c.id == id).unwrap().anchored,
        "the root anchor still stands"
    );
    assert!(
        comments.iter().all(|c| !c.resolved && !c.thread_resolved),
        "edits resolve nothing: {comments:?}"
    );

    // Resolve toggles the whole thread; reopening
    // from the reply toggles it back — the same
    // one-click thread judgement as unprotected.
    assert!(v.toggle_comment_resolved(id).unwrap());
    let comments = v.comments().unwrap();
    assert!(
        comments.iter().all(|c| c.resolved && c.thread_resolved),
        "thread resolved together in comments-only: {comments:?}"
    );
    assert!(!v.toggle_comment_resolved(reply).unwrap());
    let comments = v.comments().unwrap();
    assert!(
        comments.iter().all(|c| !c.resolved && !c.thread_resolved),
        "thread reopened together in comments-only: {comments:?}"
    );

    // Deleting the reply removes only its sub-thread;
    // deleting the root then removes the thread. The
    // anchored body text, the backward selection, and
    // the comments-only protection itself stand
    // through every act, and a footnote is still
    // refused afterwards.
    v.delete_comment(reply).unwrap();
    let comments = v.comments().unwrap();
    assert_eq!(comments.len(), 1, "{comments:?}");
    assert_eq!(comments[0].id, id);
    assert_eq!(comments[0].text, "Allowed, edited.");
    v.delete_comment(id).unwrap();
    assert!(v.comments().unwrap().is_empty(), "the thread is deleted");
    assert_eq!(body_text(&v), body, "comment acts edit no body text");
    assert!(
        body.contains("Comment please."),
        "anchored text stays: {body:?}"
    );
    assert_eq!(
        v.paragraph_selection_bytes(),
        (7, 0),
        "comment acts leave the backward selection standing"
    );
    assert_eq!(
        v.session.doc.settings.protection.as_deref(),
        Some("comments"),
        "comment acts lift no protection"
    );
    assert!(v.insert_note(NoteKind::Footnote).is_err());
    assert!(v.notes().is_empty(), "footnote still refused afterwards");

    // The refusal also preserves history: an undone
    // edit stays redoable across a refused insert.
    let mut v = view("Redo me.");
    v.nav("caret.docEnd", false).unwrap();
    v.insert_text(" More.").unwrap();
    v.undo().unwrap();
    assert!(v.can_redo(), "edit undone, redo armed");
    v.session.doc.settings.protection = Some("readOnly".into());
    v.set_paragraph_selection_bytes(7, 0);
    assert!(v.insert_note(NoteKind::Footnote).is_err());
    assert_eq!(v.paragraph_selection_bytes(), (7, 0));
    assert!(v.can_redo(), "refusal does not consume redo");
    // Redo itself is protection-blocked; lift it and
    // the preserved redo still applies.
    v.session.doc.settings.protection = None;
    v.redo().unwrap();
    assert!(body_text(&v).contains("More."), "redo still applies");
}

#[test]
fn refused_note_keeps_autocap_pronoun_continuation() {
    // Batch 69 (the batch-68 class): the
    // AutoCorrect continuation behind an
    // auto-capitalised `I ` — Backspace
    // restores the lowercase `i` the user
    // typed — is engine-private state no
    // snapshot covers. Collapsing the
    // selection, running the insert into the
    // protected guard, and rolling back
    // cleared it, so a refused footnote or
    // endnote that changed nothing ate the
    // reversal and the Backspace after it
    // left `I` standing. The guard's refusal
    // is now asked for at the collapsed caret
    // before the insert runs: no command
    // runs, no snapshot restores, and the
    // reversal survives.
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
    let err = v.insert_note(NoteKind::Footnote).unwrap_err();
    assert!(err.contains("protected"), "{err}");
    let err = v.insert_note(NoteKind::Endnote).unwrap_err();
    assert!(err.contains("protected"), "{err}");
    assert!(v.notes().is_empty(), "nothing was inserted");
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
        "the lowercase-i reversal survives the refused notes"
    );
}

#[test]
fn refused_comment_acts_keep_autocap_pronoun_continuation() {
    // Batch 79 (the batch-68 class, the direct-run
    // comment acts batch 69 left beside the notes):
    // the AutoCorrect continuation behind an
    // auto-capitalised `I ` — Backspace restores the
    // lowercase `i` the user typed — is engine-private
    // state a failed command run clears. Running a
    // protected comment add, reply, edit, resolve, or
    // delete into the guard cleared it, so a refusal
    // that changed nothing ate the reversal and the
    // Backspace after it left `I` standing. The
    // guard's refusal is now asked for at the standing
    // selection before any command runs (the pure
    // comment list the reply/edit/delete/resolve acts
    // read first succeeds, so it clears nothing), and
    // the reversal survives all of them.
    let mut v = view("Tail");
    v.set_paragraph_selection_bytes(0, 4);
    let root = v.add_comment("Root.").unwrap();
    // Typed as the keyboard types it, letter then
    // space, in front of the anchored word: the
    // space is the trigger AutoCorrect answers.
    v.nav("caret.docStart", false).unwrap();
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
    let err = v.add_comment("No.").unwrap_err();
    assert!(
        err.contains("review.newComment") && err.contains("protected"),
        "{err}"
    );
    let err = v.reply_comment(root, "No.").unwrap_err();
    assert!(
        err.contains("review.reply") && err.contains("protected"),
        "{err}"
    );
    let err = v.edit_comment(root, "Changed.").unwrap_err();
    assert!(
        err.contains("review.editComment") && err.contains("protected"),
        "{err}"
    );
    let err = v.toggle_comment_resolved(root).unwrap_err();
    assert!(
        err.contains("review.resolveComment") && err.contains("protected"),
        "{err}"
    );
    let err = v.delete_comment(root).unwrap_err();
    assert!(
        err.contains("review.deleteComment") && err.contains("protected"),
        "{err}"
    );
    let comments = v.comments().unwrap();
    assert_eq!(comments.len(), 1, "no comment act landed: {comments:?}");
    assert_eq!(comments[0].id, root);
    assert_eq!(comments[0].text, "Root.", "no edit landed");
    assert!(!comments[0].resolved, "no resolve landed");
    assert!(comments[0].anchored, "the anchor still stands");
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
        "the lowercase-i reversal survives the refused comment acts"
    );
    assert_eq!(
        v.comments().unwrap().len(),
        1,
        "the standing comment still stands"
    );
}

#[test]
fn resolved_thread_refuses_reply_and_edit_until_reopened() {
    // Dot PR #38 P2: replying to a resolved thread
    // used to add an unresolved reply under a resolved
    // root — a mixed thread the heading counted
    // resolved, the rows disagreed on, and save/reopen
    // preserved. Policy: a resolved thread refuses
    // replies and edits until reopened, judged on the
    // branch (nested replies included), before any
    // command runs.
    let dir = super::test_support::temp_dir("resolved21");

    let mut v = view("Alpha beta gamma.");
    v.set_paragraph_selection_bytes(6, 10);
    let root = v.add_comment("Root.").unwrap();
    let reply = v.reply_comment(root, "Reply.").unwrap();
    let nested = v.reply_comment(reply, "Nested.").unwrap();
    assert_eq!(
        v.comments()
            .unwrap()
            .iter()
            .find(|c| c.id == nested)
            .unwrap()
            .parent,
        Some(reply),
        "reply to a reply nests under it"
    );
    assert!(v.toggle_comment_resolved(root).unwrap());
    assert!(
        v.comments().unwrap().iter().all(|c| c.resolved),
        "thread resolved"
    );

    // Reply to the root, reply to the nested reply,
    // and edit of the nested reply all refuse and
    // change nothing.
    let content = v.content_revision();
    let before = v.comments().unwrap();
    for result in [
        v.reply_comment(root, "Late.").map(|_| ()),
        v.reply_comment(nested, "Late nested.").map(|_| ()),
        v.edit_comment(nested, "Edited while resolved."),
    ] {
        let err = result.expect_err("resolved thread refuses");
        assert!(err.contains("reopen"), "{err}");
    }
    assert_eq!(v.content_revision(), content, "refusals bump nothing");
    assert_eq!(v.comments().unwrap(), before, "refusals change no comment");

    // Save/reopen preserves the resolved nested
    // thread exactly, and the policy still applies to
    // the reopened document.
    let target = dir.join("resolved.docx");
    v.save_to(&target).unwrap();
    let mut reopened = DocumentView::open_path(&target).unwrap();
    let comments = reopened.comments().unwrap();
    assert_eq!(comments.len(), 3, "{comments:?}");
    assert!(comments.iter().all(|c| c.resolved), "{comments:?}");
    assert_eq!(
        comments.iter().find(|c| c.id == reply).unwrap().parent,
        Some(root)
    );
    assert_eq!(
        comments.iter().find(|c| c.id == nested).unwrap().parent,
        Some(reply),
        "nested parent survives save/reopen"
    );
    assert!(reopened.reply_comment(nested, "Still late.").is_err());
    assert_eq!(reopened.comments().unwrap().len(), 3);

    // Reopening from the nested reply reopens the
    // whole thread; then reply and edit work again,
    // and the new nested reply round-trips unresolved
    // with the rest of the thread.
    assert!(!reopened.toggle_comment_resolved(nested).unwrap());
    assert!(reopened.comments().unwrap().iter().all(|c| !c.resolved));
    let late = reopened.reply_comment(nested, "After reopen.").unwrap();
    reopened.edit_comment(nested, "Nested, edited.").unwrap();
    let comments = reopened.comments().unwrap();
    assert_eq!(comments.len(), 4, "{comments:?}");
    assert!(comments.iter().all(|c| !c.resolved), "{comments:?}");
    assert_eq!(
        comments.iter().find(|c| c.id == late).unwrap().parent,
        Some(nested)
    );
    let target = dir.join("reopened.docx");
    reopened.save_to(&target).unwrap();
    let mut again = DocumentView::open_path(&target).unwrap();
    let comments = again.comments().unwrap();
    assert_eq!(comments.len(), 4, "{comments:?}");
    assert!(comments.iter().all(|c| !c.resolved), "{comments:?}");
    assert_eq!(
        comments.iter().find(|c| c.id == late).unwrap().parent,
        Some(nested),
        "post-reopen nested reply survives save/reopen"
    );
    assert_eq!(
        comments.iter().find(|c| c.id == nested).unwrap().text,
        "Nested, edited."
    );
}

#[test]
fn legacy_mixed_thread_effective_status_one_click_reopen() {
    // Dot PR #38 r2 P2: a legacy .docx can carry a
    // mixed thread — root done=1 in commentsExtended,
    // its reply and nested reply done=0. The guard
    // already refused reply/edit on the branch, but
    // the nested row read unresolved, its button said
    // Resolve, and toggling it first re-resolved the
    // thread: no one-click reopen from that row.
    // Effective thread status now drives label, guard,
    // and toggle alike. Fixture is a hand-written DOCX
    // package (stored-zip entries), as a legacy file
    // would arrive — this bridge never creates it.
    use super::style_list_tests::stored_zip;

    let dir = super::test_support::temp_dir("mixed21");

    let document = r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?><w:document xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main"><w:body><w:p><w:commentRangeStart w:id="0"/><w:commentRangeStart w:id="1"/><w:commentRangeStart w:id="2"/><w:r><w:t>Alpha beta gamma.</w:t></w:r><w:commentRangeEnd w:id="0"/><w:r><w:commentReference w:id="0"/></w:r><w:commentRangeEnd w:id="1"/><w:r><w:commentReference w:id="1"/></w:r><w:commentRangeEnd w:id="2"/><w:r><w:commentReference w:id="2"/></w:r></w:p></w:body></w:document>"#;
    let comments = r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?><w:comments xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main" xmlns:w14="http://schemas.microsoft.com/office/word/2010/wordml"><w:comment w:id="0" w:author="Ann" w:date="2026-01-02T10:00:00" w:initials="A"><w:p w14:paraId="11111111"><w:r><w:t>Root.</w:t></w:r></w:p></w:comment><w:comment w:id="1" w:author="Ben" w:date="2026-01-03T11:00:00" w:initials="B"><w:p w14:paraId="22222222"><w:r><w:t>Reply.</w:t></w:r></w:p></w:comment><w:comment w:id="2" w:author="Ann" w:date="2026-01-04T12:00:00" w:initials="A"><w:p w14:paraId="33333333"><w:r><w:t>Nested.</w:t></w:r></w:p></w:comment></w:comments>"#;
    // The legacy mix: only the root is done.
    let comments_ex = r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?><w15:commentsEx xmlns:w15="http://schemas.microsoft.com/office/word/2012/wordml"><w15:commentEx w15:paraId="11111111" w15:done="1"/><w15:commentEx w15:paraId="22222222" w15:paraIdParent="11111111" w15:done="0"/><w15:commentEx w15:paraId="33333333" w15:paraIdParent="22222222" w15:done="0"/></w15:commentsEx>"#;
    let styles = r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?><w:styles xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main"><w:style w:type="paragraph" w:default="1" w:styleId="Normal"><w:name w:val="Normal"/></w:style></w:styles>"#;
    let root_rels = r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?><Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships"><Relationship Id="rId1" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/officeDocument" Target="word/document.xml"/></Relationships>"#;
    let doc_rels = r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?><Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships"><Relationship Id="rId1" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/styles" Target="styles.xml"/><Relationship Id="rId2" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/comments" Target="comments.xml"/><Relationship Id="rId3" Type="http://schemas.microsoft.com/office/2011/relationships/commentsExtended" Target="commentsExtended.xml"/></Relationships>"#;
    let content_types = r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?><Types xmlns="http://schemas.openxmlformats.org/package/2006/content-types"><Default Extension="rels" ContentType="application/vnd.openxmlformats-package.relationships+xml"/><Default Extension="xml" ContentType="application/xml"/><Override PartName="/word/document.xml" ContentType="application/vnd.openxmlformats-officedocument.wordprocessingml.document.main+xml"/><Override PartName="/word/styles.xml" ContentType="application/vnd.openxmlformats-officedocument.wordprocessingml.styles+xml"/><Override PartName="/word/comments.xml" ContentType="application/vnd.openxmlformats-officedocument.wordprocessingml.comments+xml"/><Override PartName="/word/commentsExtended.xml" ContentType="application/vnd.openxmlformats-officedocument.wordprocessingml.commentsExtended+xml"/></Types>"#;
    let bytes = stored_zip(&[
        ("[Content_Types].xml", content_types.as_bytes()),
        ("_rels/.rels", root_rels.as_bytes()),
        ("word/document.xml", document.as_bytes()),
        ("word/_rels/document.xml.rels", doc_rels.as_bytes()),
        ("word/styles.xml", styles.as_bytes()),
        ("word/comments.xml", comments.as_bytes()),
        ("word/commentsExtended.xml", comments_ex.as_bytes()),
    ]);
    let target = dir.join("legacy-mixed.docx");
    std::fs::write(&target, &bytes).unwrap();
    let mut v = DocumentView::open_path(&target).unwrap();

    let entries = v.comments().unwrap();
    assert_eq!(entries.len(), 3, "{entries:?}");
    let by_text = |text: &str| entries.iter().find(|c| c.text == text).unwrap().clone();
    let (root, reply, nested) = (by_text("Root."), by_text("Reply."), by_text("Nested."));
    assert_eq!(reply.parent, Some(root.id));
    assert_eq!(nested.parent, Some(reply.id));
    // Raw flags keep the legacy mix; effective status
    // is resolved on every row of the thread.
    assert!(
        root.resolved && !reply.resolved && !nested.resolved,
        "{entries:?}"
    );
    assert!(
        entries.iter().all(|c| c.thread_resolved),
        "effective status resolved thread-wide: {entries:?}"
    );

    // Guard: reply/edit refuse on the unresolved
    // nested row too, changing nothing.
    let content = v.content_revision();
    for result in [
        v.reply_comment(nested.id, "Late.").map(|_| ()),
        v.reply_comment(reply.id, "Late.").map(|_| ()),
        v.edit_comment(nested.id, "Edited while resolved."),
    ] {
        let err = result.expect_err("mixed resolved thread refuses");
        assert!(err.contains("reopen"), "{err}");
    }
    assert_eq!(v.content_revision(), content, "refusals bump nothing");
    assert_eq!(v.comments().unwrap(), entries, "refusals change no comment");

    // One click from the nested row reopens the whole
    // thread — not a first click that re-resolves it.
    assert!(
        !v.toggle_comment_resolved(nested.id).unwrap(),
        "one toggle from the nested row reopens"
    );
    let entries = v.comments().unwrap();
    assert!(
        entries.iter().all(|c| !c.resolved && !c.thread_resolved),
        "thread reopened together: {entries:?}"
    );

    // Then reply and edit work again, and the healed
    // thread round-trips unresolved through .docx.
    let late = v.reply_comment(nested.id, "After reopen.").unwrap();
    v.edit_comment(nested.id, "Nested, edited.").unwrap();
    let target = dir.join("healed.docx");
    v.save_to(&target).unwrap();
    let mut reopened = DocumentView::open_path(&target).unwrap();
    let entries = reopened.comments().unwrap();
    assert_eq!(entries.len(), 4, "{entries:?}");
    assert!(
        entries.iter().all(|c| !c.resolved && !c.thread_resolved),
        "{entries:?}"
    );
    assert_eq!(
        entries.iter().find(|c| c.id == late).unwrap().parent,
        Some(nested.id)
    );
    assert_eq!(
        entries.iter().find(|c| c.id == nested.id).unwrap().text,
        "Nested, edited."
    );
}

#[test]
fn comment_reply_fields_refuse_defaulted_or_dropped_values() {
    // Batch 96: the panel's rows were read with
    // defaults — a missing or mistyped `resolved`
    // read unresolved (flipping the Resolve/Reopen
    // toggle and opening a resolved thread to
    // replies and edits), a mistyped `parent` read
    // as a thread root, any non-null `anchor` read
    // anchored, empty author/date/text were invented
    // for mistyped ones, and a row with a bad `id`
    // was dropped, breaking the ancestor walk
    // `thread_resolved` is judged on. The engine
    // always sends every field, so anything else is
    // a malformed reply: no rows at all, never a
    // partial or guessed thread.
    let reply = || {
        serde_json::json!([
            {
                "id": 7, "author": "Rizky", "date": "2026-12-18",
                "resolved": true, "parent": null, "text": "Root.",
                "anchor": { "story": "body", "path": [0], "off": 3 },
            },
            {
                "id": 8, "author": "Dot", "date": "2026-12-18",
                "resolved": false, "parent": 7, "text": "Reply.",
                "anchor": null,
            },
            {
                "id": 9, "author": "", "date": "",
                "resolved": false, "parent": 8, "text": "",
                "anchor": null,
            },
        ])
    };

    // Positive controls first, exact: the full
    // reply — a legacy mixed thread (resolved root,
    // unresolved reply and nested reply) reads
    // thread-resolved on every row, the anchored
    // root and unanchored replies stand as sent —
    // and the empty author/date/text the engine
    // itself sends on the nested row, so the
    // refusals cannot pass by rejecting everything
    // or by treating empty as absent. An empty
    // reply is no comments, exactly.
    let entries = DocumentView::parse_comments(&reply()).expect("full reply parses");
    assert_eq!(entries.len(), 3);
    assert_eq!(entries[0].id, 7);
    assert_eq!(entries[0].author, "Rizky");
    assert_eq!(entries[0].date, "2026-12-18");
    assert!(entries[0].resolved && entries[0].anchored);
    assert_eq!(entries[0].parent, None);
    assert_eq!(entries[0].text, "Root.");
    assert_eq!(entries[1].parent, Some(7));
    assert!(!entries[1].resolved && !entries[1].anchored);
    assert_eq!(entries[2].parent, Some(8));
    assert_eq!(entries[2].author, "");
    assert_eq!(entries[2].date, "");
    assert_eq!(entries[2].text, "");
    assert!(
        entries.iter().all(|entry| entry.thread_resolved),
        "mixed thread reads resolved on every row: {entries:?}"
    );
    assert_eq!(
        DocumentView::parse_comments(&serde_json::json!([])),
        Some(Vec::new()),
        "an empty reply is no comments"
    );

    // Each field missing or mistyped refuses the
    // whole reply, one field at a time off the
    // valid reply, on the root and on a reply
    // alike — never a shortened list whose
    // surviving rows judge a different thread.
    for seat in [0, 1] {
        for field in [
            "id", "author", "date", "resolved", "parent", "text", "anchor",
        ] {
            let mut missing = reply();
            missing[seat].as_object_mut().unwrap().remove(field);
            assert_eq!(
                DocumentView::parse_comments(&missing),
                None,
                "missing {field} on row {seat} is no reply"
            );
        }
    }
    for (seat, field, bad) in [
        // A mistyped `resolved` must not read
        // unresolved on the root (the toggle flip)
        // or on a reply.
        (0, "resolved", serde_json::json!("true")),
        (0, "resolved", serde_json::json!(1)),
        (1, "resolved", serde_json::Value::Null),
        // A mistyped `parent` must not dress a
        // reply up as a root, nor a root as a reply.
        (1, "parent", serde_json::json!("7")),
        (1, "parent", serde_json::json!(true)),
        (1, "parent", serde_json::json!(7.0)),
        (1, "parent", serde_json::json!(-7)),
        (0, "parent", serde_json::json!({ "id": 7 })),
        // A non-position `anchor` must not read
        // anchored, and a position-shaped object
        // that is no `Pos` must not either.
        (0, "anchor", serde_json::json!("body")),
        (0, "anchor", serde_json::json!(3)),
        (0, "anchor", serde_json::json!(true)),
        (0, "anchor", serde_json::json!({ "story": "body" })),
        (
            0,
            "anchor",
            serde_json::json!({ "story": "body", "path": [0], "off": "3" }),
        ),
        (1, "anchor", serde_json::json!([])),
        // Text fields refuse non-text, never an
        // invented empty string.
        (0, "author", serde_json::Value::Null),
        (0, "date", serde_json::json!(20261218)),
        (1, "text", serde_json::json!(["Reply."])),
        // A bad `id` refuses the reply, never a
        // dropped row: mistyped, fractional,
        // negative, and past `u32`.
        (0, "id", serde_json::json!("7")),
        (1, "id", serde_json::json!(8.5)),
        (1, "id", serde_json::json!(-8)),
        (2, "id", serde_json::json!(u64::from(u32::MAX) + 1)),
        (2, "parent", serde_json::json!(u64::from(u32::MAX) + 1)),
    ] {
        let mut mistyped = reply();
        mistyped[seat][field] = bad;
        assert_eq!(
            DocumentView::parse_comments(&mistyped),
            None,
            "{field} mistyped on row {seat} is no reply"
        );
    }

    // The reply itself and each row must be the
    // shapes the engine sends: a bare object, a
    // null, or a non-object row is no reply.
    for bad in [
        serde_json::Value::Null,
        serde_json::json!({ "id": 7 }),
        serde_json::json!("comments"),
        serde_json::json!([null]),
        serde_json::json!([[7, "Root."]]),
    ] {
        assert_eq!(
            DocumentView::parse_comments(&bad),
            None,
            "{bad} is no reply"
        );
    }
    // One malformed row among valid ones poisons
    // the whole reply in any seat — first, middle,
    // or last — so no surviving partial thread is
    // ever judged.
    for seat in [0, 1, 2] {
        let mut poisoned = reply();
        poisoned[seat]["resolved"] = serde_json::json!("yes");
        assert_eq!(
            DocumentView::parse_comments(&poisoned),
            None,
            "malformed row {seat} poisons the reply"
        );
    }
}

#[test]
fn comments_unavailable_is_not_empty_and_acts_refuse_without_mutation() {
    // Batch 97 (Dot PR #114 P3): an unavailable or
    // malformed `review.comments` reply and a genuine
    // empty list both read as an empty `Vec`, so the
    // panel claimed "none yet" and an act on a
    // still-standing comment reported it may have
    // been deleted. The outcomes now stand apart, and
    // only a list actually read may judge a target.
    let mut v = view("Alpha beta gamma.");

    // Positive control first: a document with no
    // comments reads `Ok` with no rows, and reading
    // mutates nothing.
    let content = v.content_revision();
    assert_eq!(v.comments(), Ok(Vec::new()), "genuinely empty is Ok");
    assert_eq!(v.content_revision(), content, "reading bumps nothing");
    assert!(!v.dirty() && !v.can_undo(), "reading edits nothing");

    // The reply mapping the read goes through: an
    // empty reply is that same `Ok`, a malformed one
    // and a refused read are their own errors — never
    // the empty list in disguise.
    assert_eq!(
        DocumentView::comments_reply(Ok(serde_json::json!([]))),
        Ok(Vec::new())
    );
    assert_eq!(
        DocumentView::comments_reply(Ok(serde_json::Value::Null)),
        Err("engine comment list was malformed".to_string())
    );
    assert_eq!(
        DocumentView::comments_reply(Err("engine refused".to_string())),
        Err("engine refused".to_string())
    );

    // A standing comment, so the target judgments
    // below have something real to judge.
    v.set_paragraph_selection_bytes(6, 10);
    let root = v.add_comment("Root.").unwrap();
    let before = v.comments().unwrap();
    assert_eq!(before.len(), 1, "{before:?}");
    assert_eq!(before[0].id, root);

    // The lookup every act (reply/edit/delete/
    // resolve) judges its target through: the
    // standing id stands, a missing id in a read list
    // — empty or not — may have been deleted, and an
    // unavailable list refuses as unavailable even
    // for the standing id, never as deleted.
    assert_eq!(
        DocumentView::comment_entry(Ok(before.clone()), root),
        Ok(before[0].clone())
    );
    for entries in [Vec::new(), before.clone()] {
        assert_eq!(
            DocumentView::comment_entry(Ok(entries), 99),
            Err("no comment 99 — it may have been deleted".to_string())
        );
    }
    assert_eq!(
        DocumentView::comment_entry(Err("engine comment list was malformed".to_string()), root,),
        Err("comment list unavailable: engine comment list was malformed".to_string()),
        "unavailable never reports a standing comment deleted"
    );

    // The real acts on an unknown id refuse with the
    // deleted judgment a read list earns, and change
    // nothing: no revision bump, no body or selection
    // move, the standing comment exactly as it was.
    let content = v.content_revision();
    let selection = v.paragraph_selection_bytes();
    let body = body_text(&v);
    for result in [
        v.reply_comment(99, "hi").map(|_| ()),
        v.edit_comment(99, "hi"),
        v.delete_comment(99),
        v.toggle_comment_resolved(99).map(|_| ()),
    ] {
        assert_eq!(
            result,
            Err("no comment 99 — it may have been deleted".to_string())
        );
    }
    assert_eq!(v.content_revision(), content, "refusals bump nothing");
    assert_eq!(v.paragraph_selection_bytes(), selection);
    assert_eq!(body_text(&v), body, "refusals edit no body text");
    assert_eq!(v.comments().unwrap(), before, "refusals change no comment");
}
