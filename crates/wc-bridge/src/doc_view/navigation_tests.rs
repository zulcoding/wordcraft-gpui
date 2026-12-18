//! Batch 33 tests: navigation outline + accessibility
//! checker panel (engine `link.targets` headings /
//! bookmarks and the pure `file.accessibility`
//! report) through the bridge API the shell uses.
//! Heading jumps, current-heading, finding jumps,
//! one-click fixes from the allowlist, stale-row
//! refusals, protected honesty, and the unknown
//! kind / action honesty included.

use super::*;

fn view(text: &str) -> DocumentView {
    let mut v = DocumentView::from_session(
        Session::new(wordcraft_engine::doc::Document::from_text(text)),
        "b33".into(),
    );
    v.nav("caret.docStart", false).unwrap();
    v
}

fn body_text(v: &DocumentView) -> String {
    v.session.doc.plain_text(StoryRef::Body)
}

/// A document with a skipped heading level (H1 then
/// H3), a "click here" link, and a filled 2×2 table
/// with no header row and no alternative text: the
/// engine checker reports headingOrder, linkText,
/// tableHeader, and tableAltText for it.
fn fixture() -> DocumentView {
    let mut v = view("Chapter one\nDeep section\nBody text. click here please.\nTail");
    v.session.doc.core.title = "Report".into();
    v.set_para_style(ParaStyle::Heading1).unwrap();
    v.nav("caret.paraDown", false).unwrap();
    v.set_para_style(ParaStyle::Heading3).unwrap();
    v.nav("caret.paraDown", false).unwrap();
    v.set_paragraph_selection_bytes(11, 21);
    v.insert_link(&LinkDestination::Url("https://example.com".into()), None)
        .unwrap();
    v.nav("caret.docEnd", false).unwrap();
    v.insert_table(2, 2).unwrap();
    for (i, text) in ["Year", "Sales", "2025", "10"].iter().enumerate() {
        if i > 0 {
            v.tab().unwrap();
        }
        v.insert_text(text).unwrap();
    }
    v.nav("caret.docStart", false).unwrap();
    v
}

fn rules(state: &AccessibilityState) -> Vec<&str> {
    state
        .issues
        .iter()
        .map(|issue| issue.rule.as_str())
        .collect()
}

fn index_of(state: &AccessibilityState, rule: &str) -> usize {
    state
        .issues
        .iter()
        .position(|issue| issue.rule == rule)
        .unwrap_or_else(|| panic!("{rule} reported: {:?}", rules(state)))
}

#[test]
fn checker_reports_engine_findings_read_only() {
    let mut v = fixture();
    let content = v.content_revision();
    let dirty = v.dirty();
    let state = v.accessibility_state();
    for rule in ["headingOrder", "linkText", "tableHeader", "tableAltText"] {
        assert!(
            rules(&state).contains(&rule),
            "{rule} in {:?}",
            rules(&state)
        );
    }
    // Severity counts describe the list, errors first
    // as the engine orders them.
    assert_eq!(
        state.total(),
        state.errors + state.warnings + state.tips,
        "counts cover the findings: {state:?}"
    );
    assert!(!state.capped);
    let heading = &state.issues[index_of(&state, "headingOrder")];
    assert_eq!(heading.kind, A11yKind::Warning);
    assert!(
        heading.issue.contains("Heading 3 after Heading 1"),
        "{heading:?}"
    );
    assert!(heading.navigable, "a heading finding stands somewhere");
    assert!(
        heading.action_label.is_none(),
        "no one-click fix is claimed"
    );
    let table = &state.issues[index_of(&state, "tableHeader")];
    assert_eq!(
        table.action_label.as_deref(),
        Some("Repeat Header Rows"),
        "the engine's one-click fix is offered"
    );
    // Reading the report changes nothing.
    assert_eq!(v.content_revision(), content, "checker bumps nothing");
    assert_eq!(v.dirty(), dirty, "checker dirties nothing");
}

