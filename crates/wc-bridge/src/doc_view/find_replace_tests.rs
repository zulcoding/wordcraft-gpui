//! Find & replace tests (Batch 11). All assertions go
//! through the bridge API the GPUI find bar uses, on real
//! engine documents — search/replace are engine commands
//! (`edit.advancedFind`, `edit.findNext`/`findPrevious`,
//! `edit.replace`, `edit.replaceAll`), never reimplemented
//! here, so counts, wrapping, undo grouping, and the
//! protected-document guard are the engine's own.

use super::style_list_tests::{fixture_view, nested_styles_xml, numbering_xml, read_only_settings};
use super::*;
use wordcraft_engine::doc::Document;

fn view(text: &str) -> DocumentView {
    DocumentView::from_session(Session::new(Document::from_text(text)), "find".into())
}

fn nav(v: &mut DocumentView, id: &str, extend: bool) {
    v.nav(id, extend).unwrap();
}

/// Whole document text, paragraph marks normalized to `\n`.
/// Selects all — call only when the selection no longer
/// matters, or re-run `find` afterwards.
fn all_text(v: &mut DocumentView) -> String {
    v.select_all().unwrap();
    v.selected_text()
        .replace("\r\n", "\n")
        .replace('\r', "\n")
        .trim_end_matches('\n')
        .to_string()
}

const CATS: &str = "Cat cat CAT\ndog cat bird\ncat";

// --- Find: count, current, next/previous, wrap ---

#[test]
fn find_counts_selects_first_and_steps_with_wrap() {
    let mut v = view(CATS);
    nav(&mut v, "caret.docStart", false);
    let st = v.find("cat", false).unwrap();
    assert_eq!(st.count, 5, "case-insensitive matches");
    assert_eq!(st.current, Some(0));
    assert_eq!(v.selected_text(), "Cat", "first match selected");
    assert!(!v.dirty(), "find is not an edit");
    assert!(!v.can_undo(), "find records no undo step");

    let st = v.find_next().unwrap();
    assert_eq!(st.current, Some(1));
    assert_eq!(v.selected_text(), "cat");
    let st = v.find_next().unwrap();
    assert_eq!(st.current, Some(2));
    assert_eq!(v.selected_text(), "CAT");
    let st = v.find_previous().unwrap();
    assert_eq!(st.current, Some(1), "previous steps back");
    assert_eq!(v.selected_text(), "cat");

    // Forward to the last match, then wrap to the first;
    // previous from the first wraps to the last.
    v.find_next().unwrap();
    v.find_next().unwrap();
    let st = v.find_next().unwrap();
    assert_eq!(st.current, Some(4), "last match");
    assert_eq!(v.paragraph_text(), "cat");
    let st = v.find_next().unwrap();
    assert_eq!(st.current, Some(0), "next wraps");
    assert_eq!(v.selected_text(), "Cat");
    let st = v.find_previous().unwrap();
    assert_eq!(st.current, Some(4), "previous wraps");
    assert_eq!(v.paragraph_text(), "cat");
}

#[test]
fn find_starts_at_caret_not_document_start() {
    let mut v = view(CATS);
    nav(&mut v, "caret.docStart", false);
    nav(&mut v, "caret.paraDown", false);
    let st = v.find("cat", false).unwrap();
    assert_eq!(st.count, 5);
    assert_eq!(st.current, Some(3), "first match at/after caret");
    assert_eq!(v.paragraph_text(), "dog cat bird");
}

#[test]
fn find_match_case_toggle_narrows_matches() {
    let mut v = view(CATS);
    nav(&mut v, "caret.docStart", false);
    assert_eq!(v.find("cat", false).unwrap().count, 5);
    let st = v.find("cat", true).unwrap();
    assert_eq!(st.count, 3, "exact-case matches only");
    assert_eq!(v.selected_text(), "cat", "never selects Cat/CAT");
    let st = v.find_next().unwrap();
    assert_eq!(st.current, Some(1));
    assert_eq!(v.paragraph_text(), "dog cat bird");
    // Toggling back off widens again.
    assert_eq!(v.find("cat", false).unwrap().count, 5);
    assert_eq!(v.find("CAT", true).unwrap().count, 1);
    assert_eq!(v.selected_text(), "CAT");
}

