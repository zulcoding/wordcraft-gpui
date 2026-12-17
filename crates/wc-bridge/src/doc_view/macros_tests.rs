//! Batch 43 tests: macros panel engine
//! (engine `tools.macros` /
//! `tools.recordMacro`) through the bridge
//! API the shell uses. Read honesty (the
//! session store as it stands, reading
//! never mutating, a protected document
//! still listing, macros in no document
//! and no preferences), define honesty
//! (the preset palette only, names
//! checked, replace reported, capacity
//! refused before mutating with a
//! recording's slot reserved), run
//! honesty (whole-row re-verification,
//! the dangerous / unknown / password /
//! over-cap audit refusing before any
//! step, the path-backed audit refusing
//! a recorded file step whole with no
//! path printed, protected refusal
//! whole, landed edits undoing as their
//! commands with navigation and no-op
//! steps booking no undo entry, a
//! partway
//! failure named with the earlier steps
//! standing, the pure outer command's
//! mutation booked), delete honesty, and
//! recording honesty (the toggle gated by
//! intent both ways, captured commands
//! saved whole, a failed command captured
//! as the engine records it, running
//! while recording refused) are all
//! pinned here.

use super::*;

fn view(text: &str) -> DocumentView {
    let mut v = DocumentView::from_session(
        Session::new(wordcraft_engine::doc::Document::from_text(text)),
        "b43".into(),
    );
    v.nav("caret.docStart", false).unwrap();
    v
}

fn body_text(v: &DocumentView) -> String {
    v.session.doc.plain_text(StoryRef::Body)
}

fn select(v: &mut DocumentView, text: &str) {
    let start = body_text(v).find(text).unwrap();
    v.set_paragraph_selection_bytes(start, start + text.len());
    assert!(v.has_selection());
}

fn row(state: &MacrosState, name: &str) -> MacroRow {
    state
        .macros
        .iter()
        .find(|row| row.name == name)
        .unwrap_or_else(|| panic!("no macro {name:?} in {state:?}"))
        .clone()
}

/// A macro as another frontend, a
/// recording, or a hostile define might
/// have left it in the session store.
fn foreign(v: &mut DocumentView, name: &str, steps: Vec<(&str, serde_json::Value)>) {
    v.session.macros.insert(
        name.to_string(),
        steps
            .into_iter()
            .map(|(command, params)| (command.to_string(), params))
            .collect(),
    );
}

#[test]
fn read_lists_session_macros_without_mutating() {
    let mut v = view("Body text");
    v.define_macro("Emphasis", &[MacroPreset::Bold, MacroPreset::AlignCenter])
        .unwrap();
    foreign(
        &mut v,
        "Greeting",
        vec![("text.insert", serde_json::json!({ "text": "Hi " }))],
    );
    select(&mut v, "Body");
    let revision = v.content_revision();
    let selection = v.paragraph_selection_bytes();
    let state = v.macros_state().unwrap();
    // Name order, steps whole, nothing
    // blocked, no recording standing.
    assert_eq!(state.macros.len(), 2);
    assert_eq!(state.macros[0].name, "Emphasis");
    assert_eq!(state.macros[1].name, "Greeting");
    assert_eq!(state.recording, None);
    let emphasis = row(&state, "Emphasis");
    assert_eq!(emphasis.steps.len(), 2);
    assert_eq!(emphasis.steps[0].command, "format.bold");
    assert_eq!(emphasis.steps[0].params, serde_json::json!({}));
    assert_eq!(emphasis.blocked, None);
    // Reading is pure, and defining booked
    // no edit either: no revision, dirty,
    // undo, or selection move.
    assert_eq!(v.content_revision(), revision);
    assert!(!v.dirty());
    assert!(!v.can_undo());
    assert_eq!(v.paragraph_selection_bytes(), selection);
    // Session-only, stated exactly: the
    // macros stand in no document — a new
    // session over the same document
    // carries none — and in no preferences
    // record.
    let reopened =
        DocumentView::from_session(Session::new(v.session.doc.clone()), "b43-reopened".into());
    assert!(reopened.macros_state().unwrap().macros.is_empty());
    let prefs = serde_json::to_string(&v.preferences_snapshot()).unwrap();
    assert!(!prefs.contains("Emphasis"), "macros save nowhere: {prefs}");
    // A protected document still lists.
    v.session.doc.settings.protection = Some("readOnly".into());
    assert_eq!(v.macros_state().unwrap().macros.len(), 2);
}

#[test]
fn define_from_palette_replaces_and_checks_names() {
    let mut v = view("Body text");
    let report = v
        .define_macro("  Emphasis  ", &[MacroPreset::Bold])
        .unwrap();
    assert_eq!(report.name, "Emphasis", "the trimmed name is stored");
    assert_eq!(report.steps, 1);
    assert!(!report.replaced);
    let report = v
        .define_macro("Emphasis", &[MacroPreset::Italic, MacroPreset::Justify])
        .unwrap();
    assert!(report.replaced, "replacing a standing name says so");
    let state = v.macros_state().unwrap();
    assert_eq!(state.macros.len(), 1);
    assert_eq!(row(&state, "Emphasis").steps.len(), 2);
    // Unusable names and an empty palette
    // refuse before anything runs.
    for err in [
        v.define_macro("", &[MacroPreset::Bold]).unwrap_err(),
        v.define_macro("   ", &[MacroPreset::Bold]).unwrap_err(),
        v.define_macro("Bad\u{7}name", &[MacroPreset::Bold])
            .unwrap_err(),
        v.define_macro(&"x".repeat(256), &[MacroPreset::Bold])
            .unwrap_err(),
        v.define_macro("Empty", &[]).unwrap_err(),
        v.define_macro("Huge", &vec![MacroPreset::Bold; MAX_MACRO_STEPS + 1])
            .unwrap_err(),
    ] {
        assert!(err.contains("nothing changed"), "{err}");
    }
    assert_eq!(v.macros_state().unwrap().macros.len(), 1);
    assert!(!v.dirty());
    assert!(!v.can_undo());
}