#[test]
fn document_wide_findings_are_not_navigable() {
    // No title: the engine's docTitle tip stands
    // nowhere, and its command-shaped fix wording is
    // said in words.
    let mut v = view("Plain body.");
    let state = v.accessibility_state();
    let title = &state.issues[index_of(&state, "docTitle")];
    assert_eq!(title.kind, A11yKind::Tip);
    assert!(!title.navigable);
    assert_eq!(
        title.fix.as_deref(),
        Some("Set a document title in the file properties")
    );
    let index = index_of(&state, "docTitle");
    let shown = state.issues[index].clone();
    let err = v.goto_accessibility_issue(index, &shown).unwrap_err();
    assert!(err.contains("whole document"), "{err}");
    // And it has no one-click fix to run.
    assert!(v.fix_accessibility_issue(index, &shown).is_err());
}

#[test]
fn goto_finding_selects_or_lands_without_dirtying() {
    let mut v = fixture();
    let state = v.accessibility_state();
    let content = v.content_revision();

    // linkText carries a select range: the link text
    // itself is selected.
    let index = index_of(&state, "linkText");
    let shown = state.issues[index].clone();
    assert!(v.goto_accessibility_issue(index, &shown).unwrap());
    assert_eq!(v.selected_text(), "click here");
    assert_eq!(v.content_revision(), content, "jump is pure navigation");

    // headingOrder carries a pos: the caret lands at
    // the skipped heading's start.
    let index = index_of(&state, "headingOrder");
    let shown = state.issues[index].clone();
    assert!(v.goto_accessibility_issue(index, &shown).unwrap());
    assert_eq!(v.paragraph_text(), "Deep section");
    assert_eq!(v.paragraph_selection_bytes(), (0, 0));
    // Landing where the caret already stands moves
    // nothing and says so.
    assert!(!v.goto_accessibility_issue(index, &shown).unwrap());
    assert_eq!(v.content_revision(), content);
}

#[test]
fn one_click_fix_runs_engine_action_and_rechecks() {
    let mut v = fixture();
    let state = v.accessibility_state();
    let before = state.total();
    let index = index_of(&state, "tableHeader");
    let shown = state.issues[index].clone();
    let (label, remaining) = v.fix_accessibility_issue(index, &shown).unwrap();
    assert_eq!(label, "Repeat Header Rows");
    assert_eq!(remaining, before - 1, "the recheck counts what remains");
    let state = v.accessibility_state();
    assert!(
        !rules(&state).contains(&"tableHeader"),
        "header row stands now: {:?}",
        rules(&state)
    );
    // The fix is one undo step, like every edit.
    v.undo().unwrap();
    assert!(rules(&v.accessibility_state()).contains(&"tableHeader"));
}

#[test]
fn stale_finding_row_refuses_and_changes_nothing() {
    let mut v = fixture();
    let state = v.accessibility_state();
    let index = index_of(&state, "tableHeader");
    let shown = state.issues[index].clone();
    // Fix it through a fresh snapshot; the shown row
    // no longer stands at that index.
    v.fix_accessibility_issue(index, &shown).unwrap();
    let content = v.content_revision();
    let text = body_text(&v);
    assert!(v.fix_accessibility_issue(index, &shown).is_err());
    assert!(v.goto_accessibility_issue(index, &shown).is_err());
    assert_eq!(v.content_revision(), content, "stale row bumps nothing");
    assert_eq!(body_text(&v), text, "stale row edits nothing");
    // An index past the end refuses the same way.
    assert!(v.goto_accessibility_issue(999, &shown).is_err());
}

#[test]
fn protected_document_refuses_fix_but_still_checks_and_jumps() {
    let mut v = fixture();
    v.session.doc.settings.protection = Some("readOnly".into());
    let state = v.accessibility_state();
    let index = index_of(&state, "tableHeader");
    let shown = state.issues[index].clone();
    assert!(
        v.fix_accessibility_issue(index, &shown).is_err(),
        "protected fix refused by the engine guard"
    );
    assert!(
        rules(&v.accessibility_state()).contains(&"tableHeader"),
        "nothing was fixed behind the refusal"
    );
    // Checking and jumping are reading, not editing.
    assert!(v.goto_accessibility_issue(index, &shown).unwrap());
    v.session.doc.settings.protection = None;
}