#[test]
fn find_no_match_and_empty_query_keep_selection() {
    let mut v = view(CATS);
    nav(&mut v, "caret.docStart", false);
    nav(&mut v, "caret.end", true);
    let selected = v.selected_text();
    let st = v.find("zebra", false).unwrap();
    assert_eq!(
        st,
        FindStatus {
            count: 0,
            current: None
        }
    );
    assert_eq!(v.selected_text(), selected, "no match: selection stands");
    assert!(v.find_match_rects().is_empty());
    // Next/previous with no matches is a status, not an error.
    assert_eq!(v.find_next().unwrap().count, 0);
    assert_eq!(v.find_previous().unwrap().count, 0);
    assert_eq!(v.selected_text(), selected);

    let st = v.find("", false).unwrap();
    assert_eq!(st.count, 0, "empty query clears");
    assert_eq!(v.selected_text(), selected);
    assert_eq!(v.find_next().unwrap().count, 0);
}

#[test]
fn find_highlights_all_matches_with_one_current() {
    let mut v = view(CATS);
    nav(&mut v, "caret.docStart", false);
    v.find("cat", false).unwrap();
    let rects = v.find_match_rects();
    assert_eq!(rects.len(), 5, "one rect per match on one page");
    assert!(rects.iter().all(|(_, r, _)| r.w > 0.0 && r.h > 0.0));
    let current: Vec<_> = rects.iter().filter(|(_, _, c)| *c).collect();
    assert_eq!(current.len(), 1, "exactly one current match");
    let first_current = current[0].1;

    v.find_next().unwrap();
    let rects = v.find_match_rects();
    let current: Vec<_> = rects.iter().filter(|(_, _, c)| *c).collect();
    assert_eq!(current.len(), 1);
    assert!(
        current[0].1.x > first_current.x,
        "current highlight moved to the next match"
    );

    // Clicking/nav away from every match drops the current
    // anchor honestly; highlights stay.
    nav(&mut v, "caret.docEnd", false);
    assert_eq!(v.find_status().current, None);
    assert_eq!(v.find_status().count, 5);
    assert!(v.find_match_rects().iter().all(|(_, _, c)| !c));
}

#[test]
fn find_literal_query_no_regex_or_special_codes() {
    let mut v = view("a.b axb a^b\nmark ^p here ^p");
    nav(&mut v, "caret.docStart", false);
    assert_eq!(v.find(".", false).unwrap().count, 1, "dot is literal");
    assert_eq!(v.selected_text(), ".");
    assert_eq!(v.find("^p", false).unwrap().count, 2, "^p is literal");
    assert_eq!(v.selected_text(), "^p");
    assert_eq!(v.find("a.b", false).unwrap().count, 1);
}

#[test]
fn find_substring_and_non_overlapping() {
    let mut v = view("cathedral cat\naaa");
    nav(&mut v, "caret.docStart", false);
    assert_eq!(v.find("cat", false).unwrap().count, 2, "substring matches");
    assert_eq!(v.find("aa", false).unwrap().count, 1, "non-overlapping");
}

#[test]
fn find_matches_go_stale_on_edit_and_refresh() {
    let mut v = view(CATS);
    nav(&mut v, "caret.docStart", false);
    v.find("cat", false).unwrap();
    assert!(!v.find_stale());
    // Typing over the selected match is an edit outside the
    // find bar: highlights must not paint stale ranges.
    v.insert_text("dog").unwrap();
    assert!(v.find_stale(), "edit fences the matches");
    assert!(v.find_match_rects().is_empty(), "stale ranges never paint");
    assert_eq!(v.find_status(), FindStatus::default());
    let st = v.find_refresh().unwrap();
    assert_eq!(st.count, 4, "refresh recounts the edited document");
    assert_eq!(v.find_match_rects().len(), 4);
    assert!(!v.find_stale());
}

// --- Replace one / all ---

