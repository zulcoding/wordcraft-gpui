//! Batch 28 tests: equations panel (engine
//! `insert.equation` / `equation.set` /
//! `equation.display` / `equation.number` /
//! `equation.convert`) through the bridge API the
//! shell uses. Insert (linear, LaTeX, built-in),
//! selection replacement, at-caret targeting,
//! replace/display/number/convert, refusal honesty,
//! protected guard, and `.docx` round-trip included.

use super::*;
use wordcraft_engine::doc::{Document, InlineObject};

fn view(text: &str) -> DocumentView {
    let mut v = DocumentView::from_session(Session::new(Document::from_text(text)), "b28".into());
    v.nav("caret.docStart", false).unwrap();
    v
}

fn body_text(v: &DocumentView) -> String {
    v.session.doc.plain_text(StoryRef::Body)
}

#[test]
fn insert_linear_latex_builtin_and_state() {
    // Inline in text by default (Auto), caret after
    // the equation, state counts it and names it at
    // the caret.
    let mut v = view("Energy:  done.");
    v.set_paragraph_selection_bytes(8, 8);
    let at = v
        .insert_equation("E=mc^2", EquationFormat::Linear, None)
        .unwrap();
    assert!(!at.display, "in text, Auto is inline: {at:?}");
    assert!(!at.linear_form && !at.numbered);
    assert!(at.linear.contains("E=mc"), "linear read back: {at:?}");
    let state = v.equation_state();
    assert_eq!((state.total, state.display), (1, 0), "{state:?}");
    assert_eq!(state.at_caret.as_ref(), Some(&at));
    assert!(
        body_text(&v).contains("Energy: E=mc^2 done."),
        "plain text reads the equation linear: {:?}",
        body_text(&v)
    );
    // Typing continues after the equation, never
    // inside it.
    v.insert_text("!").unwrap();
    assert!(
        body_text(&v).contains("E=mc^2! done."),
        "typed after the equation: {:?}",
        body_text(&v)
    );
    // Backspace removes the typed character, then the
    // equation object itself, as any inline object.
    v.backspace().unwrap();
    v.backspace().unwrap();
    assert_eq!(v.equation_state().total, 0, "backspace deletes it");
    assert!(body_text(&v).contains("Energy:  done."));

    // Display on an empty line by default (Auto);
    // an explicit choice wins either way.
    let mut v = view("\nAfter");
    let at = v
        .insert_equation("a^2+b^2=c^2", EquationFormat::Linear, None)
        .unwrap();
    assert!(at.display, "empty line, Auto is display: {at:?}");
    v.nav("caret.docEnd", false).unwrap();
    let at = v
        .insert_equation("x+1", EquationFormat::Linear, Some(true))
        .unwrap();
    assert!(at.display, "explicit display in text: {at:?}");
    assert_eq!(
        (v.equation_state().total, v.equation_state().display),
        (2, 2)
    );

    // LaTeX input builds the same kind of equation;
    // the linear read-back is the engine's, not the
    // typed LaTeX dressed as linear.
    let mut v = view("Root: ");
    v.nav("caret.end", false).unwrap();
    let at = v
        .insert_equation(r"\frac{-b}{2a}", EquationFormat::Latex, Some(false))
        .unwrap();
    assert!(!at.display);
    assert!(
        at.linear.contains('b') && at.linear.contains("2a"),
        "latex built up: {at:?}"
    );
    assert!(
        !at.linear.contains("\\frac"),
        "linear is not the latex source: {at:?}"
    );

    // Every built-in the panel offers inserts; an
    // unknown id refuses with the selection intact.
    for (id, _label) in EQUATION_BUILTINS {
        let mut v = view("Keep me");
        v.set_paragraph_selection_bytes(0, 4);
        let at = v.insert_builtin_equation(id, Some(false)).unwrap();
        assert!(!at.linear.trim().is_empty(), "{id} builds: {at:?}");
        assert_eq!(v.equation_state().total, 1, "{id}");
        assert!(
            body_text(&v).contains(" me"),
            "{id} replaced only the selection: {:?}",
            body_text(&v)
        );
    }
    let mut v = view("Keep me");
    v.set_paragraph_selection_bytes(0, 4);
    let content = v.content_revision();
    assert!(v.insert_builtin_equation("nope", None).is_err());
    assert_eq!(v.selected_text(), "Keep", "selection intact");
    assert_eq!(v.content_revision(), content, "refusal bumps nothing");
    assert_eq!(body_text(&v), "Keep me");
}