#[test]
fn refused_fix_keeps_carried_formatting_waiting_at_the_caret() {
    // Batch 67 (refusal audit): a one-click fix
    // lands on the finding first — a committed
    // selection move that drops formatting
    // Backspace had carried at the caret left
    // behind — and a protected refusal then
    // restored only the selection, so a click
    // that changed nothing silently ate the
    // waiting style and the next character typed
    // regular. The refusal now rolls back to
    // the snapshot taken before the landing,
    // waiting formatting included; a fix that
    // runs keeps the landing and the drop.
    let mut v = fixture();
    // The plain "Tail" paragraph, clear of the
    // headings (whose style is bold already) and
    // of the table the finding stands on.
    for _ in 0..3 {
        v.nav("caret.paraDown", false).unwrap();
    }
    assert_eq!(v.paragraph_text(), "Tail");
    v.toggle_bold().unwrap();
    v.insert_text("B").unwrap();
    v.backspace().unwrap();
    assert_eq!(v.paragraph_text(), "Tail");
    assert!(
        v.session
            .waiting()
            .is_some_and(|props| props.bold == Some(true)),
        "bold waits anchored at the Tail caret"
    );
    let selection = v.paragraph_selection_bytes();
    let redo = v.can_redo();
    let dirty = v.dirty();
    let undo = v.can_undo();
    let text = body_text(&v);
    // A secondary selection stands beside the
    // primary one (Dot PR #84 P2): the snapshot
    // rollback clears it (and the picked group
    // member, saved on the same lines), so the
    // refusal must stand it back after the
    // rollback, not before.
    v.session.also_selected = vec![Pos::body(0, 0)];
    v.session.doc.settings.protection = Some("readOnly".into());
    let state = v.accessibility_state();
    let index = index_of(&state, "tableHeader");
    let shown = state.issues[index].clone();
    assert!(
        v.fix_accessibility_issue(index, &shown).is_err(),
        "protected fix refused by the engine guard"
    );
    assert!(
        rules(&v.accessibility_state()).contains(&"tableHeader"),
        "nothing was fixed behind the refusal"
    );
    assert_eq!(body_text(&v), text, "refusal edits nothing");
    assert_eq!(
        v.paragraph_text(),
        "Tail",
        "refusal leaves the caret where it found it"
    );
    assert_eq!(v.paragraph_selection_bytes(), selection);
    assert_eq!(v.can_redo(), redo, "refusal keeps redo");
    assert_eq!(v.dirty(), dirty, "refusal keeps dirty");
    assert_eq!(v.can_undo(), undo, "refusal keeps undo");
    assert_eq!(
        v.session.also_selected,
        vec![Pos::body(0, 0)],
        "the secondary selection stands through the refusal"
    );
    assert!(
        v.session
            .waiting()
            .is_some_and(|props| props.bold == Some(true)),
        "the waiting bold survives the refusal"
    );
    v.session.also_selected.clear();
    v.session.doc.settings.protection = None;
    v.insert_text("X").unwrap();
    v.nav("caret.left", true).unwrap();
    assert!(
        v.format_state().bold,
        "typed at the Tail caret after the refusal: bold, as carried"
    );
    assert_eq!(v.paragraph_text(), "XTail");
}