#[test]
fn preset_macro_runs_toggles_and_books_the_mutation() {
    let mut v = view("Body text");
    v.define_macro(
        "Emphasis",
        &[
            MacroPreset::Bold,
            MacroPreset::Italic,
            MacroPreset::AlignCenter,
        ],
    )
    .unwrap();
    select(&mut v, "Body");
    let revision = v.content_revision();
    let macro_row = row(&v.macros_state().unwrap(), "Emphasis");
    let report = v.run_macro(&macro_row).unwrap();
    assert_eq!(report.name, "Emphasis");
    assert_eq!(report.steps, 3);
    // The steps landed, and the bridge
    // booked the mutation the pure outer
    // command made: revision moved, the
    // document stands changed.
    let format = v.format_state();
    assert!(format.bold && format.italic, "{format:?}");
    assert_eq!(v.alignment(), Alignment::Center);
    assert!(v.content_revision() > revision);
    assert!(v.dirty());
    assert!(v.edits_since_save() > 0);
    // The preset steps are the toggle
    // button commands, as recording those
    // clicks would capture: running the
    // macro again toggles them back.
    select(&mut v, "Body");
    let macro_row = row(&v.macros_state().unwrap(), "Emphasis");
    v.run_macro(&macro_row).unwrap();
    let format = v.format_state();
    assert!(!format.bold && !format.italic, "{format:?}");
    assert_eq!(v.alignment(), Alignment::Left);
}

#[test]
fn landed_edits_undo_as_their_commands() {
    let mut v = view("Body");
    foreign(
        &mut v,
        "InsertAndCenter",
        vec![
            ("text.insert", serde_json::json!({ "text": "A" })),
            ("para.alignCenter", serde_json::json!({})),
        ],
    );
    let macro_row = row(&v.macros_state().unwrap(), "InsertAndCenter");
    v.run_macro(&macro_row).unwrap();
    assert_eq!(body_text(&v).trim(), "ABody");
    assert_eq!(v.alignment(), Alignment::Center);
    // A macro is not one undo step: the
    // first undo takes the last landed
    // edit alone, as that command undoes
    // by hand, and the inserted text
    // stands.
    v.undo().unwrap();
    assert_eq!(v.alignment(), Alignment::Left);
    assert_eq!(body_text(&v).trim(), "ABody");
    v.undo().unwrap();
    assert_eq!(body_text(&v).trim(), "Body");
}

#[test]
fn stale_rows_refuse_run_and_delete() {
    let mut v = view("Body text");
    v.define_macro("Emphasis", &[MacroPreset::Bold]).unwrap();
    let stale = row(&v.macros_state().unwrap(), "Emphasis");
    // The macro is redefined under the
    // shown row: same name, other steps.
    v.define_macro("Emphasis", &[MacroPreset::Italic]).unwrap();
    select(&mut v, "Body");
    for err in [
        v.run_macro(&stale).unwrap_err(),
        v.delete_macro(&stale).unwrap_err(),
    ] {
        assert!(err.contains("no longer stands as shown"), "{err}");
    }
    assert!(!v.format_state().bold, "the stale run landed nothing");
    assert!(!v.format_state().italic, "the stale run landed nothing");
    // A row whose name stands nowhere
    // refuses the same way — the engine's
    // delete of it would silently succeed.
    let ghost = MacroRow {
        name: "Ghost".into(),
        steps: Vec::new(),
        blocked: None,
    };
    assert!(v.run_macro(&ghost).unwrap_err().contains("nothing ran"));
    assert!(
        v.delete_macro(&ghost)
            .unwrap_err()
            .contains("nothing deleted")
    );
    // The standing row runs and deletes.
    let standing = row(&v.macros_state().unwrap(), "Emphasis");
    v.run_macro(&standing).unwrap();
    assert!(v.format_state().italic);
    let standing = row(&v.macros_state().unwrap(), "Emphasis");
    v.delete_macro(&standing).unwrap();
    assert!(v.macros_state().unwrap().macros.is_empty());
}

