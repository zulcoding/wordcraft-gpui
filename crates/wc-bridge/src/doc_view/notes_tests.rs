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
    let dir = std::env::temp_dir().join(format!("wc-notes21-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();

    let mut v = view("Alpha beta gamma.");
    assert_eq!(v.note_kind_at_caret(), None);
    assert!(v.notes().is_empty());
    assert!(!v.next_footnote().unwrap(), "no footnotes: no jump");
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
    assert!(v.next_footnote().unwrap());
    let first = v.paragraph_selection_bytes().1;
    assert!(v.next_footnote().unwrap(), "second reference");
    assert!(v.paragraph_selection_bytes().1 > first);
    assert!(v.next_footnote().unwrap(), "wraps to the first");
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

    std::fs::remove_dir_all(&dir).ok();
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
    let dir = std::env::temp_dir().join(format!("wc-comments21-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();

    let mut v = view("Alpha beta gamma delta.");
    assert!(v.comments().is_empty());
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
    let comments = v.comments();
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
    let comments = v.comments();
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
        v.comments().iter().find(|c| c.id == first).unwrap().text,
        "Check beta twice."
    );

    // Resolve toggles the whole thread, reply included;
    // reopening from the reply toggles it back.
    assert!(v.toggle_comment_resolved(first).unwrap());
    assert!(
        v.comments()
            .iter()
            .filter(|c| c.id == first || c.id == reply)
            .all(|c| c.resolved),
        "thread resolved together"
    );
    assert!(
        !v.comments()
            .iter()
            .find(|c| c.id == second)
            .unwrap()
            .resolved,
        "other thread untouched"
    );
    assert!(!v.toggle_comment_resolved(reply).unwrap());
    assert!(
        v.comments()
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
    let comments = reopened.comments();
    assert_eq!(comments.len(), 3, "{comments:?}");
    assert_eq!(
        comments.iter().find(|c| c.id == reply).unwrap().parent,
        Some(first)
    );
    assert!(comments.iter().find(|c| c.id == second).unwrap().resolved);

    // Deleting the root deletes its replies; the other
    // thread and the anchored text stay. Undo restores.
    v.delete_comment(first).unwrap();
    let comments = v.comments();
    assert_eq!(comments.len(), 1, "{comments:?}");
    assert_eq!(comments[0].id, second);
    assert!(body_text(&v).contains("Alpha beta gamma delta."));
    v.undo().unwrap();
    assert_eq!(v.comments().len(), 3, "undo restores the thread");

    std::fs::remove_dir_all(&dir).ok();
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
    assert!(v.notes().is_empty() && v.comments().is_empty());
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
    assert_eq!(v.comments().len(), 1);
    v.reply_comment(id, "Also allowed.").unwrap();
    assert_eq!(v.comments().len(), 2);
    assert!(v.notes().is_empty(), "footnote refusal left no note");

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
fn resolved_thread_refuses_reply_and_edit_until_reopened() {
    // Dot PR #38 P2: replying to a resolved thread
    // used to add an unresolved reply under a resolved
    // root — a mixed thread the heading counted
    // resolved, the rows disagreed on, and save/reopen
    // preserved. Policy: a resolved thread refuses
    // replies and edits until reopened, judged on the
    // branch (nested replies included), before any
    // command runs.
    let dir = std::env::temp_dir().join(format!("wc-resolved21-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();

    let mut v = view("Alpha beta gamma.");
    v.set_paragraph_selection_bytes(6, 10);
    let root = v.add_comment("Root.").unwrap();
    let reply = v.reply_comment(root, "Reply.").unwrap();
    let nested = v.reply_comment(reply, "Nested.").unwrap();
    assert_eq!(
        v.comments().iter().find(|c| c.id == nested).unwrap().parent,
        Some(reply),
        "reply to a reply nests under it"
    );
    assert!(v.toggle_comment_resolved(root).unwrap());
    assert!(v.comments().iter().all(|c| c.resolved), "thread resolved");

    // Reply to the root, reply to the nested reply,
    // and edit of the nested reply all refuse and
    // change nothing.
    let content = v.content_revision();
    let before = v.comments();
    for result in [
        v.reply_comment(root, "Late.").map(|_| ()),
        v.reply_comment(nested, "Late nested.").map(|_| ()),
        v.edit_comment(nested, "Edited while resolved."),
    ] {
        let err = result.expect_err("resolved thread refuses");
        assert!(err.contains("reopen"), "{err}");
    }
    assert_eq!(v.content_revision(), content, "refusals bump nothing");
    assert_eq!(v.comments(), before, "refusals change no comment");

    // Save/reopen preserves the resolved nested
    // thread exactly, and the policy still applies to
    // the reopened document.
    let target = dir.join("resolved.docx");
    v.save_to(&target).unwrap();
    let mut reopened = DocumentView::open_path(&target).unwrap();
    let comments = reopened.comments();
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
    assert_eq!(reopened.comments().len(), 3);

    // Reopening from the nested reply reopens the
    // whole thread; then reply and edit work again,
    // and the new nested reply round-trips unresolved
    // with the rest of the thread.
    assert!(!reopened.toggle_comment_resolved(nested).unwrap());
    assert!(reopened.comments().iter().all(|c| !c.resolved));
    let late = reopened.reply_comment(nested, "After reopen.").unwrap();
    reopened.edit_comment(nested, "Nested, edited.").unwrap();
    let comments = reopened.comments();
    assert_eq!(comments.len(), 4, "{comments:?}");
    assert!(comments.iter().all(|c| !c.resolved), "{comments:?}");
    assert_eq!(
        comments.iter().find(|c| c.id == late).unwrap().parent,
        Some(nested)
    );
    let target = dir.join("reopened.docx");
    reopened.save_to(&target).unwrap();
    let mut again = DocumentView::open_path(&target).unwrap();
    let comments = again.comments();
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

    std::fs::remove_dir_all(&dir).ok();
}