#[test]
fn selection_replacement_undo_and_refusals() {
    // Converting selected text: the selection is
    // replaced by the equation, one undo restores it
    // exactly, redo rebuilds the equation.
    let mut v = view("Before x+1 after");
    v.set_paragraph_selection_bytes(7, 10);
    assert_eq!(v.selected_text(), "x+1");
    v.insert_equation("x+1", EquationFormat::Linear, Some(false))
        .unwrap();
    assert_eq!(v.equation_state().total, 1, "selection became an equation");
    assert_eq!(body_text(&v), "Before x+1 after", "linear reads the same");
    v.undo().unwrap();
    assert_eq!(body_text(&v), "Before x+1 after", "one undo restores");
    assert_eq!(v.equation_state().total, 0);
    v.redo().unwrap();
    assert_eq!(v.equation_state().total, 1, "redo rebuilds");

    // Refusals change nothing: empty, over-long,
    // control characters, and input that parses to
    // no equation at all — the selection it would
    // have replaced stands.
    let mut v = view("Keep me");
    v.set_paragraph_selection_bytes(0, 4);
    let content = v.content_revision();
    for bad in ["", "   ", "x\ny", "x\u{1}y"] {
        assert!(
            v.insert_equation(bad, EquationFormat::Linear, None)
                .is_err(),
            "refused: {bad:?}"
        );
    }
    assert!(
        v.insert_equation(&"x".repeat(501), EquationFormat::Linear, None)
            .is_err(),
        "over-long refused"
    );
    assert!(
        v.insert_equation("}", EquationFormat::Latex, None).is_err(),
        "input that builds nothing refused"
    );
    assert_eq!(body_text(&v), "Keep me", "refusals mutate nothing");
    assert_eq!(v.selected_text(), "Keep", "selection stands");
    assert_eq!(v.content_revision(), content, "refusals bump nothing");
    assert_eq!(v.equation_state().total, 0);

    // Inside a generated list's entries an insert
    // refuses: the next update would delete the
    // equation with the old entries.
    let mut v = view("Smith v. Jones, 123 U.S. 456, held it.");
    v.set_paragraph_selection_bytes(0, "Smith v. Jones".len());
    v.mark_authority_citation("Smith v. Jones, 123 U.S. 456")
        .unwrap();
    v.nav("caret.docStart", false).unwrap();
    v.insert_authorities().unwrap();
    v.nav("caret.docStart", false).unwrap();
    v.nav("caret.paraDown", false).unwrap();
    let content = v.content_revision();
    assert!(
        v.insert_equation("x+1", EquationFormat::Linear, None)
            .is_err(),
        "insert inside entries refused"
    );
    assert!(
        v.insert_builtin_equation("euler", None).is_err(),
        "built-in inside entries refused"
    );
    assert_eq!(v.equation_state().total, 0);
    assert_eq!(v.content_revision(), content, "refusals bump nothing");

    // A protected document refuses insert, replace,
    // display, number, and convert alike.
    let mut v = view("Energy: ");
    v.nav("caret.end", false).unwrap();
    v.insert_equation("E=mc^2", EquationFormat::Linear, Some(false))
        .unwrap();
    v.session.doc.settings.protection = Some("readOnly".into());
    let before = body_text(&v);
    let content = v.content_revision();
    assert!(
        v.insert_equation("x+1", EquationFormat::Linear, None)
            .is_err(),
        "protected insert refused"
    );
    assert!(
        v.replace_equation("x+1", EquationFormat::Linear).is_err(),
        "protected replace refused"
    );
    assert!(v.set_equation_display(true).is_err(), "protected display");
    assert!(v.set_equation_numbered(true).is_err(), "protected number");
    assert!(
        v.convert_equation(true, EquationFormat::Linear).is_err(),
        "protected convert"
    );
    assert_eq!(body_text(&v), before, "protected refusals mutate nothing");
    assert_eq!(v.content_revision(), content);
    v.session.doc.settings.protection = None;
}