#[test]
fn refused_fix_keeps_autocap_pronoun_continuation() {
    // Batch 68 (Dot PR #84 P3): the AutoCorrect
    // continuation behind an auto-capitalised
    // `I ` — Backspace restores the lowercase
    // `i` the user typed — is engine-private
    // state no snapshot covers. Landing on
    // the finding dropped it, and the snapshot
    // rollback behind a protected refusal
    // cleared what was left, so a click that
    // changed nothing ate the reversal and
    // the Backspace after it left `I` standing.
    // The guard's refusal is now asked for at
    // the finding before the landing commits:
    // no command runs, no snapshot restores,
    // and the reversal survives.
    let mut v = fixture();
    for _ in 0..3 {
        v.nav("caret.paraDown", false).unwrap();
    }
    assert_eq!(v.paragraph_text(), "Tail");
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
    let text = body_text(&v);
    v.session.also_selected = vec![Pos::body(0, 0)];
    v.session.doc.settings.protection = Some("readOnly".into());
    let state = v.accessibility_state();
    let index = index_of(&state, "tableHeader");
    let shown = state.issues[index].clone();
    let err = v.fix_accessibility_issue(index, &shown).unwrap_err();
    assert!(err.contains("protected"), "{err}");
    assert!(
        rules(&v.accessibility_state()).contains(&"tableHeader"),
        "nothing was fixed behind the refusal"
    );
    assert_eq!(body_text(&v), text, "refusal edits nothing");
    assert_eq!(
        v.paragraph_selection_bytes(),
        selection,
        "refusal leaves the caret where it found it"
    );
    assert_eq!(v.can_redo(), redo, "refusal keeps redo");
    assert_eq!(v.dirty(), dirty, "refusal keeps dirty");
    assert_eq!(v.can_undo(), undo, "refusal keeps undo");
    assert_eq!(
        v.session.also_selected,
        vec![Pos::body(0, 0)],
        "the secondary selection stands through the refusal"
    );
    v.session.also_selected.clear();
    v.session.doc.settings.protection = None;
    // The consumer: Backspace over the space
    // after `I` restores the typed lowercase.
    v.backspace().unwrap();
    assert_eq!(
        v.paragraph_text(),
        "iTail",
        "the lowercase-i reversal survives the refused fix"
    );
}

#[test]
fn heading_outline_jump_and_current_heading() {
    let mut v = fixture();
    let targets = v.link_targets();
    assert_eq!(targets.headings.len(), 2, "{targets:?}");
    assert_eq!(
        (targets.headings[0].level, targets.headings[0].text.as_str()),
        (1, "Chapter one")
    );
    assert_eq!(
        (targets.headings[1].level, targets.headings[1].text.as_str()),
        (3, "Deep section")
    );
    let content = v.content_revision();
    // Caret at the top stands under the first heading.
    assert_eq!(v.current_heading_block(), Some(targets.headings[0].block));
    // Jump to the second heading; the outline's
    // current marker follows.
    assert!(v.goto_heading(&targets.headings[1]).unwrap());
    assert_eq!(v.paragraph_text(), "Deep section");
    assert_eq!(v.current_heading_block(), Some(targets.headings[1].block));
    // Jumping again moves nothing; a block that is
    // not a heading refuses instead of landing there.
    assert!(!v.goto_heading(&targets.headings[1]).unwrap());
    // A stale row refuses: same block, but the
    // heading standing there is no longer the one
    // shown (level or text changed), and a block
    // that is no heading at all refuses too.
    let mut stale = targets.headings[1].clone();
    stale.text = "Renamed section".into();
    assert!(v.goto_heading(&stale).is_err());
    stale = targets.headings[1].clone();
    stale.level = 2;
    assert!(v.goto_heading(&stale).is_err());
    stale = targets.headings[1].clone();
    stale.block += 1;
    assert!(v.goto_heading(&stale).is_err());
    stale.block = 999;
    assert!(v.goto_heading(&stale).is_err());
    assert_eq!(v.content_revision(), content, "outline jumps are pure");

    // Before the first heading there is no current
    // heading to claim.
    let mut v = view("Intro\nChapter");
    v.nav("caret.paraDown", false).unwrap();
    v.set_para_style(ParaStyle::Heading1).unwrap();
    v.nav("caret.docStart", false).unwrap();
    assert_eq!(v.current_heading_block(), None);
}