#[test]
fn replace_one_replaces_selected_and_advances() {
    let mut v = view(CATS);
    nav(&mut v, "caret.docStart", false);
    v.find("cat", false).unwrap();
    let st = v.replace_one("dog").unwrap();
    assert_eq!(st.replaced, 1);
    assert_eq!(st.remaining, 4);
    assert_eq!(st.current, Some(0), "next match now current");
    assert_eq!(v.selected_text(), "cat", "advanced to the next match");
    assert_eq!(v.paragraph_text(), "dog cat CAT");
    assert!(v.dirty());

    // Undo/redo walk the single replacement.
    v.undo().unwrap();
    nav(&mut v, "caret.docStart", false);
    assert_eq!(v.paragraph_text(), "Cat cat CAT", "undo replace one");
    v.redo().unwrap();
    nav(&mut v, "caret.docStart", false);
    assert_eq!(v.paragraph_text(), "dog cat CAT", "redo replace one");
}

#[test]
fn replace_one_without_match_selection_only_advances() {
    let mut v = view(CATS);
    nav(&mut v, "caret.docStart", false);
    v.find("cat", false).unwrap();
    nav(&mut v, "caret.docEnd", false);
    let rev = v.revision();
    let st = v.replace_one("dog").unwrap();
    assert_eq!(st.replaced, 0, "caret is not a match: nothing replaced");
    assert_eq!(v.selected_text(), "Cat", "wrapped to the first match");
    assert!(!v.dirty(), "advance-only click is not an edit");
    assert_eq!(v.revision(), rev, "no revision bump");
    assert!(!v.can_undo(), "no undo step");
    // The next click replaces the now-selected match.
    let st = v.replace_one("dog").unwrap();
    assert_eq!(st.replaced, 1);
    nav(&mut v, "caret.docStart", false);
    assert_eq!(v.paragraph_text(), "dog cat CAT");
}

#[test]
fn replace_all_one_undo_step() {
    let mut v = view(CATS);
    nav(&mut v, "caret.docStart", false);
    assert_eq!(v.find("cat", false).unwrap().count, 5);
    let replaced = v.replace_all("dog").unwrap();
    assert_eq!(replaced, 5);
    assert_eq!(v.find_status().count, 0, "no matches remain");
    assert!(v.find_match_rects().is_empty());
    assert!(!v.has_selection(), "selection collapsed, not stale");
    assert!(v.caret_rect().is_some(), "caret geometry valid");
    assert_eq!(all_text(&mut v), "dog dog dog\ndog dog bird\ndog");

    // The whole batch is ONE undo step.
    v.undo().unwrap();
    assert!(!v.can_undo(), "replace all was a single undo step");
    assert_eq!(all_text(&mut v), CATS, "one undo restores everything");
    v.redo().unwrap();
    assert_eq!(all_text(&mut v), "dog dog dog\ndog dog bird\ndog");
}

#[test]
fn replace_all_replacement_containing_query_terminates() {
    let mut v = view("cat cat");
    nav(&mut v, "caret.docStart", false);
    v.find("cat", false).unwrap();
    assert_eq!(v.replace_all("catfish").unwrap(), 2);
    assert_eq!(v.paragraph_text(), "catfish catfish");
    assert_eq!(
        v.find_status().count,
        2,
        "new occurrences counted, not re-replaced"
    );
    v.undo().unwrap();
    assert_eq!(v.paragraph_text(), "cat cat");
}

#[test]
fn replace_empty_with_deletes_matches() {
    let mut v = view("cat and cat");
    nav(&mut v, "caret.docStart", false);
    v.find("cat ", false).unwrap();
    assert_eq!(v.replace_all("").unwrap(), 1);
    assert_eq!(v.paragraph_text(), "and cat");
}

#[test]
fn replace_requires_query() {
    let mut v = view(CATS);
    assert!(v.replace_one("dog").is_err());
    assert!(v.replace_all("dog").is_err());
    assert!(!v.dirty());
}

#[test]
fn replace_unicode_text() {
    let mut v = view("café CAFÉ café");
    nav(&mut v, "caret.docStart", false);
    assert_eq!(v.find("caf", false).unwrap().count, 3);
    assert_eq!(v.replace_all("th").unwrap(), 3);
    assert_eq!(v.paragraph_text(), "thé thÉ thé");
    v.undo().unwrap();
    assert_eq!(v.paragraph_text(), "café CAFÉ café");
}

// --- Esc snapshot / restore ---

