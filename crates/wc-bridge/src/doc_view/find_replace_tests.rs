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
            current: None,
            total: 0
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
fn replace_counts_refuse_defaulted_values() {
    // Batch 94 (the batch-93 class): the replace
    // answers' counts defaulted to zero when missing
    // or mistyped, so a malformed reply reported
    // nothing changed and skipped the mutation
    // booking for an act that may have landed. The
    // engine always sends each count as a
    // non-negative integer; anything else refuses,
    // and the error says the act may have landed.
    // The three counts the bridge reads, exactly:
    // `edit.replace` replaced/remaining and
    // `edit.replaceAll` replaced.
    let counts = [
        ("edit.replace", "replaced"),
        ("edit.replace", "remaining"),
        ("edit.replaceAll", "replaced"),
    ];

    // Positive controls first, exact — including a
    // real zero, which the engine itself sends (no
    // match replaced, none remaining, a protected
    // Replace All that changed nothing) — so the
    // refusals cannot pass by rejecting everything
    // or by treating zero as absent.
    for (command, field) in counts {
        for value in [0, 1, 5] {
            let out = serde_json::json!({ field: value });
            assert_eq!(
                DocumentView::parse_replace_count(&out, command, field),
                Ok(value),
                "{command} {field}={value} stands exact"
            );
        }
    }

    // Each count missing or mistyped refuses, one
    // shape at a time. A float that happens to be
    // whole and a negative count are not the
    // non-negative integer the engine sends.
    for (command, field) in counts {
        let missing = serde_json::json!({});
        let err = DocumentView::parse_replace_count(&missing, command, field).unwrap_err();
        assert!(
            err.contains(command) && err.contains(field) && err.contains("may have landed"),
            "missing {command} {field} names itself and the landed act: {err}"
        );
        assert!(
            !err.contains("nothing changed"),
            "a malformed count never claims nothing changed: {err}"
        );
        for (label, bad) in [
            ("null", serde_json::Value::Null),
            ("a string", serde_json::json!("1")),
            ("a bool", serde_json::json!(true)),
            ("a whole float", serde_json::json!(1.0)),
            ("a negative", serde_json::json!(-1)),
            ("an object", serde_json::json!({ "count": 1 })),
            ("a list", serde_json::json!([1])),
        ] {
            let out = serde_json::json!({ field: bad });
            assert!(
                DocumentView::parse_replace_count(&out, command, field).is_err(),
                "{command} {field} as {label} refuses, never defaults to zero"
            );
        }
    }
}

