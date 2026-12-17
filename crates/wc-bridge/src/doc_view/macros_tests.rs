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
//! step, protected refusal whole, each
//! step its own undo step, a partway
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
fn each_step_is_its_own_undo_step() {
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
    // first undo takes the last step
    // alone, the inserted text stands.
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