#[test]
fn selection_snapshot_restores_after_find_but_not_after_replace() {
    let mut v = view(CATS);
    nav(&mut v, "caret.docStart", false);
    nav(&mut v, "caret.end", true);
    let saved = v.save_selection();
    let selected = v.selected_text();

    v.find("cat", false).unwrap();
    assert_eq!(v.selected_text(), "Cat", "find moved the selection");
    assert!(v.restore_selection(&saved), "same revision restores");
    assert_eq!(v.selected_text(), selected, "exact selection back");

    // After a replace the saved positions describe changed
    // text: restore refuses and the current match stands.
    v.find("cat", false).unwrap();
    v.replace_one("dog").unwrap();
    assert!(!v.restore_selection(&saved), "edited revision refuses");
    assert_eq!(v.selected_text(), "cat", "current match selection stands");
}

// --- Protected documents ---

fn protected_view() -> DocumentView {
    // Paragraph 1 inside the editable exception; paragraphs
    // 2–3 protected (readOnly).
    fixture_view(
        r#"<w:p><w:permStart w:id="1" w:edGrp="everyone"/><w:r><w:t>cat editable</w:t></w:r></w:p><w:p><w:permEnd w:id="1"/><w:r><w:t>cat protected</w:t></w:r></w:p><w:p><w:r><w:t>cat also protected</w:t></w:r></w:p>"#,
        &nested_styles_xml(0),
        &numbering_xml(&["decimal"; 9]),
        Some(&read_only_settings()),
    )
}

#[test]
fn protected_replace_all_only_changes_editable_regions() {
    let mut v = protected_view();
    assert_eq!(
        v.find("cat", false).unwrap().count,
        3,
        "find still finds all"
    );
    let replaced = v.replace_all("dog").unwrap();
    assert_eq!(replaced, 1, "only the editable match changes");
    nav(&mut v, "caret.docStart", false);
    assert_eq!(v.paragraph_text(), "dog editable");
    nav(&mut v, "caret.paraDown", false);
    assert_eq!(v.paragraph_text(), "cat protected", "protected untouched");
    nav(&mut v, "caret.paraDown", false);
    assert_eq!(v.paragraph_text(), "cat also protected");
    assert_eq!(
        v.find_refresh().unwrap().count,
        2,
        "protected matches remain findable"
    );
    v.undo().unwrap();
    nav(&mut v, "caret.docStart", false);
    assert_eq!(v.paragraph_text(), "cat editable", "undo editable replace");
}

#[test]
fn protected_replace_one_refused_without_mutation() {
    let mut v = protected_view();
    v.find("cat", false).unwrap();
    // Replace inside the editable exception works, then
    // advances to the protected match.
    let st = v.replace_one("dog").unwrap();
    assert_eq!(st.replaced, 1);
    // The next match is protected: replace must refuse and
    // leave document, dirty state, and undo exactly as-is.
    assert_eq!(v.selected_text(), "cat");
    assert_eq!(
        v.paragraph_text(),
        "cat protected",
        "advanced to protected match"
    );
    let rev = v.revision();
    let err = v.replace_one("dog").unwrap_err();
    assert!(
        err.to_lowercase().contains("protect")
            || err.to_lowercase().contains("editable")
            || err.to_lowercase().contains("read"),
        "refusal names the protection: {err}"
    );
    assert_eq!(v.revision(), rev, "refused replace bumps no revision");
    assert_eq!(v.paragraph_text(), "cat protected", "protected text intact");
    // The one good replacement is still the only undo step.
    v.undo().unwrap();
    assert!(!v.can_undo());
    nav(&mut v, "caret.docStart", false);
    assert_eq!(v.paragraph_text(), "cat editable");
}

// --- Save / reopen ---

#[test]
fn replace_all_survives_save_reopen() {
    let mut v = view(CATS);
    nav(&mut v, "caret.docStart", false);
    v.find("cat", false).unwrap();
    assert_eq!(v.replace_all("dog").unwrap(), 5);

    let dir = std::env::temp_dir().join(format!("wc-find-accept-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let target = dir.join("replaced.docx");
    v.save_to(&target).unwrap();
    assert!(!v.dirty());

    let mut reopened = DocumentView::open_path(&target).unwrap();
    nav(&mut reopened, "caret.docStart", false);
    assert_eq!(reopened.find("cat", false).unwrap().count, 0);
    assert_eq!(reopened.find("dog", false).unwrap().count, 6);
    assert_eq!(all_text(&mut reopened), "dog dog dog\ndog dog bird\ndog");
    let _ = std::fs::remove_dir_all(&dir);
}