#[test]
fn malformed_replace_reply_books_the_landed_act() {
    // Batch 95 (Dot PR #112 P3): batch 94 pinned the
    // count parser, but no test drove the
    // malformed-reply branch itself — a regression
    // dropping its conservative booking, the
    // Replace All collapse, or the match refresh
    // would have passed. The test-only fault runs
    // the act for real in the engine, then mistypes
    // one count of its answer, so every assertion
    // below is about an act that actually landed.

    // Replace one, `remaining` mistyped (the
    // `replaced` count the engine sent stands).
    let mut v = view(CATS);
    nav(&mut v, "caret.docStart", false);
    assert_eq!(v.find("cat", false).unwrap().count, 5);
    let rev = v.content_revision();
    let (saves, autosaves) = (v.edits_since_save(), v.edits_since_autosave());
    assert!(!v.dirty());
    v.replace_reply_fault = Some("remaining");
    let err = v.replace_one("dog").unwrap_err();
    assert!(
        err.message.contains("edit.replace")
            && err.message.contains("remaining")
            && err.message.contains("may have landed")
            && !err.message.contains("nothing changed"),
        "malformed remaining names itself, never zero: {err}"
    );
    assert!(err.may_have_landed, "explicit outcome, not text matching");
    assert_eq!(v.replace_reply_fault, None, "fault is one shot");
    assert_eq!(v.paragraph_text(), "dog cat CAT", "the act landed");
    assert_eq!(v.selected_text(), "cat", "advanced to the next match");
    assert_eq!(v.content_revision(), rev + 1, "revision booked once");
    assert_eq!(v.edits_since_save(), saves + 1, "save debt booked");
    assert_eq!(v.edits_since_autosave(), autosaves + 1, "autosave booked");
    assert!(v.dirty(), "dirty booked");
    assert!(!v.find_stale(), "matches refreshed, not fenced stale");
    let st = v.find_status();
    assert_eq!((st.count, st.current, st.total), (4, Some(0), 4));
    assert_eq!(v.find_match_rects().len(), 4, "refreshed highlights");
    // The fault spent, the next click is the ordinary
    // exact path — the branch refuses malformed
    // answers, not every answer.
    let st = v.replace_one("dog").unwrap();
    assert_eq!((st.replaced, st.remaining), (1, 3));
    assert_eq!(v.paragraph_text(), "dog dog CAT");
    v.undo().unwrap();
    nav(&mut v, "caret.docStart", false);
    assert_eq!(v.paragraph_text(), "dog cat CAT", "undo the exact click");
    v.undo().unwrap();
    assert!(!v.can_undo(), "malformed click was one undo step");
    nav(&mut v, "caret.docStart", false);
    assert_eq!(v.paragraph_text(), "Cat cat CAT", "undo the landed act");
    v.redo().unwrap();
    nav(&mut v, "caret.docStart", false);
    assert_eq!(v.paragraph_text(), "dog cat CAT", "redo the landed act");

    // Replace one, `replaced` mistyped: same branch,
    // the other count.
    let mut v = view(CATS);
    nav(&mut v, "caret.docStart", false);
    v.find("cat", false).unwrap();
    let rev = v.content_revision();
    v.replace_reply_fault = Some("replaced");
    let err = v.replace_one("dog").unwrap_err();
    assert!(
        err.message.contains("edit.replace")
            && err.message.contains("replaced")
            && err.message.contains("may have landed"),
        "malformed replaced names itself: {err}"
    );
    assert!(err.may_have_landed, "explicit outcome, not text matching");
    assert_eq!(v.paragraph_text(), "dog cat CAT", "the act landed");
    assert_eq!(v.content_revision(), rev + 1, "revision booked once");
    assert!(v.dirty() && !v.find_stale());
    assert_eq!(v.find_status().count, 4, "matches refreshed");

    // Replace All, `replaced` mistyped: booked,
    // collapsed off the changed text, refreshed.
    let mut v = view(CATS);
    nav(&mut v, "caret.docStart", false);
    assert_eq!(v.find("cat", false).unwrap().count, 5);
    let rev = v.content_revision();
    let (saves, autosaves) = (v.edits_since_save(), v.edits_since_autosave());
    v.replace_reply_fault = Some("replaced");
    let err = v.replace_all("dog").unwrap_err();
    assert!(
        err.message.contains("edit.replaceAll")
            && err.message.contains("replaced")
            && err.message.contains("may have landed")
            && !err.message.contains("nothing changed"),
        "malformed replace-all count names itself: {err}"
    );
    assert!(err.may_have_landed, "explicit outcome, not text matching");
    assert_eq!(v.replace_reply_fault, None, "fault is one shot");
    assert_eq!(v.content_revision(), rev + 1, "revision booked once");
    assert_eq!(v.edits_since_save(), saves + 1, "save debt booked");
    assert_eq!(v.edits_since_autosave(), autosaves + 1, "autosave booked");
    assert!(v.dirty(), "dirty booked");
    assert!(!v.find_stale(), "matches refreshed, not fenced stale");
    let st = v.find_status();
    assert_eq!((st.count, st.current, st.total), (0, None, 0));
    assert!(v.find_match_rects().is_empty(), "no stale highlights");
    assert!(!v.has_selection(), "selection collapsed, not stale");
    assert!(v.caret_rect().is_some(), "caret geometry valid");
    assert_eq!(all_text(&mut v), "dog dog dog\ndog dog bird\ndog");
    v.undo().unwrap();
    assert!(!v.can_undo(), "landed batch was a single undo step");
    assert_eq!(all_text(&mut v), CATS, "one undo restores everything");
    v.redo().unwrap();
    assert_eq!(all_text(&mut v), "dog dog dog\ndog dog bird\ndog");
}

