//! Batch 26 tests: bibliography and citations
//! (engine `references.sources` /
//! `references.citation` / `references.citationStyle`
//! / `references.bibliography`) through the bridge API
//! the shell uses. Source add/edit/remove, citation
//! insert, style change, bibliography insert/update,
//! locked and unreachable refusals, protected honesty,
//! and `.docx` round-trips included.

use super::*;
use wordcraft_engine::doc::props::CharProps;
use wordcraft_engine::doc::{Document, InlineObject, Path};

fn view(text: &str) -> DocumentView {
    let mut v = DocumentView::from_session(Session::new(Document::from_text(text)), "b26".into());
    v.nav("caret.docStart", false).unwrap();
    v
}

fn body_text(v: &DocumentView) -> String {
    v.session.doc.plain_text(StoryRef::Body)
}

fn source(author: &str, title: &str, year: &str) -> SourceOptions {
    SourceOptions {
        kind: "book".to_string(),
        author: author.to_string(),
        title: title.to_string(),
        year: year.to_string(),
        ..SourceOptions::default()
    }
}

/// Lock or unlock every body field whose instruction
/// starts with `prefix`.
fn set_locked(v: &mut DocumentView, prefix: &str, locked: bool) {
    for path in v.session.doc.para_paths(StoryRef::Body) {
        if let Ok(para) = v.session.doc.para_mut(StoryRef::Body, &path) {
            for object in &mut para.objects {
                if let InlineObject::Field {
                    instr,
                    locked: field_locked,
                    ..
                } = object
                    && instr.trim_start().starts_with(prefix)
                {
                    *field_locked = locked;
                }
            }
        }
    }
}