#[test]
fn dangerous_unknown_and_password_steps_block_the_run() {
    let mut v = view("Body text");
    type Case = (
        &'static str,
        Vec<(&'static str, serde_json::Value)>,
        &'static str,
    );
    let cases: Vec<Case> = vec![
        (
            "Recursive",
            vec![("tools.macros", serde_json::json!({ "run": "Recursive" }))],
            "tools.macros",
        ),
        (
            "ToggleRecording",
            vec![("tools.recordMacro", serde_json::json!({}))],
            "tools.recordMacro",
        ),
        (
            "Undoer",
            vec![("edit.undo", serde_json::json!({}))],
            "edit.undo",
        ),
        (
            "Repeater",
            vec![("edit.repeat", serde_json::json!({}))],
            "edit.repeat",
        ),
        (
            "Filer",
            vec![("file.options", serde_json::json!({ "units": "points" }))],
            "file.options",
        ),
        (
            "Tooler",
            vec![("tools.autocorrect", serde_json::json!({ "enabled": false }))],
            "tools.autocorrect",
        ),
        (
            "Defaulter",
            vec![("format.setDefault", serde_json::json!({}))],
            "format.setDefault",
        ),
        (
            "Unprotector",
            vec![("review.restrict", serde_json::json!({ "stop": true }))],
            "review.restrict",
        ),
        (
            "Unknown",
            vec![("nope.nope", serde_json::json!({}))],
            "not a command",
        ),
        (
            "Passworded",
            vec![(
                "text.insert",
                serde_json::json!({ "text": "x", "nested": { "password": "hunter2" } }),
            )],
            "password",
        ),
        (
            // A safe step before the dangerous
            // one: the audit refuses whole, so
            // the safe step lands nothing.
            "Mixed",
            vec![
                ("text.insert", serde_json::json!({ "text": "A" })),
                ("edit.undo", serde_json::json!({})),
            ],
            "step 2",
        ),
    ];
    for (name, steps, _) in &cases {
        foreign(&mut v, name, steps.clone());
    }
    let state = v.macros_state().unwrap();
    for (name, _, needle) in &cases {
        let macro_row = row(&state, name);
        let blocked = macro_row
            .blocked
            .clone()
            .unwrap_or_else(|| panic!("{name} stands blocked"));
        assert!(blocked.contains(needle), "{name}: {blocked}");
        assert!(
            !blocked.contains("hunter2"),
            "a refusal never prints a parameter: {blocked}"
        );
        let err = v.run_macro(&macro_row).unwrap_err();
        assert!(err.contains("nothing ran"), "{name}: {err}");
    }
    assert_eq!(body_text(&v).trim(), "Body text", "nothing landed");
    assert!(!v.dirty());
    assert!(!v.can_undo());
    // Blocked macros still delete.
    let mixed = row(&v.macros_state().unwrap(), "Mixed");
    v.delete_macro(&mixed).unwrap();
    assert!(
        !v.macros_state()
            .unwrap()
            .macros
            .iter()
            .any(|row| row.name == "Mixed")
    );
}

#[test]
fn over_cap_macros_list_and_delete_but_do_not_run() {
    let mut v = view("Body text");
    foreign(
        &mut v,
        "Endless",
        vec![("format.bold", serde_json::json!({})); MAX_MACRO_STEPS + 1],
    );
    foreign(
        &mut v,
        "Verbose",
        vec![(
            "text.insert",
            serde_json::json!({ "text": "x".repeat(MAX_MACRO_PARAMS_BYTES + 1) }),
        )],
    );
    let state = v.macros_state().unwrap();
    assert_eq!(state.macros.len(), 2, "over-cap macros still list");
    for name in ["Endless", "Verbose"] {
        let macro_row = row(&state, name);
        assert!(macro_row.blocked.is_some(), "{name} stands blocked");
        assert!(v.run_macro(&macro_row).unwrap_err().contains("nothing ran"));
        v.delete_macro(&macro_row).unwrap();
    }
    assert!(v.macros_state().unwrap().macros.is_empty());
    assert_eq!(body_text(&v).trim(), "Body text");
}

#[test]
fn capacity_refuses_before_mutating_and_reserves_the_recording() {
    let mut v = view("Body text");
    for index in 0..MAX_MACROS {
        foreign(&mut v, &format!("Macro{index}"), Vec::new());
    }
    // At the limit a new name refuses for
    // define and record alike, before
    // anything runs; replacing stands.
    assert!(
        v.define_macro("OneMore", &[MacroPreset::Bold])
            .unwrap_err()
            .contains("nothing changed")
    );
    assert!(
        v.start_recording_macro("OneMore")
            .unwrap_err()
            .contains("nothing changed")
    );
    assert_eq!(v.macros_state().unwrap().macros.len(), MAX_MACROS);
    assert_eq!(v.macros_state().unwrap().recording, None);
    v.define_macro("Macro0", &[MacroPreset::Bold]).unwrap();
    // One slot free, a recording under a
    // new name reserves it: defining
    // another new name refuses, so stopping
    // can never overflow the list.
    let first = row(&v.macros_state().unwrap(), "Macro1");
    v.delete_macro(&first).unwrap();
    v.start_recording_macro("Recorded").unwrap();
    assert!(
        v.define_macro("OneMore", &[MacroPreset::Bold])
            .unwrap_err()
            .contains("nothing changed")
    );
    let report = v.stop_recording_macro().unwrap();
    assert_eq!(report.name, "Recorded");
    assert_eq!(v.macros_state().unwrap().macros.len(), MAX_MACROS);
    // Past the limit the list refuses
    // whole, named — never truncated.
    foreign(&mut v, "OneTooMany", Vec::new());
    let err = v.macros_state().unwrap_err();
    assert!(err.contains(&(MAX_MACROS + 1).to_string()), "{err}");
}

#[test]
fn protected_document_refuses_editing_macros_whole() {
    let mut v = view("Body text");
    foreign(
        &mut v,
        "Append",
        vec![
            ("caret.docEnd", serde_json::json!({})),
            ("text.insert", serde_json::json!({ "text": "!" })),
        ],
    );
    foreign(
        &mut v,
        "ToEnd",
        vec![("caret.docEnd", serde_json::json!({}))],
    );
    v.define_macro("Emphasis", &[MacroPreset::Bold]).unwrap();
    v.session.doc.settings.protection = Some("readOnly".into());
    let revision = v.content_revision();
    let selection = v.paragraph_selection_bytes();
    // A macro with a mutating step refuses
    // whole: even its caret step, which
    // the engine would have landed before
    // the guard refused the edit, does
    // not move.
    let append = row(&v.macros_state().unwrap(), "Append");
    let err = v.run_macro(&append).unwrap_err();
    assert!(err.contains("protected"), "{err}");
    assert!(err.contains("nothing ran"), "{err}");
    assert_eq!(v.paragraph_selection_bytes(), selection);
    assert_eq!(body_text(&v).trim(), "Body text");
    // A caret-only macro still runs there
    // and books no edit.
    let to_end = row(&v.macros_state().unwrap(), "ToEnd");
    v.run_macro(&to_end).unwrap();
    assert!(v.paragraph_selection_bytes().0 > selection.0);
    assert_eq!(v.content_revision(), revision);
    assert!(!v.dirty());
    // The session store acts stand: define,
    // delete, record, and stop are the
    // session's, not the document's.
    v.define_macro("SessionOnly", &[MacroPreset::Italic])
        .unwrap();
    let session_only = row(&v.macros_state().unwrap(), "SessionOnly");
    v.delete_macro(&session_only).unwrap();
    v.start_recording_macro("Quiet").unwrap();
    let report = v.stop_recording_macro().unwrap();
    assert_eq!(report.steps, 0);
    assert_eq!(v.content_revision(), revision);
    assert!(!v.dirty());
}

#[test]
fn partway_failure_names_the_steps_that_stand() {
    let mut v = view("Body");
    foreign(
        &mut v,
        "Fragile",
        vec![
            ("text.insert", serde_json::json!({ "text": "A" })),
            ("para.align", serde_json::json!({ "value": "sideways" })),
            ("text.insert", serde_json::json!({ "text": "B" })),
        ],
    );
    let revision = v.content_revision();
    let fragile = row(&v.macros_state().unwrap(), "Fragile");
    let err = v.run_macro(&fragile).unwrap_err();
    assert!(err.contains("stopped"), "{err}");
    assert!(err.contains("steps before the failure stand"), "{err}");
    assert!(
        !err.contains("sideways"),
        "the engine error never quotes a recorded parameter: {err}"
    );
    assert!(
        !v.session.status.contains("sideways"),
        "nor does the status the run left: {}",
        v.session.status
    );
    // What reports instead is structured:
    // the safe category and the step
    // commands, in the error and in the
    // status alike — never engine text.
    assert!(err.contains("category: bad parameters"), "{err}");
    assert!(
        err.contains("step commands: text.insert, para.align"),
        "{err}"
    );
    assert!(
        v.session.status.contains("category: bad parameters"),
        "{}",
        v.session.status
    );
    assert!(
        v.session
            .status
            .contains("step commands: text.insert, para.align"),
        "{}",
        v.session.status
    );
    // The first step stands, the third
    // never ran, and the mutation the
    // landed step made is booked despite
    // the error.
    assert_eq!(body_text(&v).trim(), "ABody");
    assert!(v.content_revision() > revision);
    assert!(v.dirty());
    v.undo().unwrap();
    assert_eq!(body_text(&v).trim(), "Body");
}

#[test]
fn a_recorded_two_character_bookmark_link_failure_names_no_bookmark() {
    // Dot PR #60 P2 exactly: the recorded
    // parameter is a two-character bookmark
    // name, below the old redaction's
    // three-character floor, and the engine
    // quotes it back transformed (`#Qz` /
    // "no bookmark `Qz`") when the bookmark
    // is gone. No substring redaction
    // promises to catch that, so the
    // displayed error and the engine status
    // left carry the safe category and the
    // command identity instead — and omit
    // the name.
    let mut v = view("Alpha beta gamma.");
    v.set_paragraph_selection_bytes(6, 10);
    v.add_bookmark("Qz").unwrap();
    v.set_paragraph_selection_bytes(0, 5);
    v.start_recording_macro("LinkToMark").unwrap();
    v.insert_link(&LinkDestination::Bookmark("Qz".into()), None)
        .unwrap();
    let report = v.stop_recording_macro().unwrap();
    assert_eq!(report.steps, 1);
    assert_eq!(report.blocked, None);
    let recorded = row(&v.macros_state().unwrap(), "LinkToMark");
    assert_eq!(recorded.steps[0].command, "insert.link");
    assert_eq!(
        recorded.steps[0].params,
        serde_json::json!({ "bookmark": "Qz" })
    );
    // The bookmark goes away; the recorded
    // link step now fails on replay.
    v.delete_bookmark("Qz").unwrap();
    v.set_paragraph_selection_bytes(11, 16);
    // Even a status already quoting the
    // name does not survive the run act.
    v.session.status = "no bookmark `Qz`".into();
    let err = v.run_macro(&recorded).unwrap_err();
    assert!(err.contains("stopped"), "{err}");
    assert!(err.contains("category: bad parameters"), "{err}");
    assert!(err.contains("step commands: insert.link"), "{err}");
    assert!(!err.contains("Qz"), "the error omits the name: {err}");
    assert!(
        !v.session.status.contains("Qz"),
        "and so does the engine status left: {}",
        v.session.status
    );
    assert!(
        v.session.status.contains("category: bad parameters"),
        "{}",
        v.session.status
    );
    assert!(
        v.session.status.contains("step commands: insert.link"),
        "{}",
        v.session.status
    );
    assert_eq!(v.link_state(), LinkState::None, "gamma gained no link");
}

#[test]
fn a_transformed_or_quoted_recorded_value_never_reports() {
    // The other half of Dot PR #60 P2: a
    // recorded value the engine quotes back
    // transformed — wrapped in quotes of
    // its own, or case-folded — is not the
    // exact substring a redaction replaces.
    // The structured error and status omit
    // every form of it.
    let mut v = view("Body");
    foreign(
        &mut v,
        "QuotedAlign",
        vec![(
            "para.align",
            serde_json::json!({ "value": "\"ZebraQuoted\"" }),
        )],
    );
    foreign(
        &mut v,
        "FoldedAlign",
        vec![("para.align", serde_json::json!({ "value": "SIDEWAYS" }))],
    );
    for name in ["QuotedAlign", "FoldedAlign"] {
        let macro_row = row(&v.macros_state().unwrap(), name);
        let err = v.run_macro(&macro_row).unwrap_err();
        assert!(err.contains("category: bad parameters"), "{name}: {err}");
        assert!(err.contains("step commands: para.align"), "{name}: {err}");
        for needle in ["ZebraQuoted", "SIDEWAYS", "sideways"] {
            assert!(!err.contains(needle), "{name}: {err}");
            assert!(
                !v.session.status.contains(needle),
                "{name}: {}",
                v.session.status
            );
        }
    }
    assert_eq!(body_text(&v).trim(), "Body");
}

#[test]
fn macro_acts_leave_no_quoting_engine_status() {
    // The audit across the macro acts
    // (Dot PR #60 P2): run, record, stop,
    // define, and delete each leave a safe
    // status written by the bridge, never
    // the engine's — a failing captured
    // command sets the engine status to
    // its quoting message, and no macro
    // act, refused or landed, leaves that
    // or an earlier quoting standing.
    let mut v = view("Body");
    v.session.status = "quoted `secret-value`".into();
    let err = v.stop_recording_macro().unwrap_err();
    assert!(err.contains("no macro is recording"), "{err}");
    assert!(
        !v.session.status.contains("secret-value"),
        "{}",
        v.session.status
    );
    v.session.status = "quoted `secret-value`".into();
    v.start_recording_macro("Fragile").unwrap();
    assert!(
        !v.session.status.contains("secret-value"),
        "{}",
        v.session.status
    );
    // A command that fails while recording
    // is captured, and the engine status
    // quotes its parameter until Stop
    // overwrites it.
    assert!(
        v.run("para.align", serde_json::json!({ "value": "sideways" }))
            .is_err()
    );
    let report = v.stop_recording_macro().unwrap();
    assert_eq!(report.steps, 1);
    assert!(
        !v.session.status.contains("sideways"),
        "stop leaves no quoting status: {}",
        v.session.status
    );
    v.session.status = "quoted `secret-value`".into();
    v.define_macro("Emphasis", &[MacroPreset::Bold]).unwrap();
    assert!(
        !v.session.status.contains("secret-value"),
        "{}",
        v.session.status
    );
    let emphasis = row(&v.macros_state().unwrap(), "Emphasis");
    v.session.status = "quoted `secret-value`".into();
    v.delete_macro(&emphasis).unwrap();
    assert!(
        !v.session.status.contains("secret-value"),
        "{}",
        v.session.status
    );
    // A refused run likewise: the blocked
    // row's refusal is safe, and the
    // status it leaves is the bridge's.
    foreign(
        &mut v,
        "Picture",
        vec![(
            "insert.picture",
            serde_json::json!({ "path": "/home/someone/secret-value.png" }),
        )],
    );
    let picture = row(&v.macros_state().unwrap(), "Picture");
    v.session.status = "quoted `secret-value`".into();
    assert!(v.run_macro(&picture).is_err());
    assert!(
        !v.session.status.contains("secret-value"),
        "{}",
        v.session.status
    );
}

#[test]
fn recording_captures_commands_and_saves_them_whole() {
    let mut v = view("Body");
    let report = v.start_recording_macro("Greeting").unwrap();
    assert!(!report.replaced);
    let state = v.macros_state().unwrap();
    assert_eq!(
        state.recording,
        Some(MacroRecording {
            name: "Greeting".into(),
            steps: 0
        })
    );
    v.nav("caret.docEnd", false).unwrap();
    v.insert_text("Hi ").unwrap();
    v.toggle_bold().unwrap();
    let state = v.macros_state().unwrap();
    assert_eq!(state.recording.as_ref().unwrap().steps, 3);
    let report = v.stop_recording_macro().unwrap();
    assert_eq!(report.name, "Greeting");
    assert_eq!(report.steps, 3);
    assert!(!report.replaced);
    assert_eq!(report.blocked, None);
    let greeting = row(&v.macros_state().unwrap(), "Greeting");
    let commands: Vec<&str> = greeting
        .steps
        .iter()
        .map(|step| step.command.as_str())
        .collect();
    assert_eq!(commands, ["caret.docEnd", "text.insert", "format.bold"]);
    // Running it replays the captured
    // commands at the caret as it stands.
    v.nav("caret.docStart", false).unwrap();
    let greeting = row(&v.macros_state().unwrap(), "Greeting");
    v.run_macro(&greeting).unwrap();
    assert_eq!(body_text(&v).trim(), "BodyHi Hi");
    // Recording over a standing name
    // replaces it, and both reports say so.
    let report = v.start_recording_macro("Greeting").unwrap();
    assert!(report.replaced);
    let report = v.stop_recording_macro().unwrap();
    assert!(report.replaced);
    assert_eq!(report.steps, 0, "an empty recording saves empty");
    // Running the empty macro changes
    // nothing and books nothing.
    let revision = v.content_revision();
    let greeting = row(&v.macros_state().unwrap(), "Greeting");
    let report = v.run_macro(&greeting).unwrap();
    assert_eq!(report.steps, 0);
    assert_eq!(v.content_revision(), revision);
}

#[test]
fn recording_toggle_is_gated_by_intent_both_ways() {
    let mut v = view("Body text");
    // Stop with nothing recording refuses
    // — the engine toggle would start
    // recording a default-named macro.
    let err = v.stop_recording_macro().unwrap_err();
    assert!(err.contains("no macro is recording"), "{err}");
    assert_eq!(v.macros_state().unwrap().recording, None);
    assert!(v.macros_state().unwrap().macros.is_empty());
    // Start while recording refuses and
    // leaves the standing recording whole
    // — the toggle would stop and save it.
    v.start_recording_macro("First").unwrap();
    v.insert_text("A").unwrap();
    let err = v.start_recording_macro("Second").unwrap_err();
    assert!(err.contains("already recording"), "{err}");
    let state = v.macros_state().unwrap();
    assert_eq!(state.recording.as_ref().unwrap().name, "First");
    assert_eq!(state.recording.as_ref().unwrap().steps, 1);
    // Running a macro while recording
    // refuses: its steps would be captured
    // into the recording.
    v.define_macro("Emphasis", &[MacroPreset::Bold]).unwrap();
    let emphasis = row(&v.macros_state().unwrap(), "Emphasis");
    let err = v.run_macro(&emphasis).unwrap_err();
    assert!(err.contains("recording"), "{err}");
    assert_eq!(
        v.macros_state().unwrap().recording.as_ref().unwrap().steps,
        1,
        "the refused run captured nothing"
    );
    // Defining while recording is not
    // captured either: the macro commands
    // never record themselves.
    let report = v.stop_recording_macro().unwrap();
    assert_eq!(report.steps, 1);
    let first = row(&v.macros_state().unwrap(), "First");
    assert_eq!(first.steps[0].command, "text.insert");
}

#[test]
fn a_failed_command_is_captured_as_the_engine_records_it() {
    // The engine notes a command for
    // recording before it runs, so a
    // command that fails after dispatch
    // stands in the recording and fails
    // again on run — stated, not hidden.
    let mut v = view("Body");
    v.start_recording_macro("Fragile").unwrap();
    assert!(
        v.run("para.align", serde_json::json!({ "value": "sideways" }))
            .is_err()
    );
    let report = v.stop_recording_macro().unwrap();
    assert_eq!(report.steps, 1);
    let fragile = row(&v.macros_state().unwrap(), "Fragile");
    assert_eq!(fragile.steps[0].command, "para.align");
    assert_eq!(fragile.blocked, None);
    let err = v.run_macro(&fragile).unwrap_err();
    assert!(err.contains("stopped"), "{err}");
    assert_eq!(body_text(&v).trim(), "Body");
}

#[test]
fn path_backed_steps_block_the_run_without_printing_the_path() {
    // The audit enumeration (Dot PR #60
    // P2): every registered command whose
    // spec or handler reads or writes a
    // file by a recorded path, judged by
    // effect and parameters, not prefix —
    // plus the generic path-shaped key a
    // later command might carry, nested
    // included. A safe edit stands before
    // each: the refusal is whole, so it
    // lands nothing.
    let secret = "/home/someone/private/secret-file.docx";
    let mut v = view("Body text");
    type Case = (&'static str, &'static str, serde_json::Value);
    let cases: Vec<Case> = vec![
        (
            "Picture",
            "insert.picture",
            serde_json::json!({ "path": secret }),
        ),
        (
            "PictureWithData",
            "insert.picture",
            serde_json::json!({ "path": secret, "data": "aGVsbG8=" }),
        ),
        (
            "ChangePicture",
            "picture.change",
            serde_json::json!({ "path": secret }),
        ),
        (
            "TextFromFile",
            "insert.textFromFile",
            serde_json::json!({ "path": secret }),
        ),
        (
            "Object",
            "insert.object",
            serde_json::json!({ "path": secret }),
        ),
        (
            "CopyStyles",
            "styles.copyFrom",
            serde_json::json!({ "path": secret, "styles": ["Normal"] }),
        ),
        (
            "Organizer",
            "styles.organizer",
            serde_json::json!({ "path": secret }),
        ),
        (
            "Recipients",
            "mailings.recipients",
            serde_json::json!({ "path": secret }),
        ),
        (
            "FinishMerge",
            "mailings.finish",
            serde_json::json!({ "path": secret }),
        ),
        (
            "Compare",
            "review.compare",
            serde_json::json!({ "path": secret }),
        ),
        (
            "CompareOriginal",
            "review.combine",
            serde_json::json!({ "text": "x", "original": secret }),
        ),
        (
            "ImportSources",
            "references.sources",
            serde_json::json!({ "import": secret }),
        ),
        ("AddFont", "font.add", serde_json::json!({ "path": secret })),
        (
            "AttachTemplate",
            "tools.attachTemplate",
            serde_json::json!({ "path": secret }),
        ),
        (
            "UpdateStyles",
            "tools.updateStyles",
            serde_json::json!({ "path": secret }),
        ),
        (
            "ListTemplates",
            "file.listTemplates",
            serde_json::json!({ "dir": secret }),
        ),
        (
            "OpenFile",
            "file.open",
            serde_json::json!({ "path": secret }),
        ),
        (
            "SaveAs",
            "file.saveAs",
            serde_json::json!({ "path": secret }),
        ),
        (
            "DictionaryOption",
            "file.options",
            serde_json::json!({ "customDictionary": secret }),
        ),
        // Whole-effect commands: no path
        // parameter, a file or preference
        // effect all the same.
        (
            "AddWord",
            "review.addToDictionary",
            serde_json::json!({ "word": "zebra" }),
        ),
        (
            "InstallPack",
            "proof.installPack",
            serde_json::json!({ "locale": "nl" }),
        ),
        (
            "RemovePack",
            "proof.removePack",
            serde_json::json!({ "locale": "nl" }),
        ),
        (
            "RefreshPacks",
            "proof.packs",
            serde_json::json!({ "refresh": true }),
        ),
        (
            "RemoveFont",
            "font.remove",
            serde_json::json!({ "family": "Zebra" }),
        ),
        (
            "PreferredLanguage",
            "review.language.preferred",
            serde_json::json!({ "lang": "nl-NL" }),
        ),
        // A hyperlink to a local file is a
        // path, however it is spelled.
        (
            "FileLink",
            "insert.link",
            serde_json::json!({ "url": format!("file://{secret}") }),
        ),
        (
            "BarePathLink",
            "insert.link",
            serde_json::json!({ "url": secret }),
        ),
        (
            "DriveLink",
            "insert.link",
            serde_json::json!({ "url": "C:\\private\\secret-file.docx" }),
        ),
        // Every other local path form and
        // every other scheme refuses too:
        // the allowed hyperlink forms are
        // validated explicitly (Dot PR #60
        // P3), so a directory-relative,
        // parent, home, or protocol-relative
        // address and a `tel:` / `data:`
        // scheme stand refused beside the
        // plain relative filename that runs.
        (
            "DirectoryLink",
            "insert.link",
            serde_json::json!({ "url": "folder/secret-file.docx" }),
        ),
        (
            "ParentLink",
            "insert.link",
            serde_json::json!({ "url": "../secret-file.docx" }),
        ),
        (
            "DotSlashLink",
            "insert.link",
            serde_json::json!({ "url": "./secret-file.docx" }),
        ),
        (
            "HomeLink",
            "insert.link",
            serde_json::json!({ "url": "~/secret-file.docx" }),
        ),
        (
            "ProtocolRelativeLink",
            "insert.link",
            serde_json::json!({ "url": "//example.com/secret-file.docx" }),
        ),
        (
            "TelLink",
            "insert.link",
            serde_json::json!({ "url": "tel:+31-20-123-4567" }),
        ),
        (
            "DataLink",
            "insert.link",
            serde_json::json!({ "url": "data:text/plain,secret-file" }),
        ),
        // A percent-encoded separator or dot
        // segment is a directory wearing one
        // filename's spelling (batch 44, Dot
        // PR #60 P3): judged decoded, it
        // refuses like the spelled-out path.
        // A malformed escape refuses too —
        // no decoder could read it the same
        // way twice.
        (
            "EncodedSlashLink",
            "insert.link",
            serde_json::json!({ "url": "folder%2Fsecret-file.docx" }),
        ),
        (
            "EncodedBackslashLink",
            "insert.link",
            serde_json::json!({ "url": "folder%5Csecret-file.docx" }),
        ),
        (
            "EncodedParentLink",
            "insert.link",
            serde_json::json!({ "url": "a%2e%2e%2Fsecret-file.docx" }),
        ),
        (
            "EncodedDotsLink",
            "insert.link",
            serde_json::json!({ "url": "a%2e%2e" }),
        ),
        (
            "EncodedDotSegmentLink",
            "insert.link",
            serde_json::json!({ "url": "notes%2e" }),
        ),
        (
            "MalformedEscapeLink",
            "insert.link",
            serde_json::json!({ "url": "notes%.docx" }),
        ),
        (
            "ShortEscapeLink",
            "insert.link",
            serde_json::json!({ "url": "notes%2.docx" }),
        ),
        (
            "NonHexEscapeLink",
            "insert.link",
            serde_json::json!({ "url": "notes%zz.docx" }),
        ),
        (
            "MalformedSuffixLink",
            "insert.link",
            serde_json::json!({ "url": "notes.docx#part%" }),
        ),
        // The generic rule: a path-shaped
        // string key on a command the
        // enumeration does not name, nested.
        (
            "NestedPath",
            "text.insert",
            serde_json::json!({ "text": "x", "nested": { "path": secret } }),
        ),
        (
            "FolderKey",
            "text.insert",
            serde_json::json!({ "text": "x", "folder": secret }),
        ),
    ];
    for (name, command, params) in &cases {
        foreign(
            &mut v,
            name,
            vec![
                ("text.insert", serde_json::json!({ "text": "A" })),
                (command, params.clone()),
            ],
        );
    }
    let state = v.macros_state().unwrap();
    for (name, command, _) in &cases {
        let macro_row = row(&state, name);
        let blocked = macro_row
            .blocked
            .clone()
            .unwrap_or_else(|| panic!("{name} ({command}) stands blocked"));
        assert!(blocked.contains("step 2"), "{name}: {blocked}");
        assert!(
            !blocked.contains(secret) && !blocked.contains("secret-file"),
            "a refusal never prints the path: {blocked}"
        );
        let err = v.run_macro(&macro_row).unwrap_err();
        assert!(err.contains("nothing ran"), "{name}: {err}");
        assert!(
            !err.contains(secret) && !err.contains("secret-file"),
            "nor does the run error: {err}"
        );
        // A blocked macro still deletes,
        // and deleting prints no path.
        v.delete_macro(&macro_row).unwrap();
    }
    assert_eq!(body_text(&v).trim(), "Body text", "nothing landed");
    assert!(!v.dirty());
    assert!(!v.can_undo());
    assert!(
        !v.session.status.contains("secret-file"),
        "nor does the status: {}",
        v.session.status
    );
}

#[test]
fn content_steps_that_name_no_file_still_run() {
    // The other side of the audit: a web
    // hyperlink is document content, an
    // embedded picture carries its bytes,
    // and a structural path is an array —
    // none reads a file on replay.
    let mut v = view("Body");
    foreign(
        &mut v,
        "WebLink",
        vec![(
            "insert.link",
            serde_json::json!({ "url": "https://example.com/page", "text": "link " }),
        )],
    );
    foreign(
        &mut v,
        "MailLink",
        vec![(
            "insert.link",
            serde_json::json!({ "url": "mailto:someone@example.com", "text": "mail " }),
        )],
    );
    foreign(
        &mut v,
        "Direction",
        vec![("equation.move", serde_json::json!({ "dir": "right" }))],
    );
    // The validated hyperlink forms (Dot
    // PR #60 P3): an in-document anchor
    // and a plain relative document
    // target — one filename, no directory,
    // a fragment allowed — stand stored
    // as document content; replay reads
    // no file for either.
    foreign(
        &mut v,
        "AnchorLink",
        vec![(
            "insert.link",
            serde_json::json!({ "url": "#_top", "text": "top " }),
        )],
    );
    foreign(
        &mut v,
        "PlainRelativeLink",
        vec![(
            "insert.link",
            serde_json::json!({ "url": "quarterly-notes.docx", "text": "notes " }),
        )],
    );
    foreign(
        &mut v,
        "PlainRelativeFragment",
        vec![(
            "insert.link",
            serde_json::json!({ "url": "quarterly-notes.docx#summary", "text": "summary " }),
        )],
    );
    // A valid encoded filename stands
    // (batch 44): `%20` is one filename
    // with a space, encoded — only a
    // decoded separator, colon, control,
    // or dot segment refuses.
    foreign(
        &mut v,
        "EncodedSpaceLink",
        vec![(
            "insert.link",
            serde_json::json!({ "url": "quarterly%20notes.docx", "text": "encoded " }),
        )],
    );
    let state = v.macros_state().unwrap();
    for name in [
        "WebLink",
        "MailLink",
        "Direction",
        "AnchorLink",
        "PlainRelativeLink",
        "PlainRelativeFragment",
        "EncodedSpaceLink",
    ] {
        assert_eq!(row(&state, name).blocked, None, "{name} stands runnable");
    }
    let web = row(&state, "WebLink");
    v.run_macro(&web).unwrap();
    assert!(body_text(&v).contains("link"), "{}", body_text(&v));
    // The plain relative target replays as
    // a stored hyperlink naming that
    // document — nothing is read from
    // disk, and the address stands as
    // recorded.
    let plain = row(&v.macros_state().unwrap(), "PlainRelativeLink");
    v.run_macro(&plain).unwrap();
    assert!(body_text(&v).contains("notes"), "{}", body_text(&v));
    assert_eq!(
        v.link_state(),
        LinkState::One("quarterly-notes.docx".into())
    );
    let anchor = row(&v.macros_state().unwrap(), "AnchorLink");
    v.run_macro(&anchor).unwrap();
    assert_eq!(v.link_state(), LinkState::One("#_top".into()));
    // The encoded filename replays as the
    // stored hyperlink it names, escape
    // and all — nothing is decoded into a
    // path or read from disk.
    let encoded = row(&v.macros_state().unwrap(), "EncodedSpaceLink");
    v.run_macro(&encoded).unwrap();
    assert_eq!(
        v.link_state(),
        LinkState::One("quarterly%20notes.docx".into())
    );
}

#[test]
fn a_recorded_picture_refuses_whole_and_never_rereads_the_file() {
    // Dot PR #60 P2 exactly: record an
    // edit, then a picture inserted from
    // a file. The recording captures the
    // path; replay must refuse before the
    // edit lands, however the file has
    // changed since, and no surface may
    // print the path.
    const PNG_1X1: [u8; 68] = [
        137, 80, 78, 71, 13, 10, 26, 10, 0, 0, 0, 13, 73, 72, 68, 82, 0, 0, 0, 1, 0, 0, 0, 1, 8, 4,
        0, 0, 0, 181, 28, 12, 2, 0, 0, 0, 11, 73, 68, 65, 84, 120, 218, 99, 252, 95, 15, 0, 3, 3,
        2, 0, 239, 162, 167, 91, 0, 0, 0, 0, 73, 69, 78, 68, 174, 66, 96, 130,
    ];
    let dir = std::env::temp_dir().join(format!("wc-macro-picture-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let png = dir.join("private-pixel.png");
    std::fs::write(&png, PNG_1X1).unwrap();
    let path = png.to_str().unwrap().to_string();

    let mut v = view("Body");
    v.start_recording_macro("WithPicture").unwrap();
    v.insert_text("A").unwrap();
    v.insert_image(&png).unwrap();
    let report = v.stop_recording_macro().unwrap();
    assert_eq!(report.steps, 2);
    let blocked = report
        .blocked
        .clone()
        .expect("the saved macro names its run refusal");
    assert!(blocked.contains("insert.picture"), "{blocked}");
    assert!(!blocked.contains(&path), "no path in the report: {blocked}");
    assert!(
        !blocked.contains("private-pixel"),
        "not even the file name: {blocked}"
    );

    // The file changes — then goes away
    // entirely. Neither matters: the run
    // refuses before any step, so the
    // recorded edit lands nothing and no
    // undo entry stands for it.
    std::fs::write(&png, b"changed since recording").unwrap();
    let recorded = row(&v.macros_state().unwrap(), "WithPicture");
    let revision = v.content_revision();
    let err = v.run_macro(&recorded).unwrap_err();
    assert!(err.contains("nothing ran"), "{err}");
    assert!(!err.contains(&path), "no path in the error: {err}");
    assert_eq!(
        body_text(&v).trim(),
        "ABody",
        "the recorded edit did not land again"
    );
    assert_eq!(v.content_revision(), revision);
    std::fs::remove_file(&png).unwrap();
    let recorded = row(&v.macros_state().unwrap(), "WithPicture");
    let err = v.run_macro(&recorded).unwrap_err();
    assert!(err.contains("nothing ran"), "{err}");
    assert!(!err.contains("private-pixel"), "{err}");
    assert_eq!(body_text(&v).trim(), "ABody");
    assert!(
        !v.session.status.contains("private-pixel"),
        "no path in the status: {}",
        v.session.status
    );
    // One undo takes the picture the
    // recording itself inserted, the next
    // the typed edit — the refused runs
    // booked nothing between them.
    v.undo().unwrap();
    v.undo().unwrap();
    assert_eq!(body_text(&v).trim(), "Body");
    assert!(!v.can_undo());
    // And it still deletes.
    let recorded = row(&v.macros_state().unwrap(), "WithPicture");
    v.delete_macro(&recorded).unwrap();
    std::fs::remove_dir_all(&dir).ok();
}

#[test]
fn navigation_and_no_op_steps_book_no_undo_entry() {
    // The undo wording, pinned (Dot PR #60
    // P3): a caret step and a step that
    // changes nothing book no undo entry;
    // the edit between them undoes as the
    // command it was, and then no undo
    // stands.
    let mut v = view("Body");
    foreign(
        &mut v,
        "MoveDeleteType",
        vec![
            ("caret.docStart", serde_json::json!({})),
            // Backspace at the document start
            // deletes nothing: a mutating
            // command that changes nothing.
            ("text.backspace", serde_json::json!({})),
            ("caret.docEnd", serde_json::json!({})),
            ("text.insert", serde_json::json!({ "text": "!" })),
            ("caret.docStart", serde_json::json!({})),
        ],
    );
    let macro_row = row(&v.macros_state().unwrap(), "MoveDeleteType");
    v.run_macro(&macro_row).unwrap();
    assert_eq!(body_text(&v).trim(), "Body!");
    v.undo().unwrap();
    assert_eq!(body_text(&v).trim(), "Body");
    assert!(
        !v.can_undo(),
        "navigation and the no-op backspace booked no entry"
    );
    // A navigation-only macro books
    // nothing at all.
    let mut v = view("Body text");
    foreign(
        &mut v,
        "ToEnd",
        vec![("caret.docEnd", serde_json::json!({}))],
    );
    let to_end = row(&v.macros_state().unwrap(), "ToEnd");
    v.run_macro(&to_end).unwrap();
    assert!(!v.can_undo());
    assert!(!v.dirty());
}