#[test]
fn refresh_failure_after_replace_is_explicit_without_landed_wording() {
    // Batch 178 (Dot PR #195 P3): the malformed-count
    // error still contains "may have landed", so a
    // shell reverting to the old text match would
    // pass batch 177's leg. This fault fails the
    // refresh after a replace that really landed,
    // with different wording; the explicit flag —
    // never the text — must carry the outcome.
    let mut v = view(CATS);
    nav(&mut v, "caret.docStart", false);
    assert_eq!(v.find("cat", false).unwrap().count, 5);
    let rev = v.content_revision();
    v.arm_replace_refresh_fault();
    let err = v.replace_one("dog").unwrap_err();
    assert!(
        !err.message.contains("may have landed"),
        "differently worded refresh failure: {err}"
    );
    assert!(err.may_have_landed, "explicit outcome, not text matching");
    assert!(!v.replace_refresh_fault, "fault is one shot");
    assert_eq!(v.paragraph_text(), "dog cat CAT", "the act landed");
    assert_eq!(v.selected_text(), "cat", "next match selected");
    assert_eq!(v.content_revision(), rev + 1, "revision booked once");
    // The fault spent, the next click is ordinary.
    let st = v.replace_one("dog").unwrap();
    assert_eq!((st.replaced, st.remaining), (1, 3));
    assert_eq!(v.paragraph_text(), "dog dog CAT");

    // Replace All, same fault: landed batch, same
    // explicit outcome, same different wording.
    let mut v = view(CATS);
    nav(&mut v, "caret.docStart", false);
    assert_eq!(v.find("cat", false).unwrap().count, 5);
    let rev = v.content_revision();
    v.arm_replace_refresh_fault();
    let err = v.replace_all("dog").unwrap_err();
    assert!(
        !err.message.contains("may have landed"),
        "differently worded refresh failure: {err}"
    );
    assert!(err.may_have_landed, "explicit outcome, not text matching");
    assert_eq!(all_text(&mut v), "dog dog dog\ndog dog bird\ndog");
    assert_eq!(v.content_revision(), rev + 1, "revision booked once");
}

/// Document with a shown header and footer (Dot PR #28 P2):
/// body, header, and footer each carry matches, so the
/// body count/highlight scope and the Replace All
/// all-story scope provably differ.
fn header_footer_view(
    body: &str,
    header: &str,
    footer: &str,
) -> (DocumentView, StoryRef, StoryRef) {
    use std::sync::Arc;
    use wordcraft_engine::doc::{Block, Paragraph, PartKind};
    let mut doc = Document::from_text(body);
    let hid = doc.add_part(
        PartKind::Header,
        vec![Arc::new(Block::Para(Paragraph::with_text(
            header,
            Default::default(),
        )))],
    );
    doc.last_section.headers.default = Some(hid);
    let fid = doc.add_part(
        PartKind::Footer,
        vec![Arc::new(Block::Para(Paragraph::with_text(
            footer,
            Default::default(),
        )))],
    );
    doc.last_section.footers.default = Some(fid);
    let mut v = DocumentView::from_session(Session::new(doc), "hf".into());
    nav(&mut v, "caret.docStart", false);
    (v, StoryRef::Part(hid), StoryRef::Part(fid))
}

fn story_text(v: &DocumentView, story: StoryRef) -> String {
    v.session.doc.plain_text(story).trim().to_string()
}

