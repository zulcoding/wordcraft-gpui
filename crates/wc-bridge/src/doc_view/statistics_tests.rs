//! Batch 35 tests: document statistics / word
//! count (engine `review.wordCount`) through the
//! bridge API the shell uses. Whole-document and
//! selection scope, the include-text-boxes
//! preference over text boxes and notes, the
//! status-bar cache following the preference, and
//! reading never mutating are all pinned here.

use super::*;

fn view(text: &str) -> DocumentView {
    let mut v = DocumentView::from_session(
        Session::new(wordcraft_engine::doc::Document::from_text(text)),
        "b35".into(),
    );
    v.nav("caret.docStart", false).unwrap();
    v
}

#[test]
fn counts_the_whole_document_without_mutating() {
    let mut v = view("One two three.");
    let revision = v.content_revision();
    let stats = v.document_statistics().unwrap();
    assert_eq!(stats.words, 3);
    assert_eq!(stats.characters, 12, "no spaces: Onetwothree.");
    assert_eq!(stats.characters_with_spaces, 14);
    assert_eq!(stats.paragraphs, 1);
    assert_eq!(stats.pages, 1);
    assert!(stats.lines >= 1);
    assert!(
        stats.include_text_boxes,
        "engine default includes notes/boxes"
    );
    assert!(!stats.selection);
    // Reading is pure: no revision, dirty, or undo.
    assert_eq!(v.content_revision(), revision);
    assert!(!v.dirty());
    assert!(!v.can_undo());
}

#[test]
fn paragraphs_count_non_empty_lines() {
    let mut v = view("One two\n\nFour five six");
    let stats = v.document_statistics().unwrap();
    assert_eq!(stats.words, 5);
    assert_eq!(stats.paragraphs, 2, "the blank paragraph is not counted");
}

#[test]
fn a_text_selection_counts_itself() {
    let mut v = view("One two three four");
    v.set_paragraph_selection_bytes(4, 13); // "two three"
    let stats = v.document_statistics().unwrap();
    assert!(stats.selection);
    assert_eq!(stats.words, 2);
    assert_eq!(stats.characters, 8);
    assert_eq!(stats.characters_with_spaces, 9);
    assert_eq!(stats.paragraphs, 1);
    assert_eq!(stats.pages, 1, "pages still describe the document");
    assert_eq!(
        stats.lines, 1,
        "lines describe the counted scope, not the selection: {stats:?}"
    );
    // Under a selection the preference moves only
    // lines; with no notes/boxes it moves nothing,
    // and the selection rows stand either way.
    let stats = v.set_statistics_include_text_boxes(false).unwrap();
    assert!(stats.selection);
    assert_eq!(stats.words, 2);
    assert_eq!(stats.lines, 1);
    assert_eq!(stats.pages, 1);
}

#[test]
fn include_text_boxes_toggle_counts_boxes_and_sticks() {
    let mut v = view("one two ");
    v.nav("caret.end", false).unwrap();
    v.insert_text_box("three four five").unwrap();
    v.nav("caret.docStart", false).unwrap();
    // Prime the status-bar cache under the default
    // (include) scope before flipping it.
    assert_eq!(v.word_count(), 5);
    let stats = v.document_statistics().unwrap();
    assert_eq!(stats.words, 5);
    assert_eq!(stats.paragraphs, 2, "body plus the box's paragraph");
    assert_eq!(
        stats.lines, 2,
        "one body line plus the box's line: {stats:?}"
    );
    assert_eq!(stats.pages, 1);

    let revision = v.content_revision();
    let stats = v.set_statistics_include_text_boxes(false).unwrap();
    assert!(!stats.include_text_boxes);
    assert_eq!(stats.words, 2, "body alone");
    assert_eq!(stats.paragraphs, 1);
    assert_eq!(
        stats.lines, 1,
        "excluding the box drops exactly its line: {stats:?}"
    );
    assert_eq!(stats.pages, 1, "pages never follow the preference");
    // The preference is not an edit...
    assert_eq!(v.content_revision(), revision);
    // ...it sticks for the next plain read...
    assert_eq!(v.document_statistics().unwrap().words, 2);
    // ...and the status-bar count follows it
    // instead of serving the cached include-scope
    // number under the new scope.
    assert_eq!(v.word_count(), 2);

    let stats = v.set_statistics_include_text_boxes(true).unwrap();
    assert!(stats.include_text_boxes);
    assert_eq!(stats.words, 5);
    assert_eq!(v.word_count(), 5);
}