#[test]
fn insert_before_existing_equation_validates_the_inserted_node() {
    // The caret after an insert stands between the
    // inserted equation and a neighbour it was
    // inserted before. At-caret targeting prefers
    // the neighbour the caret stands on, so the
    // insert must validate and report the node it
    // put there — never the neighbour.
    let mut v = view("Energy:  done.");
    v.set_paragraph_selection_bytes(8, 8);
    v.insert_equation("E=mc^2", EquationFormat::Linear, Some(false))
        .unwrap();
    v.set_paragraph_selection_bytes(8, 8);
    let at = v
        .insert_equation("x+1", EquationFormat::Linear, Some(false))
        .unwrap();
    assert!(
        at.linear.contains("x+1") && !at.linear.contains("E=mc"),
        "the inserted equation is reported, not its neighbour: {at:?}"
    );
    assert_eq!(v.equation_state().total, 2, "both equations stand");
    assert!(
        body_text(&v).contains("Energy: x+1E=mc^2 done."),
        "inserted before the standing equation: {:?}",
        body_text(&v)
    );

    // Blank-parsing input inserted before a standing
    // equation refuses: the neighbour's non-empty
    // text must not pass the inserted empty node.
    // Document, caret, and revision stand exactly.
    let mut v = view("Energy:  done.");
    v.set_paragraph_selection_bytes(8, 8);
    v.insert_equation("E=mc^2", EquationFormat::Linear, Some(false))
        .unwrap();
    v.set_paragraph_selection_bytes(8, 8);
    let before = body_text(&v);
    let content = v.content_revision();
    assert!(
        v.insert_equation("}", EquationFormat::Latex, None).is_err(),
        "blank-parsing insert before a neighbour refused"
    );
    assert_eq!(v.equation_state().total, 1, "no invisible equation stands");
    assert_eq!(body_text(&v), before, "refusal mutates nothing");
    assert_eq!(v.session.sel.focus.off, 8, "caret stands where it was");
    assert_eq!(v.content_revision(), content, "refusal bumps nothing");

    // The same blank parse replacing a selection
    // that ends right before a standing equation:
    // the selection it would have replaced is
    // preserved exactly, not lost behind the
    // neighbour's text.
    let mut v = view("Keep  done");
    v.set_paragraph_selection_bytes(5, 5);
    v.insert_equation("E=mc^2", EquationFormat::Linear, Some(false))
        .unwrap();
    v.set_paragraph_selection_bytes(0, 5);
    assert_eq!(v.selected_text(), "Keep ");
    let before = body_text(&v);
    let content = v.content_revision();
    assert!(
        v.insert_equation("}", EquationFormat::Latex, None).is_err(),
        "blank-parsing insert replacing a selection refused"
    );
    assert_eq!(v.selected_text(), "Keep ", "selection preserved");
    assert_eq!(body_text(&v), before, "refusal mutates nothing");
    assert_eq!(v.equation_state().total, 1, "only the standing equation");
    assert_eq!(v.content_revision(), content, "refusal bumps nothing");
}