#[test]
fn find_total_counts_header_footer_and_replace_all_matches_it_one_undo() {
    // Body 2 + header 3 + footer 1 = 6 in Replace All scope.
    let (mut v, header, footer) =
        header_footer_view("cat body cat\ndog", "Cat header cat cat", "cat footer");
    let st = v.find("cat", false).unwrap();
    assert_eq!(st.count, 2, "body count is the highlight scope");
    assert_eq!(st.total, 6, "exact all-story total before Replace All");
    assert_eq!(st.current, Some(0));
    assert_eq!(v.find_match_rects().len(), 2, "only body matches highlight");
    assert!(
        !v.dirty() && !v.can_undo(),
        "counting stories is not an edit"
    );

    // Match case narrows every story, not just the body:
    // body 2 + header 2 + footer 1; "Cat" lives only in the header.
    let st = v.find("cat", true).unwrap();
    assert_eq!((st.count, st.total), (2, 5), "match-case all-story total");
    let st = v.find("Cat", true).unwrap();
    assert_eq!((st.count, st.total), (0, 1), "header-only exact-case match");

    // Refresh recounting must not move the selection.
    v.find("cat", false).unwrap();
    nav(&mut v, "caret.docEnd", false);
    let st = v.find_refresh().unwrap();
    assert_eq!((st.count, st.total, st.current), (2, 6, None));
    assert_eq!(v.paragraph_text(), "dog", "selection unmoved by counting");
    assert!(!v.has_selection());

    // Replace All replaces exactly the total shown beforehand.
    let replaced = v.replace_all("dog").unwrap();
    assert_eq!(replaced, 6, "replaced == pre-shown all-story total");
    assert_eq!(v.find_status().count, 0);
    assert_eq!(v.find_status().total, 0, "no match left in any story");
    assert_eq!(story_text(&v, header), "dog header dog dog");
    assert_eq!(story_text(&v, footer), "dog footer");
    assert_eq!(all_text(&mut v), "dog body dog\ndog");

    // One undo restores body, header, and footer together.
    v.undo().unwrap();
    assert!(!v.can_undo(), "all-story Replace All is one undo step");
    assert_eq!(story_text(&v, header), "Cat header cat cat");
    assert_eq!(story_text(&v, footer), "cat footer");
    assert_eq!(all_text(&mut v), "cat body cat\ndog");
    v.redo().unwrap();
    assert_eq!(story_text(&v, header), "dog header dog dog");
    assert_eq!(story_text(&v, footer), "dog footer");
}