#[test]
fn sources_citations_bibliography_and_styles() {
    // Add two sources: the engine makes their tags
    // from author and year, and the state lists them
    // uncited in the default APA style.
    let mut v = view("Alpha\nBeta");
    let rivera = v
        .save_source(&SourceOptions {
            publisher: "Harbor Books".to_string(),
            city: "Portland".to_string(),
            ..source("Rivera, Alex", "Shared Spaces", "2021")
        })
        .unwrap();
    assert_eq!(rivera, "Riv21", "auto-tag from author and year");
    let adams = v
        .save_source(&source("Adams, Kim", "Quiet Rooms", "2019"))
        .unwrap();
    assert_eq!(adams, "Ada19");
    let state = v.bibliography_state();
    assert_eq!(state.style, CitationStyle::Apa);
    assert_eq!(state.present, 0);
    assert_eq!(state.sources.len(), 2);
    assert!(state.sources.iter().all(|s| s.citations == 0));

    // Saving a source exactly as it stands is an exact
    // no-op: no revision bump, no undo step claimed.
    let content = v.content_revision();
    let standing = state.sources[0].options();
    assert_eq!(v.save_source(&standing).unwrap(), "Riv21");
    assert_eq!(
        v.content_revision(),
        content,
        "identical save bumps nothing"
    );

    // Cite Rivera at the end of Alpha with pages, then
    // Adams over a selection: as in Word the citation
    // replaces the selected text.
    v.nav("caret.end", false).unwrap();
    let inserted = v.insert_citation("Riv21", "23").unwrap();
    assert_eq!(inserted, "(Rivera, 2021, p. 23)");
    v.nav("caret.paraDown", false).unwrap();
    v.set_paragraph_selection_bytes(0, 4);
    assert_eq!(v.selected_text(), "Beta");
    let inserted = v.insert_citation("Ada19", "").unwrap();
    assert_eq!(inserted, "(Adams, 2019)");
    assert!(
        !body_text(&v).contains("Beta"),
        "citation replaced the selection: {:?}",
        body_text(&v)
    );
    let state = v.bibliography_state();
    assert_eq!(state.sources[0].citations, 1);
    assert_eq!(state.sources[1].citations, 1);

    // Insert the bibliography at the document end over
    // a selection: the text is kept (the insert
    // collapses to the selection's end), the heading
    // is the style default, and entries list the cited
    // sources in author order.
    v.nav("caret.docStart", false).unwrap();
    v.set_paragraph_selection_bytes(0, 5);
    let present = v.insert_bibliography("").unwrap();
    assert_eq!(present, 0, "none stood before");
    let text = body_text(&v);
    assert!(text.contains("Alpha"), "selection kept: {text:?}");
    assert!(text.contains("References"), "default heading: {text:?}");
    let adams_at = text.find("Adams").unwrap();
    let rivera_at = text.rfind("Rivera").unwrap();
    assert!(adams_at < rivera_at, "author order: {text:?}");
    assert!(
        text.contains("Shared Spaces") && text.contains("Quiet Rooms"),
        "cited entries listed: {text:?}"
    );
    assert_eq!(v.bibliography_state().present, 1);

    // An uncited source added beside a cited
    // bibliography changes no list; citing it chains
    // the rebuild that lists it.
    let chen = v
        .save_source(&source("Chen, Mei", "Night Markets", "2023"))
        .unwrap();
    assert!(
        !body_text(&v).contains("Night Markets"),
        "uncited source not listed"
    );
    v.nav("caret.docEnd", false).unwrap();
    v.insert_citation(&chen, "").unwrap();
    assert!(
        body_text(&v).contains("Night Markets"),
        "citing lists it in the standing bibliography: {:?}",
        body_text(&v)
    );

    // Editing a cited source refreshes its citation
    // and entry in the same step.
    let mut edited = v.bibliography_state().sources[0].options();
    edited.year = "2022".to_string();
    v.save_source(&edited).unwrap();
    let text = body_text(&v);
    assert!(
        text.contains("(Rivera, 2022, p. 23)"),
        "citation refreshed: {text:?}"
    );
    assert!(text.contains("(2022)"), "entry refreshed: {text:?}");

    // Style change refreshes citations and entries and
    // records the style; the same style again is an
    // exact no-op.
    assert!(v.set_citation_style(CitationStyle::Mla).unwrap());
    let text = body_text(&v);
    assert!(text.contains("(Rivera 23)"), "MLA citation: {text:?}");
    assert_eq!(v.bibliography_state().style, CitationStyle::Mla);
    assert_eq!(
        v.session.doc.settings.bib_style.as_deref(),
        Some("MLA"),
        "style recorded in the document"
    );
    let content = v.content_revision();
    assert!(!v.set_citation_style(CitationStyle::Mla).unwrap());
    assert_eq!(v.content_revision(), content, "same style bumps nothing");

    // Numbered style: citations number in order of
    // first citation, and citing Adams first renumbers
    // the rest and reorders the bibliography with it.
    assert!(v.set_citation_style(CitationStyle::Ieee).unwrap());
    let text = body_text(&v);
    assert!(
        text.contains("[1]") && text.contains("[2]"),
        "numbered: {text:?}"
    );
    v.nav("caret.docStart", false).unwrap();
    let inserted = v.insert_citation("Ada19", "").unwrap();
    assert_eq!(inserted, "[1]", "first citation takes number one");
    let text = body_text(&v);
    assert!(
        text.contains("Alpha[1]") || text.starts_with("[1]"),
        "Adams cited first: {text:?}"
    );
    let entries = text.rfind("Quiet Rooms").unwrap();
    let shared = text.rfind("Shared Spaces").unwrap();
    assert!(
        entries < shared,
        "bibliography renumbered with citations: {text:?}"
    );
    assert!(v.update_bibliography().unwrap());

    // One undo takes the whole insert-bibliography
    // step back (list and chained refresh together);
    // redo restores it.
    let mut v = view("Alpha");
    v.save_source(&source("Rivera, Alex", "Shared Spaces", "2021"))
        .unwrap();
    v.nav("caret.end", false).unwrap();
    v.insert_citation("Riv21", "").unwrap();
    v.nav("caret.docEnd", false).unwrap();
    v.insert_bibliography("").unwrap();
    assert_eq!(v.bibliography_state().present, 1);
    v.undo().unwrap();
    assert_eq!(
        v.bibliography_state().present,
        0,
        "one undo removes the list"
    );
    assert!(
        body_text(&v).contains("(Rivera, 2021)"),
        "citation stands after undo: {:?}",
        body_text(&v)
    );
    v.redo().unwrap();
    assert_eq!(v.bibliography_state().present, 1, "redo restores the list");

    // Undoing a style change leaves the recorded style
    // and the style in effect agreeing again after the
    // panel re-applies the one in effect — never a
    // heading claiming a style the save would lose.
    assert!(v.set_citation_style(CitationStyle::Turabian).unwrap());
    v.undo().unwrap();
    let in_effect = v.bibliography_state().style;
    let _ = v.set_citation_style(in_effect).unwrap();
    assert_eq!(
        v.session.doc.settings.bib_style.as_deref(),
        Some(in_effect.name()),
        "recorded style resynced with the style in effect"
    );

    // Sources, style, citations, and the bibliography
    // round-trip .docx, and the reopened document
    // still updates and cites.
    let mut v = view("Alpha");
    v.save_source(&source("Rivera, Alex", "Shared Spaces", "2021"))
        .unwrap();
    v.nav("caret.end", false).unwrap();
    v.insert_citation("Riv21", "7").unwrap();
    assert!(v.set_citation_style(CitationStyle::Mla).unwrap());
    v.nav("caret.docEnd", false).unwrap();
    v.insert_bibliography("").unwrap();
    assert!(
        body_text(&v).contains("Works Cited"),
        "MLA default heading: {:?}",
        body_text(&v)
    );
    let dir = std::env::temp_dir().join(format!("wc-bridge-bib-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("bib.docx");
    v.save_to(&path).unwrap();
    let mut reopened = DocumentView::open_path(&path).unwrap();
    let state = reopened.bibliography_state();
    assert_eq!(state.present, 1, "bibliography survives: {state:?}");
    assert_eq!(state.style, CitationStyle::Mla, "style survives");
    assert_eq!(state.sources.len(), 1);
    assert_eq!(state.sources[0].tag, "Riv21");
    assert_eq!(state.sources[0].citations, 1);
    assert!(reopened.update_bibliography().unwrap());
    reopened.nav("caret.docStart", false).unwrap();
    assert_eq!(reopened.insert_citation("Riv21", "").unwrap(), "(Rivera)");
    std::fs::remove_dir_all(&dir).ok();
}

#[test]
fn bibliography_refusals_and_honesty() {
    // Invalid sources refuse before any command runs:
    // nothing to render, a tag a field cannot carry,
    // control characters, over-long fields.
    let mut v = view("Alpha");
    let before = body_text(&v);
    let content = v.content_revision();
    assert!(
        v.save_source(&SourceOptions::default()).is_err(),
        "empty source"
    );
    assert!(
        v.save_source(&SourceOptions {
            tag: "two words".to_string(),
            ..source("Rivera, Alex", "Shared Spaces", "2021")
        })
        .is_err(),
        "tag with a space"
    );
    assert!(
        v.save_source(&source("Rivera, Alex", "Shared\nSpaces", "2021"))
            .is_err(),
        "control character in title"
    );
    assert!(
        v.save_source(&source("Rivera, Alex", &"x".repeat(2_001), "2021"))
            .is_err(),
        "over-long title"
    );
    assert_eq!(body_text(&v), before, "refusals mutate nothing");
    assert_eq!(v.content_revision(), content);
    assert!(v.bibliography_state().sources.is_empty());

    // Missing tag: citing refuses, removing is an exact
    // zero, updating with no bibliography an exact
    // no-op.
    assert!(v.insert_citation("Nope00", "").is_err());
    assert_eq!(v.remove_source("Nope00").unwrap(), 0);
    assert!(!v.update_bibliography().unwrap());
    assert_eq!(v.content_revision(), content, "no-ops bump nothing");

    // A bibliography with nothing cited lists every
    // source; adding and removing beside it rebuilds
    // the list in the same step, so entries never stand
    // stale behind the status.
    v.save_source(&source("Rivera, Alex", "Shared Spaces", "2021"))
        .unwrap();
    v.nav("caret.docEnd", false).unwrap();
    v.insert_bibliography("Sources").unwrap();
    assert!(body_text(&v).contains("Sources"), "typed title stands");
    assert!(
        body_text(&v).contains("Shared Spaces"),
        "all sources listed"
    );
    v.save_source(&source("Adams, Kim", "Quiet Rooms", "2019"))
        .unwrap();
    assert!(
        body_text(&v).contains("Quiet Rooms"),
        "add beside an uncited bibliography lists it: {:?}",
        body_text(&v)
    );
    assert_eq!(v.remove_source("Ada19").unwrap(), 1);
    assert!(
        !body_text(&v).contains("Quiet Rooms"),
        "remove drops its entry: {:?}",
        body_text(&v)
    );

    // A cited source refuses removal and mutates
    // nothing; pages the field parse would mangle
    // refuse; a second bibliography adds another and
    // the count says so.
    v.nav("caret.docStart", false).unwrap();
    v.insert_citation("Riv21", "").unwrap();
    let before = body_text(&v);
    let content = v.content_revision();
    let err = v.remove_source("Riv21").unwrap_err();
    assert!(err.contains("cited"), "refusal says why: {err}");
    assert!(
        v.insert_citation("Riv21", "2\\3").is_err(),
        "backslash pages"
    );
    assert!(
        v.insert_citation("Riv21", &"9".repeat(41)).is_err(),
        "long pages"
    );
    assert_eq!(body_text(&v), before, "refusals mutate nothing");
    assert_eq!(v.content_revision(), content);
    v.nav("caret.docEnd", false).unwrap();
    assert_eq!(v.insert_bibliography("").unwrap(), 1, "one already stood");
    assert_eq!(v.bibliography_state().present, 2, "second adds another");
    assert!(
        v.insert_bibliography("bad\ntitle").is_err(),
        "control character in title"
    );

    // A citation inside the bibliography's own entries
    // refuses: the next rebuild would delete it with
    // the old entries.
    let entry_block = v
        .session
        .doc
        .body
        .iter()
        .position(|block| {
            block
                .as_para()
                .is_some_and(|para| para.props.style.as_deref() == Some("ListEntry"))
        })
        .unwrap();
    v.session.sel = Selection::caret(Pos {
        story: StoryRef::Body,
        path: Path::top(entry_block),
        off: 0,
    });
    let err = v.insert_citation("Riv21", "").unwrap_err();
    assert!(err.contains("generated list"), "refusal says why: {err}");

    // Header and table honesty: a citation in a header
    // refuses (never collected), a bibliography in a
    // table refuses (never updated), a citation in a
    // table cell works and is collected.
    let mut v = view("Alpha");
    v.save_source(&source("Rivera, Alex", "Shared Spaces", "2021"))
        .unwrap();
    v.edit_header_footer(HeaderFooterKind::Header).unwrap();
    let err = v.insert_citation("Riv21", "").unwrap_err();
    assert!(err.contains("body"), "refusal says why: {err}");
    v.close_header_footer().unwrap();
    v.insert_table(1, 1).unwrap();
    let err = v.insert_bibliography("").unwrap_err();
    assert!(err.contains("main text"), "refusal says why: {err}");
    let inserted = v.insert_citation("Riv21", "").unwrap();
    assert_eq!(inserted, "(Rivera, 2021)", "table-cell citation inserts");
    assert_eq!(
        v.bibliography_state().sources[0].citations,
        1,
        "table-cell citation is collected"
    );

    // Duplicate imported tags: editing or citing the
    // tag refuses instead of acting on the first
    // behind the picked row's claim; removing the
    // uncited duplicates takes both and says how many.
    let mut v = view("Alpha");
    for title in ["First", "Second"] {
        v.session.doc.sources.push(wordcraft_engine::doc::Source {
            tag: "Dup20".to_string(),
            kind: "book".to_string(),
            author: "Rivera, Alex".to_string(),
            title: title.to_string(),
            year: "2020".to_string(),
            ..Default::default()
        });
    }
    assert_eq!(v.bibliography_state().sources.len(), 2);
    assert!(v.insert_citation("Dup20", "").is_err(), "cite duplicate");
    let mut edit = v.bibliography_state().sources[1].options();
    edit.title = "Edited".to_string();
    assert!(v.save_source(&edit).is_err(), "edit duplicate");
    assert_eq!(v.remove_source("Dup20").unwrap(), 2, "both duplicates go");
    assert!(v.bibliography_state().sources.is_empty());
}

#[test]
fn bibliography_locked_unreachable_and_protected() {
    // A locked citation: style change and source edit
    // refuse (both refresh), an author-date citation
    // with no bibliography still inserts beside it,
    // and its locked result is never rewritten.
    let mut v = view("Alpha");
    v.save_source(&source("Rivera, Alex", "Shared Spaces", "2021"))
        .unwrap();
    v.save_source(&source("Adams, Kim", "Quiet Rooms", "2019"))
        .unwrap();
    v.nav("caret.end", false).unwrap();
    v.insert_citation("Riv21", "").unwrap();
    set_locked(&mut v, "CITATION", true);
    assert_eq!(v.bibliography_state().locked_citations, 1);
    let before = body_text(&v);
    let content = v.content_revision();
    let err = v.set_citation_style(CitationStyle::Mla).unwrap_err();
    assert!(err.contains("locked"), "refusal says why: {err}");
    let mut edit = v.bibliography_state().sources[0].options();
    edit.title = "Shared Places".to_string();
    assert!(v.save_source(&edit).is_err(), "edit refreshes, so refuses");
    assert_eq!(body_text(&v), before, "locked refusals mutate nothing");
    assert_eq!(v.content_revision(), content);
    v.nav("caret.docEnd", false).unwrap();
    assert_eq!(
        v.insert_citation("Ada19", "").unwrap(),
        "(Adams, 2019)",
        "author-date insert refreshes nothing and works"
    );
    assert!(
        body_text(&v).contains("(Rivera, 2021)"),
        "locked result stands: {:?}",
        body_text(&v)
    );

    // Numbered style: inserting renumbers the others,
    // so a locked citation refuses the insert too.
    let mut v = view("Alpha");
    v.save_source(&source("Rivera, Alex", "Shared Spaces", "2021"))
        .unwrap();
    v.save_source(&source("Adams, Kim", "Quiet Rooms", "2019"))
        .unwrap();
    assert!(v.set_citation_style(CitationStyle::Ieee).unwrap());
    v.nav("caret.end", false).unwrap();
    v.insert_citation("Riv21", "").unwrap();
    set_locked(&mut v, "CITATION", true);
    v.nav("caret.docEnd", false).unwrap();
    let err = v.insert_citation("Ada19", "").unwrap_err();
    assert!(err.contains("locked"), "refusal says why: {err}");
    set_locked(&mut v, "CITATION", false);
    assert_eq!(v.insert_citation("Ada19", "").unwrap(), "[2]");

    // A locked bibliography refuses update, insert,
    // style, and citing beside it (the chained
    // refresh), while adding a source that changes no
    // list still works.
    let mut v = view("Alpha");
    v.save_source(&source("Rivera, Alex", "Shared Spaces", "2021"))
        .unwrap();
    v.nav("caret.end", false).unwrap();
    v.insert_citation("Riv21", "").unwrap();
    v.nav("caret.docEnd", false).unwrap();
    v.insert_bibliography("").unwrap();
    set_locked(&mut v, "BIBLIOGRAPHY", true);
    let state = v.bibliography_state();
    assert!(state.locked && state.present == 1, "{state:?}");
    let before = body_text(&v);
    let content = v.content_revision();
    assert!(v.update_bibliography().is_err());
    assert!(v.insert_bibliography("").is_err());
    assert!(v.set_citation_style(CitationStyle::Mla).is_err());
    v.nav("caret.docStart", false).unwrap();
    assert!(
        v.insert_citation("Riv21", "").is_err(),
        "cite chains the refresh"
    );
    assert_eq!(body_text(&v), before, "locked refusals mutate nothing");
    assert_eq!(v.content_revision(), content);
    v.save_source(&source("Adams, Kim", "Quiet Rooms", "2019"))
        .unwrap();
    assert!(
        !body_text(&v).contains("Quiet Rooms"),
        "add beside a cited locked bibliography changes no list"
    );
    set_locked(&mut v, "BIBLIOGRAPHY", false);
    assert!(
        v.update_bibliography().unwrap(),
        "unlocked bibliography updates"
    );

    // An unreachable bibliography (in a header) is
    // never claimed present: insert, update, and style
    // refuse, while adding a source still works and
    // editing one refuses (the engine refresh would
    // leave the header list stale).
    let mut v = view("Alpha");
    v.save_source(&source("Rivera, Alex", "Shared Spaces", "2021"))
        .unwrap();
    v.edit_header_footer(HeaderFooterKind::Header).unwrap();
    let path = v.session.sel.focus.path.clone();
    let story = v.session.sel.focus.story;
    let para = v.session.doc.para_mut(story, &path).unwrap();
    para.insert_object(
        0,
        InlineObject::Field {
            instr: "BIBLIOGRAPHY".to_string(),
            result: String::new(),
            locked: false,
            dirty: false,
            code: false,
            form: String::new(),
        },
        &CharProps::default(),
    )
    .unwrap();
    v.close_header_footer().unwrap();
    let state = v.bibliography_state();
    assert!(state.unreachable && state.present == 0, "{state:?}");
    let before = body_text(&v);
    assert!(v.update_bibliography().is_err());
    assert!(v.insert_bibliography("").is_err());
    assert!(v.set_citation_style(CitationStyle::Mla).is_err());
    let mut edit = v.bibliography_state().sources[0].options();
    edit.title = "Shared Places".to_string();
    assert!(v.save_source(&edit).is_err(), "edit would leave it stale");
    assert_eq!(body_text(&v), before, "unreachable refusals mutate nothing");
    v.save_source(&source("Adams, Kim", "Quiet Rooms", "2019"))
        .unwrap();

    // A wrapped (Word range) bibliography converts and
    // rebuilds on update, keeping the text after its
    // field end.
    let mut v = view("Alpha\nOld entry\nTail");
    v.save_source(&source("Rivera, Alex", "Shared Spaces", "2021"))
        .unwrap();
    v.nav("caret.end", false).unwrap();
    v.insert_citation("Riv21", "").unwrap();
    {
        let para = v
            .session
            .doc
            .para_mut(StoryRef::Body, &Path::top(1))
            .unwrap();
        let end = para.len();
        para.insert_object(end, InlineObject::FieldEnd, &CharProps::default())
            .unwrap();
        para.insert_object(
            0,
            InlineObject::FieldStart {
                instr: "BIBLIOGRAPHY".to_string(),
                locked: false,
                dirty: false,
            },
            &CharProps::default(),
        )
        .unwrap();
    }
    assert_eq!(
        v.bibliography_state().present,
        1,
        "wrapped range counts present"
    );
    assert!(v.update_bibliography().unwrap());
    let text = body_text(&v);
    assert!(
        text.contains("Shared Spaces") && !text.contains("Old entry") && text.contains("Tail"),
        "converted and rebuilt: {text:?}"
    );

    // A protected document refuses source, citation,
    // style, and bibliography changes alike, mutating
    // nothing.
    let mut v = view("Alpha");
    v.save_source(&source("Rivera, Alex", "Shared Spaces", "2021"))
        .unwrap();
    v.nav("caret.end", false).unwrap();
    v.insert_citation("Riv21", "").unwrap();
    v.nav("caret.docEnd", false).unwrap();
    v.insert_bibliography("").unwrap();
    v.session.doc.settings.protection = Some("readOnly".into());
    let before = body_text(&v);
    let content = v.content_revision();
    assert!(
        v.save_source(&source("Adams, Kim", "Quiet Rooms", "2019"))
            .is_err(),
        "protected add refused"
    );
    assert!(
        v.remove_source("Riv21").is_err(),
        "protected remove refused"
    );
    assert!(
        v.insert_citation("Riv21", "").is_err(),
        "protected cite refused"
    );
    assert!(
        v.set_citation_style(CitationStyle::Mla).is_err(),
        "protected style refused"
    );
    assert!(
        v.insert_bibliography("").is_err(),
        "protected insert refused"
    );
    assert!(v.update_bibliography().is_err(), "protected update refused");
    assert_eq!(body_text(&v), before, "protected refusals mutate nothing");
    assert_eq!(v.content_revision(), content);
    assert_eq!(v.bibliography_state().sources.len(), 1);
}

#[test]
fn bibliography_tag_identity_and_hidden_fields() {
    // Imported tags `Smith` and ` Smith ` are different
    // sources. Editing the padded one must refuse
    // before anything mutates: trimming its tag would
    // make the engine overwrite `Smith` behind the
    // picked row's claim (Dot PR #43 P2).
    let mut v = view("Alpha");
    for (tag, title) in [("Smith", "First"), (" Smith ", "Second")] {
        v.session.doc.sources.push(wordcraft_engine::doc::Source {
            tag: tag.to_string(),
            kind: "book".to_string(),
            author: "Smith, Jo".to_string(),
            title: title.to_string(),
            year: "2020".to_string(),
            ..Default::default()
        });
    }
    let before = v.bibliography_state().sources;
    let content = v.content_revision();
    let mut edit = before[1].options();
    edit.title = "Edited".to_string();
    let err = v.save_source(&edit).unwrap_err();
    assert!(
        err.contains("leading or trailing spaces"),
        "refusal says why: {err}"
    );
    assert_eq!(
        v.bibliography_state().sources,
        before,
        "neither source overwritten"
    );
    assert_eq!(v.content_revision(), content, "refusal bumps nothing");

    // Saving the padded source exactly as it stands is
    // still an exact no-op, and a padded tag offered as
    // a new source beside `Smith` refuses the same way
    // instead of landing on it trimmed.
    assert_eq!(v.save_source(&before[1].options()).unwrap(), " Smith ");
    assert_eq!(
        v.content_revision(),
        content,
        "identical save bumps nothing"
    );
    let err = v
        .save_source(&SourceOptions {
            tag: " Smith ".to_string(),
            ..source("Smith, Jo", "Third", "2020")
        })
        .unwrap_err();
    assert!(
        err.contains("leading or trailing spaces"),
        "refusal says why: {err}"
    );
    assert_eq!(v.bibliography_state().sources, before);

    // A lone padded tag refuses too — trimming would
    // rename it, not edit it — and a spaces-only tag
    // refuses instead of adding an auto-tagged source
    // beside the one picked.
    let mut v = view("Alpha");
    v.session.doc.sources.push(wordcraft_engine::doc::Source {
        tag: " Smith ".to_string(),
        kind: "book".to_string(),
        author: "Smith, Jo".to_string(),
        title: "Second".to_string(),
        year: "2020".to_string(),
        ..Default::default()
    });
    let mut edit = v.bibliography_state().sources[0].options();
    edit.title = "Edited".to_string();
    assert!(
        v.save_source(&edit).is_err(),
        "lone padded tag edit refuses"
    );
    assert_eq!(v.bibliography_state().sources[0].title, "Second");
    assert!(
        v.save_source(&SourceOptions {
            tag: "   ".to_string(),
            ..source("Smith, Jo", "Third", "2020")
        })
        .is_err(),
        "spaces-only tag refuses"
    );
    assert_eq!(v.bibliography_state().sources.len(), 1);

    // Fields an edit leaves exactly as they stand are
    // saved back verbatim — hidden fields the form does
    // not show (padded city and DOI, an imported kind
    // with spaces) and a padded visible author alike —
    // instead of being trimmed or refused behind the
    // one field the user changed.
    let mut v = view("Alpha");
    v.session.doc.sources.push(wordcraft_engine::doc::Source {
        tag: "Riv21".to_string(),
        kind: "custom kind".to_string(),
        author: " Rivera, Alex ".to_string(),
        corporate: " Acme ".to_string(),
        title: "Shared Spaces".to_string(),
        year: "2021".to_string(),
        city: " Paris ".to_string(),
        doi: " 10.1/x ".to_string(),
        ..Default::default()
    });
    let mut edit = v.bibliography_state().sources[0].options();
    edit.title = "Shared Places".to_string();
    assert_eq!(v.save_source(&edit).unwrap(), "Riv21");
    let state = v.bibliography_state();
    let entry = &state.sources[0];
    assert_eq!(entry.title, "Shared Places", "the changed field lands");
    assert_eq!(entry.kind, "custom kind", "imported kind stands verbatim");
    assert_eq!(entry.author, " Rivera, Alex ", "unchanged author verbatim");
    assert_eq!(entry.corporate, " Acme ", "hidden corporate verbatim");
    assert_eq!(entry.city, " Paris ", "hidden city verbatim");
    assert_eq!(entry.doi, " 10.1/x ", "hidden DOI verbatim");
}

#[test]
fn bibliography_cite_selection_crossing_generated_list() {
    // A wrapped (Word range) bibliography: the citation
    // replaces the selection, so a selection crossing
    // the range's field end — starting inside the
    // entries and ending after it, spanning the whole
    // range, or starting at the field-end marker —
    // refuses instead of deleting the marker and
    // corrupting the carrier (Dot PR #43 P2). Forward
    // and reverse selections refuse identically and
    // mutate nothing, selection included.
    fn wrapped() -> DocumentView {
        let mut v = view("Alpha\nOld entry\nTail");
        v.save_source(&source("Rivera, Alex", "Shared Spaces", "2021"))
            .unwrap();
        v.nav("caret.end", false).unwrap();
        v.insert_citation("Riv21", "").unwrap();
        let para = v
            .session
            .doc
            .para_mut(StoryRef::Body, &Path::top(1))
            .unwrap();
        let end = para.len();
        para.insert_object(end, InlineObject::FieldEnd, &CharProps::default())
            .unwrap();
        para.insert_object(
            0,
            InlineObject::FieldStart {
                instr: "BIBLIOGRAPHY".to_string(),
                locked: false,
                dirty: false,
            },
            &CharProps::default(),
        )
        .unwrap();
        v
    }
    let pos = |block: usize, off: usize| Pos {
        story: StoryRef::Body,
        path: Path::top(block),
        off,
    };
    // Paragraph 1 is the field start, "Old entry", the
    // field end: offsets 0, 3..12, 12..15.
    for (a, b) in [
        (pos(1, 6), pos(2, 2)),  // inside the entries, out past the end
        (pos(0, 0), pos(2, 2)),  // spanning the whole range
        (pos(0, 0), pos(1, 6)),  // crossing into the entries
        (pos(1, 12), pos(2, 2)), // starting at the field-end marker
    ] {
        let mut v = wrapped();
        assert_eq!(v.bibliography_state().present, 1);
        let before = body_text(&v);
        let content = v.content_revision();
        v.session.sel = Selection {
            anchor: a.clone(),
            focus: b.clone(),
        };
        let err = v.insert_citation("Riv21", "").unwrap_err();
        assert!(err.contains("generated list"), "refusal says why: {err}");
        assert_eq!(body_text(&v), before, "forward refusal mutates nothing");
        assert_eq!(v.content_revision(), content);
        assert_eq!(v.session.sel.anchor, a, "forward selection stands");
        assert_eq!(v.session.sel.focus, b, "forward selection stands");
        v.session.sel = Selection {
            anchor: b.clone(),
            focus: a.clone(),
        };
        let reverse_err = v.insert_citation("Riv21", "").unwrap_err();
        assert_eq!(reverse_err, err, "reverse refuses identically");
        assert_eq!(body_text(&v), before, "reverse refusal mutates nothing");
        assert_eq!(v.content_revision(), content);
        assert_eq!(v.session.sel.anchor, b, "reverse selection stands");
        assert_eq!(v.session.sel.focus, a, "reverse selection stands");
        assert_eq!(
            v.bibliography_state().present,
            1,
            "the wrapped bibliography still stands"
        );
    }

    // A selection wholly after the range still cites,
    // and the chained refresh converts the range.
    let mut v = wrapped();
    v.session.sel = Selection {
        anchor: pos(2, 0),
        focus: pos(2, 4),
    };
    assert_eq!(v.insert_citation("Riv21", "").unwrap(), "(Rivera, 2021)");
    let text = body_text(&v);
    assert!(
        text.contains("Shared Spaces") && !text.contains("Old entry"),
        "range converted and rebuilt: {text:?}"
    );

    // An inline carrier with its entries refuses the
    // same crossing selection, forward and reverse.
    let mut v = view("Alpha\nTail");
    v.save_source(&source("Rivera, Alex", "Shared Spaces", "2021"))
        .unwrap();
    v.nav("caret.end", false).unwrap();
    v.insert_citation("Riv21", "").unwrap();
    let alpha_len = v
        .session
        .doc
        .para(StoryRef::Body, &Path::top(0))
        .unwrap()
        .len();
    v.session.sel = Selection::caret(pos(0, alpha_len));
    v.insert_bibliography("").unwrap();
    assert_eq!(v.bibliography_state().present, 1);
    let tail = v
        .session
        .doc
        .body
        .iter()
        .position(|block| block.as_para().is_some_and(|para| para.text == "Tail"))
        .unwrap();
    let before = body_text(&v);
    let content = v.content_revision();
    for (a, b) in [(pos(0, 0), pos(tail, 4)), (pos(tail, 4), pos(0, 0))] {
        v.session.sel = Selection {
            anchor: a.clone(),
            focus: b.clone(),
        };
        let err = v.insert_citation("Riv21", "").unwrap_err();
        assert!(err.contains("generated list"), "refusal says why: {err}");
        assert_eq!(body_text(&v), before, "carrier crossing mutates nothing");
        assert_eq!(v.content_revision(), content);
        assert_eq!(v.session.sel.anchor, a, "selection stands");
        assert_eq!(v.session.sel.focus, b, "selection stands");
    }
    // A selection wholly in the tail after the entries
    // still cites.
    v.session.sel = Selection {
        anchor: pos(tail, 0),
        focus: pos(tail, 4),
    };
    assert_eq!(v.insert_citation("Riv21", "").unwrap(), "(Rivera, 2021)");
}