#[test]
fn at_caret_replace_display_number_convert() {
    // No equation at the caret: every at-caret action
    // refuses and changes nothing.
    let mut v = view("Plain text");
    let content = v.content_revision();
    assert!(v.equation_state().at_caret.is_none());
    assert!(v.replace_equation("x+1", EquationFormat::Linear).is_err());
    assert!(v.set_equation_display(true).is_err());
    assert!(v.set_equation_numbered(true).is_err());
    assert!(v.convert_equation(true, EquationFormat::Linear).is_err());
    assert_eq!(v.content_revision(), content, "refusals bump nothing");

    // Insert, then replace it in place: same count,
    // new linear text, caret still names it.
    v.nav("caret.end", false).unwrap();
    v.insert_equation("x+1", EquationFormat::Linear, Some(false))
        .unwrap();
    let at = v
        .replace_equation(r"\sqrt{x}", EquationFormat::Latex)
        .unwrap();
    assert!(at.linear.contains('x'), "replaced: {at:?}");
    assert_eq!(v.equation_state().total, 1, "replace adds none");

    // Display and number toggles read back as they
    // stand; numbering forces display.
    let at = v.set_equation_display(true).unwrap();
    assert!(at.display);
    let at = v.set_equation_numbered(true).unwrap();
    assert!(at.numbered && at.display, "numbered display: {at:?}");
    let at = v.set_equation_numbered(false).unwrap();
    assert!(!at.numbered, "number removed: {at:?}");
    let at = v.set_equation_display(false).unwrap();
    assert!(!at.display);

    // Convert to linear form and back to built-up;
    // the state says which form stands.
    let at = v.convert_equation(true, EquationFormat::Linear).unwrap();
    assert!(at.linear_form, "linear form stands: {at:?}");
    let at = v.convert_equation(false, EquationFormat::Linear).unwrap();
    assert!(!at.linear_form, "built-up again: {at:?}");
    assert!(at.linear.contains('x'), "content survives: {at:?}");

    // At-caret targeting: a selection holding exactly
    // the equation names it; a caret elsewhere does
    // not, however many equations the body holds.
    let mut v = view("A  B");
    v.set_paragraph_selection_bytes(2, 2);
    v.insert_equation("x+1", EquationFormat::Linear, Some(false))
        .unwrap();
    v.set_paragraph_selection_bytes(2, 2 + "\u{fffc}".len());
    assert!(
        v.equation_state().at_caret.is_some(),
        "selection of exactly the equation"
    );
    v.nav("caret.docStart", false).unwrap();
    assert!(
        v.equation_state().at_caret.is_none(),
        "caret away from it names none"
    );
    assert_eq!(v.equation_state().total, 1, "still counted in the body");
}