#[test]
fn find_header_only_matches_report_total_not_zero() {
    // Worst silent-edit case: body has no match at all, yet
    // Replace All would change the header. The status must
    // say so, and stepping must not collapse it to 0.
    let (mut v, header, _footer) = header_footer_view("dog bird", "cat cat", "fish");
    let st = v.find("cat", false).unwrap();
    assert_eq!(st.count, 0, "no body match");
    assert_eq!(st.total, 2, "header matches explicit before Replace All");
    assert_eq!(st.current, None);
    assert!(v.find_match_rects().is_empty());
    assert!(!v.has_selection(), "no body match: selection stands");
    assert!(!v.dirty() && !v.can_undo());

    let st = v.find_next().unwrap();
    assert_eq!((st.count, st.total), (0, 2), "next keeps the total");
    let st = v.find_previous().unwrap();
    assert_eq!((st.count, st.total), (0, 2), "previous keeps the total");

    assert_eq!(v.replace_all("dog").unwrap(), 2, "exactly the shown total");
    assert_eq!(story_text(&v, header), "dog dog");
    v.undo().unwrap();
    assert!(!v.can_undo(), "one undo step");
    assert_eq!(story_text(&v, header), "cat cat", "undo restores header");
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
        err.message.to_lowercase().contains("protect")
            || err.message.to_lowercase().contains("editable")
            || err.message.to_lowercase().contains("read"),
        "refusal names the protection: {err}"
    );
    assert!(
        !err.may_have_landed,
        "refusal is explicit, not text matching"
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

// --- Mixed shown/hidden stories (Dot PR #28 P3) ---

/// One document carrying every story kind at once: shown
/// footnote, endnote, text box, and header beside hidden
/// parts (unreferenced note/box/header, a comment, and
/// first-page/even-page headers whose options are off).
/// The pre-shown Replace All total must count exactly the
/// shown stories — no hidden part may inflate the total or
/// be edited, and no shown note/box may be missed.
#[test]
fn find_total_mixed_notes_textbox_vs_hidden_parts() {
    use std::sync::Arc;
    use wordcraft_engine::doc::para::{InlineObject, NoteKind, ShapeKind};
    use wordcraft_engine::doc::{Block, CharProps, Paragraph, PartKind};

    let para = |text: &str| {
        vec![Arc::new(Block::Para(Paragraph::with_text(
            text,
            Default::default(),
        )))]
    };
    let mut doc = Document::from_text("cat body");
    // Shown stories: footnote 2 + endnote 1 + text box 3 +
    // header 1, plus the body's own 1 = 8 in scope.
    let footnote = doc.add_part(PartKind::Footnote, para("cat foot cat"));
    let endnote = doc.add_part(PartKind::Endnote, para("cat end"));
    let textbox = doc.add_part(PartKind::TextBox, para("cat box cat cat"));
    let header = doc.add_part(PartKind::Header, para("cat head"));
    doc.last_section.headers.default = Some(header);
    // Hidden parts: each carries a match that must neither
    // count toward the total nor change on Replace All.
    let hidden_note = doc.add_part(PartKind::Footnote, para("cat hidden note"));
    let orphan_box = doc.add_part(PartKind::TextBox, para("cat orphan"));
    let comment = doc.add_part(PartKind::Comment, para("cat comment"));
    let removed_header = doc.add_part(PartKind::Header, para("cat removed"));
    let first_header = doc.add_part(PartKind::Header, para("cat first"));
    doc.last_section.headers.first = Some(first_header);
    assert!(!doc.last_section.title_page, "first-page header off");
    let even_header = doc.add_part(PartKind::Header, para("cat even"));
    doc.last_section.headers.even = Some(even_header);
    assert!(!doc.settings.even_odd_headers, "even-page header off");

    // Anchor the shown note/box stories in the body.
    for object in [
        InlineObject::NoteRef {
            kind: NoteKind::Footnote,
            id: footnote,
            custom: String::new(),
        },
        InlineObject::NoteRef {
            kind: NoteKind::Endnote,
            id: endnote,
            custom: String::new(),
        },
        InlineObject::Shape {
            kind: ShapeKind::TextBox,
            w: 144.0,
            h: 72.0,
            fill: None,
            stroke: None,
            stroke_width: 0.75,
            float: Default::default(),
            story: Some(textbox),
            freeform: None,
            effects: Default::default(),
            extra: Default::default(),
        },
    ] {
        doc.insert_object(&Pos::body(0, 0), object, &CharProps::default())
            .unwrap();
    }

    let mut v = DocumentView::from_session(Session::new(doc), "mixed".into());
    nav(&mut v, "caret.docStart", false);
    let st = v.find("cat", false).unwrap();
    assert_eq!(st.count, 1, "body count is the highlight scope");
    assert_eq!(
        st.total, 8,
        "shown total: body 1 + footnote 2 + endnote 1 + box 3 + header 1, hidden parts excluded"
    );
    assert_eq!(v.find_match_rects().len(), 1, "only body highlights");
    assert!(!v.dirty() && !v.can_undo(), "counting is not an edit");

    let replaced = v.replace_all("dog").unwrap();
    assert_eq!(replaced, 8, "replaced == pre-shown shown-story total");
    assert_eq!(story_text(&v, StoryRef::Part(footnote)), "dog foot dog");
    assert_eq!(story_text(&v, StoryRef::Part(endnote)), "dog end");
    assert_eq!(story_text(&v, StoryRef::Part(textbox)), "dog box dog dog");
    assert_eq!(story_text(&v, StoryRef::Part(header)), "dog head");
    // The orphan text box is the one exception to
    // "unchanged": the engine prunes text-box stories no
    // box shows on any edit, so it is gone rather than
    // edited — its match was never counted or replaced.
    assert!(
        matches!(
            story_text(&v, StoryRef::Part(orphan_box)).as_str(),
            "" | "cat orphan"
        ),
        "orphan box pruned or untouched, never replaced"
    );
    for (id, text) in [
        (hidden_note, "cat hidden note"),
        (comment, "cat comment"),
        (removed_header, "cat removed"),
        (first_header, "cat first"),
        (even_header, "cat even"),
    ] {
        assert_eq!(
            story_text(&v, StoryRef::Part(id)),
            text,
            "hidden part {id} unchanged by Replace All"
        );
    }
    assert_eq!(v.find_status().total, 0, "no shown match left");

    // One undo restores every shown story together; the
    // hidden parts were never touched in either direction.
    v.undo().unwrap();
    assert!(!v.can_undo(), "mixed Replace All is one undo step");
    assert_eq!(story_text(&v, StoryRef::Part(footnote)), "cat foot cat");
    assert_eq!(story_text(&v, StoryRef::Part(textbox)), "cat box cat cat");
    assert_eq!(story_text(&v, StoryRef::Part(header)), "cat head");
    assert_eq!(
        story_text(&v, StoryRef::Part(hidden_note)),
        "cat hidden note"
    );
    v.redo().unwrap();
    assert_eq!(story_text(&v, StoryRef::Part(endnote)), "dog end");
    assert_eq!(story_text(&v, StoryRef::Part(comment)), "cat comment");
}

#[test]
fn find_no_match_with_header_keeps_carried_formatting() {
    // Batch 66 (Dot PR #83 P2): counting matches in
    // shown non-body stories parked the live caret
    // in each story for edit.find and restored only
    // the selection — the command run dropped
    // formatting Backspace had carried at the body
    // caret, so a no-match search with a shown
    // header silently ate the waiting style and the
    // replacement typed regular, with no caret move
    // visible. Counting now runs on a scratch
    // session; a successful Find landing stays a
    // committed move that drops the carry.
    let (mut v, _header, _footer) =
        header_footer_view("Alpha beta gamma.", "Header text", "Footer text");
    nav(&mut v, "caret.docStart", false);
    v.toggle_bold().unwrap();
    v.insert_text("B").unwrap();
    v.backspace().unwrap();
    assert!(
        v.session
            .waiting()
            .is_some_and(|props| props.bold == Some(true)),
        "bold waits anchored at the document start"
    );
    let redo = v.can_redo();
    let dirty = v.dirty();
    let st = v.find("zebra", false).unwrap();
    assert_eq!((st.count, st.total), (0, 0), "no match anywhere");
    assert_eq!(v.paragraph_selection_bytes(), (0, 0), "caret unmoved");
    assert_eq!(v.can_redo(), redo, "search keeps redo");
    assert_eq!(v.dirty(), dirty, "search keeps dirty");
    assert!(
        v.session
            .waiting()
            .is_some_and(|props| props.bold == Some(true)),
        "the waiting bold survives the no-match search"
    );
    v.insert_text("X").unwrap();
    nav(&mut v, "caret.left", true);
    assert!(
        v.format_state().bold,
        "typed after the no-match search: bold, as carried"
    );
    // A match still lands as a committed move: the
    // carry left behind drops and does not return.
    let (mut v, _header, _footer) =
        header_footer_view("Alpha beta gamma.", "Header text", "Footer text");
    nav(&mut v, "caret.docStart", false);
    v.toggle_bold().unwrap();
    v.insert_text("B").unwrap();
    v.backspace().unwrap();
    let saved = v.save_selection();
    let st = v.find("beta", false).unwrap();
    assert_eq!(st.count, 1);
    assert_eq!(v.selected_text(), "beta", "match selected");
    assert!(v.restore_selection(&saved));
    assert_eq!(v.paragraph_selection_bytes(), (0, 0));
    assert!(
        v.session.waiting().is_none(),
        "successful Find landing dropped the carry for good"
    );
    v.insert_text("X").unwrap();
    nav(&mut v, "caret.left", true);
    assert!(!v.format_state().bold, "typed after return: regular");
}

#[test]
fn find_preview_total_matches_replace_all_with_preseeded_options() {
    // Batch 66 (Dot PR #83 P2): the engine only
    // updates a find option when it is passed, and
    // find_params omitted the advanced four — a
    // preseeded ignorePunct survived into live
    // body Find and Replace All while the
    // scratch-session header count ran defaults,
    // so the preview could say 1 while Replace
    // All changed 2. The simple route now names
    // every option at its default.
    let (mut v, header, _footer) = header_footer_view("cat body", "ca-t header", "fish");
    v.run(
        "edit.find",
        serde_json::json!({ "text": "cat", "ignorePunct": true }),
    )
    .unwrap();
    let st = v.find("cat", false).unwrap();
    assert_eq!(
        (st.count, st.total),
        (1, 1),
        "ca-t in the header is not a match on this route"
    );
    assert_eq!(v.replace_all("dog").unwrap(), 1, "only the body changes");
    assert_eq!(story_text(&v, header), "ca-t header", "header untouched");
    assert!(
        v.session
            .doc
            .plain_text(StoryRef::Body)
            .contains("dog body"),
        "body replaced"
    );
}