#[test]
fn include_text_boxes_covers_footnotes() {
    let mut v = view("Body text");
    v.nav("caret.end", false).unwrap();
    v.insert_note(NoteKind::Footnote).unwrap();
    // The caret stands in the new note; type there.
    v.insert_text("note words here").unwrap();
    assert!(v.return_to_body());
    v.nav("caret.docStart", false).unwrap();
    let stats = v.document_statistics().unwrap();
    assert_eq!(stats.words, 5, "2 body + 3 note");
    assert_eq!(
        stats.lines, 2,
        "one body line plus the footnote's line: {stats:?}"
    );
    assert_eq!(stats.pages, 1);
    let stats = v.set_statistics_include_text_boxes(false).unwrap();
    assert_eq!(stats.words, 2, "body alone");
    assert_eq!(
        stats.lines, 1,
        "excluding notes drops exactly the footnote's line: {stats:?}"
    );
    assert_eq!(stats.pages, 1, "pages never follow the preference");
    let stats = v.set_statistics_include_text_boxes(true).unwrap();
    assert_eq!(stats.lines, 2, "including restores the note line exactly");
}

#[test]
fn a_selected_text_box_counts_the_document() {
    let mut v = view("one two ");
    v.nav("caret.end", false).unwrap();
    v.insert_text_box("three").unwrap();
    // Inserting the box left the caret inside it;
    // select exactly the object marker in the
    // body, like clicking the box: not a text
    // selection.
    v.session.sel = Selection {
        anchor: Pos::body(0, 8),
        focus: Pos::body(0, 8 + wordcraft_engine::doc::para::OBJ.len_utf8()),
    };
    let stats = v.document_statistics().unwrap();
    assert!(
        !stats.selection,
        "an object selection counts the document: para={:?} selected={:?} bytes={:?}",
        v.paragraph_text(),
        v.selected_text(),
        v.paragraph_selection_bytes()
    );
    assert_eq!(stats.words, 3);
}

#[test]
fn a_selected_header_counts_itself_not_the_document() {
    // Regression (Dot PR #52): headers never join
    // the document count, but selected header text
    // is a text selection and counts itself — the
    // heading/rows must say "selection", and the
    // include preference must not move those rows.
    // Lines stay the counted scope's (the body),
    // never the header's.
    let mut v = view("one two");
    v.edit_header_footer(HeaderFooterKind::Header).unwrap();
    v.insert_text("head words here").unwrap();
    v.set_paragraph_selection_bytes(0, "head words here".len());
    let stats = v.document_statistics().unwrap();
    assert!(
        stats.selection,
        "selected header text is a selection: {stats:?}"
    );
    assert_eq!(stats.words, 3, "the header selection itself");
    assert_eq!(stats.paragraphs, 1);
    assert_eq!(
        stats.lines, 1,
        "lines count the body alone here, never the header: {stats:?}"
    );
    assert_eq!(stats.pages, 1);
    // The preference moves only lines under a
    // selection — and with no notes/boxes standing,
    // not even that; the selection rows stand.
    let stats = v.set_statistics_include_text_boxes(false).unwrap();
    assert!(stats.selection);
    assert_eq!(stats.words, 3, "the checkbox cannot move a selection row");
    assert_eq!(stats.lines, 1);
    assert_eq!(stats.pages, 1);
    // Back in the body with no selection, the
    // header is excluded from the document count.
    v.close_header_footer().unwrap();
    v.nav("caret.docStart", false).unwrap();
    let stats = v.set_statistics_include_text_boxes(true).unwrap();
    assert!(!stats.selection);
    assert_eq!(stats.words, 2, "body alone; the header never counts");
    assert_eq!(stats.lines, 1);
}

#[test]
fn cjk_characters_count_as_words() {
    let mut v = view("你好 world");
    let stats = v.document_statistics().unwrap();
    assert_eq!(stats.words, 3, "each CJK character is a word, like Word");
}

#[test]
fn empty_document_counts_zero_words() {
    let mut v = view("");
    let stats = v.document_statistics().unwrap();
    assert_eq!(stats.words, 0);
    assert_eq!(stats.characters, 0);
    assert_eq!(stats.paragraphs, 0);
    assert!(stats.pages >= 1);
}