#[test]
fn header_and_table_equations_and_docx_round_trip() {
    // An equation in a table cell counts in the body;
    // one in a header does not — the heading's "in
    // the body" is exact — but at-caret actions still
    // reach the header's.
    let mut v = view("Alpha\nBeta");
    v.nav("caret.paraDown", false).unwrap();
    v.insert_table(1, 1).unwrap();
    v.insert_equation("x+1", EquationFormat::Linear, Some(false))
        .unwrap();
    assert_eq!(v.equation_state().total, 1, "cell equation counts");
    v.edit_header_footer(HeaderFooterKind::Header).unwrap();
    v.insert_equation("y+1", EquationFormat::Linear, Some(false))
        .unwrap();
    let state = v.equation_state();
    assert_eq!(state.total, 1, "header equation not counted: {state:?}");
    assert!(state.at_caret.is_some(), "header equation at the caret");
    let at = v.set_equation_display(true).unwrap();
    assert!(at.display, "header equation still editable");
    v.close_header_footer().unwrap();

    // The equation round-trips .docx as OMML: count,
    // display, and linear text survive, and the
    // reopened equation still replaces.
    let mut v = view("Energy:");
    v.nav("caret.end", false).unwrap();
    v.insert_equation("E=mc^2", EquationFormat::Linear, Some(true))
        .unwrap();
    let dir = std::env::temp_dir().join(format!("wc-bridge-equations-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("equations.docx");
    v.save_to(&path).unwrap();
    let mut reopened = DocumentView::open_path(&path).unwrap();
    let state = reopened.equation_state();
    assert_eq!((state.total, state.display), (1, 1), "{state:?}");
    reopened.nav("caret.docEnd", false).unwrap();
    let at = reopened
        .equation_state()
        .at_caret
        .expect("reopened equation at the caret");
    assert!(at.linear.contains("E=mc"), "linear survives: {at:?}");
    let at = reopened
        .replace_equation("a^2+b^2=c^2", EquationFormat::Linear)
        .unwrap();
    assert!(at.linear.contains("a"), "reopened replaces: {at:?}");
    // The object really is an equation, not text that
    // merely reads like one.
    assert!(
        reopened
            .session
            .doc
            .para_paths(StoryRef::Body)
            .iter()
            .filter_map(|path| reopened.session.doc.para(StoryRef::Body, path))
            .flat_map(|para| para.objects.iter())
            .any(|object| matches!(object, InlineObject::Equation { .. })),
        "equation object stands after reopen"
    );
    std::fs::remove_dir_all(&dir).ok();
}

#[test]
fn refused_equation_acts_keep_autocap_pronoun_continuation() {
    // Batch 74 (the batch-68 class): the AutoCorrect
    // continuation behind an auto-capitalised `I ` —
    // Backspace restores the lowercase `i` the user
    // typed — is engine-private state no snapshot
    // covers. Running a protected equation insert,
    // built-in insert, replace, display, number, or
    // convert into the guard and rolling back cleared
    // it (convert also flipped the session input
    // format first), so a refusal that changed
    // nothing ate the reversal and the Backspace
    // after it left `I` standing. The guard's refusal
    // is now asked for at the standing selection
    // before anything commits — convert before its
    // format flip — so no command runs, no snapshot
    // restores, and the reversal survives all six.
    let mut v = view("Tail");
    v.insert_equation("E=mc^2", EquationFormat::Linear, Some(false))
        .unwrap();
    assert_eq!(v.equation_state().total, 1, "equation stands");
    v.nav("caret.docStart", false).unwrap();
    // Typed as the keyboard types it, letter then
    // space, in front of the equation: the caret the
    // space leaves stands on the equation, so every
    // at-caret act below is judged there.
    v.insert_text("i").unwrap();
    v.insert_text(" ").unwrap();
    assert!(
        body_text(&v).starts_with("I "),
        "AutoCorrect capitalised the pronoun: {:?}",
        body_text(&v)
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
    let err = v
        .insert_equation("x+1", EquationFormat::Linear, None)
        .unwrap_err();
    assert!(
        err.contains("insert.equation") && err.contains("protected"),
        "{err}"
    );
    let err = v.insert_builtin_equation("euler", None).unwrap_err();
    assert!(
        err.contains("insert.equation") && err.contains("protected"),
        "{err}"
    );
    let err = v
        .replace_equation("x+1", EquationFormat::Linear)
        .unwrap_err();
    assert!(
        err.contains("equation.set") && err.contains("protected"),
        "{err}"
    );
    let err = v.set_equation_display(true).unwrap_err();
    assert!(
        err.contains("equation.display") && err.contains("protected"),
        "{err}"
    );
    let err = v.set_equation_numbered(true).unwrap_err();
    assert!(
        err.contains("equation.number") && err.contains("protected"),
        "{err}"
    );
    let err = v.convert_equation(true, EquationFormat::Latex).unwrap_err();
    assert!(
        err.contains("equation.convert") && err.contains("protected"),
        "{err}"
    );
    assert_eq!(v.equation_state().total, 1, "no second equation landed");
    let at = v.equation_state().at_caret.expect("equation at the caret");
    assert!(
        at.linear.contains("E=mc") && !at.display && !at.numbered && !at.linear_form,
        "the standing equation is unmoved: {at:?}"
    );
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
    assert!(
        body_text(&v).starts_with('i'),
        "the lowercase-i reversal survives the refused equation acts: {:?}",
        body_text(&v)
    );
}

#[test]
fn late_refused_convert_restores_session_input_format() {
    // Batch 77 (Dot PR #91 P3): convert sets the
    // session input format before the conversion
    // runs. The guard preflight (batch 74) refuses a
    // protected convert before that flip — but an
    // editable exception elsewhere lets the
    // preflight through, the equation outside the
    // exception converts, and the protected
    // post-check refuses it late. The snapshot
    // rollback restored the equation, selection, and
    // history, yet the session format stayed flipped
    // to the refused convert's panel choice, so the
    // next linear read/write silently used the other
    // parser. A late refusal now restores the format
    // that stood before it — in both directions, so
    // a restore to a hardcoded default fails here —
    // while a convert that lands keeps the panel's
    // format standing.
    fn state(
        v: &DocumentView,
    ) -> (
        String,
        (usize, usize),
        SavedSelection,
        bool,
        bool,
        bool,
        u64,
        u64,
        u64,
    ) {
        (
            body_text(v),
            v.paragraph_selection_bytes(),
            v.save_selection(),
            v.can_redo(),
            v.dirty(),
            v.can_undo(),
            v.content_revision(),
            v.paint_generation(),
            v.edits_since_save(),
        )
    }

    let mut v = view("Alpha beta ");
    v.nav("caret.docEnd", false).unwrap();
    v.insert_equation("E=mc^2", EquationFormat::Linear, Some(false))
        .unwrap();
    // "Alpha" stays editable for everyone; the
    // equation stands outside the exception.
    v.set_paragraph_selection_bytes(0, 5);
    v.run("review.restrict", serde_json::json!({ "exception": "add" }))
        .unwrap();
    v.run("review.restrict", serde_json::json!({ "mode": "readOnly" }))
        .unwrap();
    v.nav("caret.docEnd", false).unwrap();
    assert!(!v.session.math_latex, "the session format starts as Linear");
    let before = state(&v);
    v.session.also_selected = vec![Pos::body(0, 0)];
    let err = v.convert_equation(true, EquationFormat::Latex).unwrap_err();
    assert!(
        err.contains("equation.convert") && err.contains("only the editable regions"),
        "the post-check refuses late: {err}"
    );
    assert!(
        !v.session.math_latex,
        "the late refusal restores the Linear session format"
    );
    let at = v.equation_state().at_caret.expect("equation at the caret");
    assert!(
        at.linear.contains("E=mc") && !at.linear_form,
        "the standing equation is unmoved: {at:?}"
    );
    assert_eq!(state(&v), before, "the late refusal changes nothing else");
    assert_eq!(
        v.session.also_selected,
        vec![Pos::body(0, 0)],
        "the secondary selection stands through the late refusal"
    );
    v.session.also_selected.clear();

    // Unprotected, the same convert lands and the
    // panel's LaTeX format stays standing.
    v.run("review.restrict", serde_json::json!({ "stop": true }))
        .unwrap();
    v.nav("caret.docEnd", false).unwrap();
    let at = v.convert_equation(true, EquationFormat::Latex).unwrap();
    assert!(at.linear_form, "the convert lands: {at:?}");
    assert!(
        v.session.math_latex,
        "a landed convert keeps the panel format"
    );

    // Protected again, converting back in Linear is
    // refused late the same way — and the format
    // restored is the standing LaTeX, not a default.
    v.run("review.restrict", serde_json::json!({ "mode": "readOnly" }))
        .unwrap();
    v.nav("caret.docEnd", false).unwrap();
    let before = state(&v);
    v.session.also_selected = vec![Pos::body(0, 0)];
    let err = v
        .convert_equation(false, EquationFormat::Linear)
        .unwrap_err();
    assert!(
        err.contains("equation.convert") && err.contains("only the editable regions"),
        "the post-check refuses late again: {err}"
    );
    assert!(
        v.session.math_latex,
        "the late refusal restores the standing LaTeX session format"
    );
    let at = v.equation_state().at_caret.expect("equation at the caret");
    assert!(at.linear_form, "the linear equation is unmoved: {at:?}");
    assert_eq!(state(&v), before, "the late refusal changes nothing else");
    assert_eq!(
        v.session.also_selected,
        vec![Pos::body(0, 0)],
        "the secondary selection stands through the late refusal"
    );
}