#[test]
fn unknown_kind_and_action_are_never_dressed_up() {
    // A future engine kind stands under its own
    // name, and an action outside the allowlist (or
    // with changed parameters) is not offered as a
    // one-click fix.
    let value = serde_json::json!({
        "ok": false,
        "issues": [
            { "kind": "critical", "rule": "futureRule", "issue": "Something new" },
            {
                "kind": "error", "rule": "altText", "issue": "Missing alternative text",
                "action": { "label": "Delete it", "command": "edit.delete", "params": {} }
            },
            {
                "kind": "error", "rule": "altText", "issue": "Missing alternative text",
                "action": {
                    "label": "Mark as decorative",
                    "command": "object.altText",
                    "params": { "decorative": false }
                }
            },
            { "rule": "malformed" },
            { "kind": "tip" }
        ]
    });
    let state = DocumentView::accessibility_parse(&value);
    assert_eq!(state.total(), 3, "malformed items dropped: {state:?}");
    assert_eq!(state.issues[0].kind, A11yKind::Other("critical".into()));
    assert_eq!(state.issues[0].kind.label(), "critical");
    assert_eq!(state.errors, 2);
    assert_eq!(state.tips, 0, "an unknown kind is not counted as a tip");
    assert!(
        state
            .issues
            .iter()
            .all(|issue| issue.action_label.is_none())
    );
}

#[test]
fn capped_report_says_counts_are_shown_only() {
    let issues: Vec<serde_json::Value> = (0..500)
        .map(|i| serde_json::json!({ "kind": "tip", "rule": "blankParagraphs", "issue": format!("{i}") }))
        .collect();
    let state = DocumentView::accessibility_parse(&serde_json::json!({ "issues": issues }));
    assert_eq!(state.total(), 500);
    assert!(state.capped, "at the engine cap the report may be partial");
    let state = DocumentView::accessibility_parse(&serde_json::json!({ "issues": [] }));
    assert_eq!(state.total(), 0);
    assert!(!state.capped);
}

#[test]
fn finding_past_the_first_page_jumps_and_stale_refuses() {
    // Dot PR #50: findings 31+ were counted but
    // unreachable. The bridge already verifies by
    // absolute index; pin that a finding past the
    // panel's first page (30) jumps to its own
    // place, and that the same row refuses once it
    // no longer stands exactly there.
    let mut text = String::from("click here");
    for _ in 0..34 {
        text.push_str("\nclick here");
    }
    let mut v = view(&text);
    v.session.doc.core.title = "Report".into();
    for i in 0..35 {
        v.nav("caret.docStart", false).unwrap();
        for _ in 0..i {
            v.nav("caret.paraDown", false).unwrap();
        }
        v.set_paragraph_selection_bytes(0, 10);
        v.insert_link(&LinkDestination::Url("https://example.com".into()), None)
            .unwrap();
    }
    let state = v.accessibility_state();
    let link_text: Vec<usize> = state
        .issues
        .iter()
        .enumerate()
        .filter(|(_, issue)| issue.rule == "linkText")
        .map(|(index, _)| index)
        .collect();
    assert!(
        link_text.len() >= 35,
        "35 linkText findings: {:?}",
        rules(&state)
    );
    // The 31st finding overall (index 30, first row
    // of the panel's second page) and the last one
    // both jump and select their own link text.
    for index in [30, state.total() - 1] {
        let shown = state.issues[index].clone();
        assert!(shown.navigable, "finding {index} navigable: {shown:?}");
        v.nav("caret.docStart", false).unwrap();
        assert!(
            v.goto_accessibility_issue(index, &shown).unwrap(),
            "finding {index} jumps"
        );
        assert_eq!(v.selected_text(), "click here", "finding {index} lands");
    }
    // Stale: fix the document out from under the
    // shown row (retitle is not enough — change a
    // link's text so the findings shift), then the
    // same index + snapshot refuses and edits
    // nothing.
    let index = 30;
    let shown = state.issues[index].clone();
    v.nav("caret.docStart", false).unwrap();
    v.set_paragraph_selection_bytes(0, 10);
    v.insert_text("the full report").unwrap();
    let content = v.content_revision();
    let body = body_text(&v);
    assert!(
        v.goto_accessibility_issue(index, &shown).is_err(),
        "stale 31st finding refuses"
    );
    assert!(v.fix_accessibility_issue(index, &shown).is_err());
    assert_eq!(v.content_revision(), content, "stale row bumps nothing");
    assert_eq!(body_text(&v), body, "stale row edits nothing");
}
