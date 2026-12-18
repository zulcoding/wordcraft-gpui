//! Batch 23 tests: hyperlinks, bookmarks, and table
//! of contents (engine `insert.link` /
//! `insert.removeLink` / `link.targets` /
//! `insert.bookmark` / `insert.deleteBookmark` /
//! `edit.goto` / `references.toc` /
//! `references.updateToc` / `references.removeToc`)
//! through the bridge API the shell uses. No-op and
//! refusal honesty, the display-text warning, hidden
//! bookmarks, and `.docx` round-trips included.

use super::*;
use wordcraft_engine::doc::Document;

fn view(text: &str) -> DocumentView {
    let mut v = DocumentView::from_session(Session::new(Document::from_text(text)), "b23".into());
    v.nav("caret.docStart", false).unwrap();
    v
}

fn body_text(v: &DocumentView) -> String {
    v.session.doc.plain_text(StoryRef::Body)
}

fn url(address: &str) -> LinkDestination {
    LinkDestination::Url(address.to_string())
}

#[test]
fn hyperlink_insert_edit_remove_and_targets() {
    // A heading and a bookmark are link targets; the
    // hidden `_Toc` a heading link creates is not.
    let mut v = view("Alpha beta gamma.\nDelta epsilon.");
    v.set_para_style(ParaStyle::Heading1).unwrap();
    v.nav("caret.paraDown", false).unwrap();
    v.set_paragraph_selection_bytes(0, 5);
    assert!(v.add_bookmark("DeltaMark").unwrap());
    let targets = v.link_targets();
    assert_eq!(
        targets.headings,
        vec![HeadingTarget {
            block: 0,
            level: 1,
            text: "Alpha beta gamma.".to_string(),
        }],
        "{targets:?}"
    );
    assert_eq!(targets.bookmarks, ["DeltaMark"]);
    let content = v.content_revision();
    let _ = v.link_targets();
    assert_eq!(
        v.content_revision(),
        content,
        "reading targets edits nothing"
    );

    // Link a selection: text kept, address uniform,
    // undo/redo walk it.
    v.nav("caret.docStart", false).unwrap();
    v.set_paragraph_selection_bytes(6, 10);
    assert_eq!(v.link_state(), LinkState::None);
    assert_eq!(
        v.insert_link(&url("https://example.com"), None).unwrap(),
        None,
        "no warning when the selection keeps its text"
    );
    assert_eq!(v.link_state(), LinkState::One("https://example.com".into()));
    assert!(body_text(&v).contains("Alpha beta gamma."));
    v.undo().unwrap();
    v.set_paragraph_selection_bytes(6, 10);
    assert_eq!(v.link_state(), LinkState::None, "undo unlinks");
    v.redo().unwrap();
    v.set_paragraph_selection_bytes(6, 10);
    assert_eq!(
        v.link_state(),
        LinkState::One("https://example.com".into()),
        "redo relinks"
    );

    // Re-applying the same address over the same text
    // is a no-op: no revision bump, redo kept.
    v.nav("caret.docEnd", false).unwrap();
    v.insert_text(" Tail.").unwrap();
    v.undo().unwrap();
    assert!(v.can_redo());
    v.nav("caret.docStart", false).unwrap();
    v.set_paragraph_selection_bytes(6, 10);
    let content = v.content_revision();
    assert_eq!(
        v.insert_link(&url("https://example.com"), Some("beta"))
            .unwrap(),
        None
    );
    assert_eq!(v.content_revision(), content, "re-apply bumps nothing");
    assert!(v.can_redo(), "re-apply keeps redo");

    // Edit the address, then the display text: a
    // one-line selection retypes, as Word does.
    assert_eq!(
        v.insert_link(&url("https://example.org"), None).unwrap(),
        None
    );
    assert_eq!(v.link_state(), LinkState::One("https://example.org".into()));
    v.set_paragraph_selection_bytes(6, 10);
    assert_eq!(
        v.insert_link(&url("https://example.org"), Some("Beta site"))
            .unwrap(),
        None
    );
    assert!(
        body_text(&v).contains("Alpha Beta site gamma."),
        "display text retyped: {:?}",
        body_text(&v)
    );
    // The caret sits after the retyped link and still
    // reports it (Ctrl+K inside a link shows it).
    assert_eq!(v.link_state(), LinkState::One("https://example.org".into()));

    // A selection spanning paragraphs cannot be
    // retyped: it keeps its text and the engine's
    // warning says so instead of claiming success.
    v.nav("caret.docStart", false).unwrap();
    v.nav("caret.docEnd", true).unwrap();
    let warning = v
        .insert_link(&url("https://example.net"), Some("Everything"))
        .unwrap();
    assert!(
        warning
            .as_deref()
            .is_some_and(|w| w.contains("not applied")),
        "kept-text warning: {warning:?}"
    );
    assert!(body_text(&v).contains("Alpha Beta site gamma."));
    assert!(!body_text(&v).contains("Everything"));

    // Mixed: linked and unlinked text together is
    // never the first run's address.
    let mut v = view("Alpha beta gamma.");
    v.set_paragraph_selection_bytes(6, 10);
    v.insert_link(&url("https://example.com"), None).unwrap();
    v.set_paragraph_selection_bytes(0, 16);
    assert_eq!(v.link_state(), LinkState::Mixed);

    // Place-in-document links: top, bookmark, heading.
    v.set_paragraph_selection_bytes(0, 5);
    v.insert_link(&LinkDestination::Top, None).unwrap();
    assert_eq!(v.link_state(), LinkState::One("#_top".into()));
    let mut v = view("Alpha beta gamma.\nDelta epsilon.");
    v.set_para_style(ParaStyle::Heading1).unwrap();
    v.nav("caret.paraDown", false).unwrap();
    v.set_paragraph_selection_bytes(0, 5);
    v.add_bookmark("DeltaMark").unwrap();
    v.nav("caret.docStart", false).unwrap();
    v.set_paragraph_selection_bytes(6, 10);
    v.insert_link(&LinkDestination::Bookmark("DeltaMark".into()), None)
        .unwrap();
    assert_eq!(v.link_state(), LinkState::One("#DeltaMark".into()));
    v.set_paragraph_selection_bytes(11, 16);
    v.insert_link(&LinkDestination::Heading(0), None).unwrap();
    match v.link_state() {
        LinkState::One(address) => {
            assert!(address.starts_with("#_Toc"), "heading link: {address}")
        }
        other => panic!("heading link state: {other:?}"),
    }
    assert_eq!(
        v.bookmarks(),
        ["DeltaMark"],
        "the hidden _Toc bookmark is never listed"
    );

    // Collapsed caret: display text is inserted linked;
    // without it the address itself is the text.
    let mut v = view("Alpha.");
    v.nav("caret.docEnd", false).unwrap();
    v.insert_link(&url("https://example.com"), Some("Example"))
        .unwrap();
    assert!(
        body_text(&v).contains("Alpha.Example"),
        "{:?}",
        body_text(&v)
    );
    assert_eq!(v.link_state(), LinkState::One("https://example.com".into()));
    v.insert_link(&url("https://example.org"), None).unwrap();
    assert!(
        body_text(&v).contains("Examplehttps://example.org"),
        "{:?}",
        body_text(&v)
    );

    // Remove: text and other formatting stay; removing
    // again is a no-op that bumps nothing.
    let mut v = view("Alpha beta gamma.");
    v.set_paragraph_selection_bytes(6, 10);
    v.toggle_bold().unwrap();
    v.insert_link(&url("https://example.com"), None).unwrap();
    v.set_paragraph_selection_bytes(6, 10);
    assert!(v.remove_link().unwrap());
    assert_eq!(v.link_state(), LinkState::None);
    assert!(body_text(&v).contains("Alpha beta gamma."));
    assert!(v.format_state().bold, "bold survives link removal");
    let content = v.content_revision();
    assert!(!v.remove_link().unwrap(), "no link: nothing removed");
    assert_eq!(
        v.content_revision(),
        content,
        "no-link removal bumps nothing"
    );

    // Display text is literal, spaces included (Dot
    // PR #40 P2): a selection that includes its spaces,
    // re-applied with that exact unedited text and the
    // same address, is the no-op — trimming would have
    // retyped it and eaten the spaces. Spaces added
    // around the text are an edit and retype literally,
    // even at the same address.
    let mut v = view("Alpha beta gamma.");
    v.set_paragraph_selection_bytes(5, 11);
    assert_eq!(v.selected_text(), " beta ");
    v.insert_link(&url("https://example.com"), Some(" beta "))
        .unwrap();
    v.set_paragraph_selection_bytes(5, 11);
    assert_eq!(v.link_state(), LinkState::One("https://example.com".into()));
    let content = v.content_revision();
    assert_eq!(
        v.insert_link(&url("https://example.com"), Some(" beta "))
            .unwrap(),
        None
    );
    assert_eq!(v.content_revision(), content, "unedited spaces: no-op");
    assert_eq!(body_text(&v), "Alpha beta gamma.");
    v.set_paragraph_selection_bytes(5, 11);
    assert_eq!(
        v.insert_link(&url("https://example.com"), Some("  beta  "))
            .unwrap(),
        None
    );
    assert_eq!(
        body_text(&v),
        "Alpha  beta  gamma.",
        "added spaces retype literally: {:?}",
        body_text(&v)
    );

    // At a caret the literal spaces are inserted linked;
    // a spaces-only display text is literal too, not
    // the empty-field address fallback.
    let mut v = view("Alpha.");
    v.nav("caret.docEnd", false).unwrap();
    v.insert_link(&url("https://example.com"), Some(" Example "))
        .unwrap();
    assert_eq!(body_text(&v), "Alpha. Example ");
    v.insert_link(&url("https://example.org"), Some("   "))
        .unwrap();
    assert_eq!(body_text(&v), "Alpha. Example    ");

    // Refusals change nothing: bad address, bad display
    // text, missing bookmark, non-heading block,
    // read-only document.
    let mut v = view("Alpha beta.");
    v.set_paragraph_selection_bytes(0, 5);
    let content = v.content_revision();
    for destination in [
        url(""),
        url("https://exa mple.com"),
        LinkDestination::Bookmark("Missing".into()),
        LinkDestination::Heading(99),
    ] {
        assert!(
            v.insert_link(&destination, None).is_err(),
            "{destination:?}"
        );
    }
    assert!(
        v.insert_link(&url("https://example.com"), Some("two\nlines"))
            .is_err()
    );
    assert_eq!(v.content_revision(), content, "refusals bump nothing");
    assert!(!v.dirty(), "refusals record nothing");
    let mut doc = Document::from_text("Alpha beta.");
    doc.settings.protection = Some("readOnly".into());
    let mut v = DocumentView::from_session(Session::new(doc), "b23".into());
    v.nav("caret.docStart", false).unwrap();
    v.set_paragraph_selection_bytes(0, 5);
    assert!(v.insert_link(&url("https://example.com"), None).is_err());
    assert_eq!(v.link_state(), LinkState::None);
}

#[test]
fn bookmark_add_goto_delete_and_honesty() {
    let dir = std::env::temp_dir().join(format!("wc-links23-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let mut v = view("Alpha beta gamma.");
    assert!(v.bookmarks().is_empty());

    // Add over a selection; re-adding the same name
    // over the same range is a no-op.
    v.set_paragraph_selection_bytes(6, 10);
    assert!(v.add_bookmark("BetaMark").unwrap());
    assert_eq!(v.bookmarks(), ["BetaMark"]);
    assert_eq!(v.selected_text(), "beta", "selection stays on the text");
    let content = v.content_revision();
    assert!(!v.add_bookmark("BetaMark").unwrap(), "same range: no-op");
    assert_eq!(v.content_revision(), content, "no-op bumps nothing");

    // Go To selects the bookmarked text and is pure:
    // after a save it neither dirties nor bumps.
    v.save_to(&dir.join("bookmarks.docx")).unwrap();
    assert!(!v.dirty());
    v.nav("caret.docStart", false).unwrap();
    let content = v.content_revision();
    assert!(v.goto_bookmark("BetaMark").unwrap());
    assert_eq!(v.selected_text(), "beta");
    assert_eq!(v.content_revision(), content, "goto bumps nothing");
    assert!(!v.dirty(), "goto does not dirty");

    // Re-adding the name elsewhere moves the bookmark,
    // as Word does; the old range is unmarked.
    // The bookmark marks occupy bytes: "gamma" sits at
    // 17..22 in the marked paragraph (each mark is
    // the 3-byte U+FFFC).
    v.set_paragraph_selection_bytes(17, 22);
    assert_eq!(v.selected_text(), "gamma");
    assert!(v.add_bookmark("BetaMark").unwrap());
    assert_eq!(v.bookmarks(), ["BetaMark"], "still one bookmark");
    v.nav("caret.docStart", false).unwrap();
    assert!(v.goto_bookmark("BetaMark").unwrap());
    assert_eq!(v.selected_text(), "gamma", "bookmark moved");

    // A collapsed bookmark jumps to a caret.
    v.nav("caret.docStart", false).unwrap();
    assert!(v.add_bookmark("StartMark").unwrap());
    v.nav("caret.docEnd", false).unwrap();
    assert!(v.goto_bookmark("StartMark").unwrap());
    assert_eq!(v.selected_text(), "");
    // Just after the 3-byte start mark at byte 0.
    assert_eq!(v.paragraph_selection_bytes(), (3, 3));

    // Refusals: invalid names (the engine's), hidden
    // names and a header caret (the bridge's), missing
    // goto/delete targets. Nothing changes.
    let content = v.content_revision();
    for name in ["1bad", "has space", "_Toc123", ""] {
        assert!(v.add_bookmark(name).is_err(), "add {name:?}");
    }
    assert!(v.delete_bookmark("_Toc123").is_err());
    assert!(v.goto_bookmark("Missing").is_err());
    assert!(v.delete_bookmark("Missing").is_err());
    assert_eq!(v.content_revision(), content, "refusals bump nothing");
    v.edit_header_footer(HeaderFooterKind::Header).unwrap();
    assert!(
        v.add_bookmark("HeaderMark").is_err(),
        "header bookmark refused"
    );
    v.close_header_footer().unwrap();
    assert_eq!(
        v.bookmarks(),
        ["StartMark", "BetaMark"],
        "no header bookmark was created: {:?}",
        v.bookmarks()
    );

    // Delete keeps the text; undo brings the mark back.
    assert!(v.goto_bookmark("BetaMark").unwrap());
    v.delete_bookmark("BetaMark").unwrap();
    assert_eq!(v.bookmarks(), ["StartMark"]);
    assert!(body_text(&v).contains("Alpha beta gamma."));
    v.undo().unwrap();
    assert_eq!(v.bookmarks(), ["StartMark", "BetaMark"], "undo restores");

    // Bookmarks and links to them round-trip .docx.
    // "Alpha" sits after StartMark's two 3-byte marks.
    v.nav("caret.docStart", false).unwrap();
    v.set_paragraph_selection_bytes(6, 11);
    v.insert_link(&LinkDestination::Bookmark("BetaMark".into()), None)
        .unwrap();
    let target = dir.join("linked.docx");
    v.save_to(&target).unwrap();
    let mut reopened = DocumentView::open_path(&target).unwrap();
    assert_eq!(reopened.bookmarks(), ["StartMark", "BetaMark"]);
    reopened.nav("caret.docStart", false).unwrap();
    reopened.set_paragraph_selection_bytes(6, 11);
    assert_eq!(
        reopened.link_state(),
        LinkState::One("#BetaMark".into()),
        "bookmark link round-trips"
    );
    assert!(reopened.goto_bookmark("BetaMark").unwrap());
    assert_eq!(reopened.selected_text(), "gamma");

    std::fs::remove_dir_all(&dir).ok();
}

#[test]
fn toc_insert_update_remove_and_honesty() {
    let dir = std::env::temp_dir().join(format!("wc-toc23-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();

    // No table yet: update/remove are no-ops that bump
    // nothing, and bad levels refuse.
    let mut v = view("Alpha\nBody text.\nBeta\nMore text.");
    assert!(!v.has_toc());
    let content = v.content_revision();
    assert!(!v.update_toc().unwrap());
    assert!(!v.remove_toc().unwrap());
    assert!(v.insert_toc(0).is_err());
    assert!(v.insert_toc(10).is_err());
    assert_eq!(
        v.content_revision(),
        content,
        "no-ops/refusals bump nothing"
    );
    assert!(!v.dirty());

    // Headings at two levels, table inserted at the
    // top: title plus one entry per heading.
    v.set_para_style(ParaStyle::Heading1).unwrap();
    v.nav("caret.paraDown", false).unwrap();
    v.nav("caret.paraDown", false).unwrap();
    v.set_para_style(ParaStyle::Heading2).unwrap();
    v.nav("caret.docStart", false).unwrap();
    assert!(!v.insert_toc(3).unwrap(), "inserted, not replaced");
    assert!(v.has_toc());
    let text = body_text(&v);
    assert!(text.contains("Contents"), "title: {text:?}");
    assert!(text.contains("Alpha"), "H1 entry: {text:?}");
    assert!(text.contains("Beta"), "H2 entry: {text:?}");
    // The caret lands after the table, in the first
    // heading paragraph — typing there renames it.
    v.insert_text("Renamed ").unwrap();
    assert!(v.update_toc().unwrap(), "update rebuilds entries");
    let text = body_text(&v);
    assert!(
        text.contains("Renamed Alpha"),
        "entry follows the heading: {text:?}"
    );

    // Re-inserting with fewer levels replaces the table
    // where it stands: the H2 entry goes, one title.
    assert!(v.insert_toc(1).unwrap(), "existing table replaced");
    assert!(v.has_toc());
    let text = body_text(&v);
    assert_eq!(text.matches("Contents").count(), 1, "one title: {text:?}");
    assert!(text.contains("Renamed Alpha"), "H1 entry stays: {text:?}");

    // Round-trip: the reopened table is still a table
    // the engine updates and removes.
    let target = dir.join("toc.docx");
    v.save_to(&target).unwrap();
    let mut reopened = DocumentView::open_path(&target).unwrap();
    assert!(reopened.has_toc(), "TOC survives save/reopen");
    assert!(reopened.update_toc().unwrap());
    assert!(body_text(&reopened).contains("Renamed Alpha"));
    assert!(reopened.remove_toc().unwrap());
    assert!(!reopened.has_toc());
    let text = body_text(&reopened);
    assert!(!text.contains("Contents"), "title removed: {text:?}");
    assert!(text.contains("Renamed Alpha"), "headings stay: {text:?}");
    assert!(text.contains("Beta"), "headings stay: {text:?}");
    let content = reopened.content_revision();
    assert!(!reopened.remove_toc().unwrap(), "second remove is a no-op");
    assert_eq!(reopened.content_revision(), content);

    // Undo walks a removal back.
    reopened.undo().unwrap();
    assert!(reopened.has_toc(), "undo restores the table");

    // No headings: the table still inserts (title, no
    // entries) and removes cleanly.
    let mut v = view("Just body text.");
    assert!(!v.insert_toc(3).unwrap());
    assert!(v.has_toc());
    assert!(body_text(&v).contains("Contents"));
    assert!(v.remove_toc().unwrap());
    assert!(!v.has_toc());

    // A table of figures is not a table of contents:
    // has_toc must not claim it, or Update/Remove would
    // offer actions the engine would not perform.
    use wordcraft_engine::doc::props::CharProps;
    use wordcraft_engine::doc::{InlineObject, Paragraph, para_block};
    let mut doc = Document::from_text("Figure list below.");
    let mut para = Paragraph::with_text("Figures", CharProps::default());
    para.insert_object(
        para.len(),
        InlineObject::Field {
            instr: "TOC \\c \"Figure\" \\h".into(),
            result: String::new(),
            locked: false,
            dirty: false,
            code: false,
            form: String::new(),
        },
        &CharProps::default(),
    )
    .unwrap();
    doc.body.push(para_block(para));
    let v = DocumentView::from_session(Session::new(doc), "b23".into());
    assert!(!v.has_toc(), "TOC \\c is a table of figures");

    // Inserting over a selection never deletes it (Dot
    // PR #40 P2): the bridge collapses to the selection
    // end first, forward or backward, so the selected
    // text stays and the table lands after it.
    for (anchor, focus) in [(6, 10), (10, 6)] {
        let mut v = view("Alpha beta gamma.\nDelta epsilon.");
        v.set_paragraph_selection_bytes(anchor, focus);
        assert_eq!(v.selected_text(), "beta");
        assert!(!v.insert_toc(3).unwrap(), "inserted, not replaced");
        assert!(v.has_toc());
        let text = body_text(&v);
        assert!(
            text.contains("Alpha beta") && text.contains("gamma."),
            "selected text kept ({anchor},{focus}): {text:?}"
        );
        assert!(text.contains("Contents"), "table inserted: {text:?}");
    }

    // A refused insert restores the exact selection it
    // collapsed for the attempt, backward included.
    let mut doc = Document::from_text("Alpha beta gamma.");
    doc.settings.protection = Some("readOnly".into());
    let mut v = DocumentView::from_session(Session::new(doc), "b23".into());
    v.nav("caret.docStart", false).unwrap();
    v.set_paragraph_selection_bytes(10, 6);
    let content = v.content_revision();
    assert!(v.insert_toc(3).is_err(), "read-only insert refused");
    assert_eq!(
        v.paragraph_selection_bytes(),
        (10, 6),
        "backward selection restored exactly"
    );
    assert_eq!(v.selected_text(), "beta");
    assert_eq!(v.content_revision(), content, "refusal bumps nothing");
    assert!(!v.has_toc());

    // An imported TOC range field removes for real
    // (Dot PR #40 P2): the engine's remove alone would
    // leave it standing while claiming success. The
    // bridge converts then removes in one undo step —
    // one undo brings the imported range (title, old
    // entry) back, never a converted table.
    {
        use wordcraft_engine::doc::props::CharProps;
        use wordcraft_engine::doc::{InlineObject, Path};
        let mut doc = Document::from_text("Contents\nOld entry\t9\nAlpha\nBody text.");
        {
            let title = doc.para_mut(StoryRef::Body, &Path::top(0)).unwrap();
            title.props.style = Some("TOCHeading".into());
            let entry = doc.para_mut(StoryRef::Body, &Path::top(1)).unwrap();
            entry.props.style = Some("TOC1".into());
            let n = entry.len();
            entry
                .insert_object(n, InlineObject::FieldEnd, &CharProps::default())
                .unwrap();
            entry
                .insert_object(
                    0,
                    InlineObject::FieldStart {
                        instr: "TOC \\o \"1-3\" \\h".into(),
                        locked: false,
                        dirty: false,
                    },
                    &CharProps::default(),
                )
                .unwrap();
            let heading = doc.para_mut(StoryRef::Body, &Path::top(2)).unwrap();
            heading.props.style = Some("Heading1".into());
        }
        let mut v = DocumentView::from_session(Session::new(doc), "b23".into());
        v.nav("caret.docStart", false).unwrap();
        assert!(v.has_toc(), "imported range counts as a table");
        assert!(v.remove_toc().unwrap(), "imported range removed");
        assert!(!v.has_toc(), "no table left standing: {:?}", body_text(&v));
        let text = body_text(&v);
        assert!(!text.contains("Contents"), "title removed: {text:?}");
        assert!(!text.contains("Old entry"), "entries removed: {text:?}");
        assert!(text.contains("Alpha"), "headings stay: {text:?}");
        assert!(text.contains("Body text."), "body stays: {text:?}");
        let content = v.content_revision();
        assert!(!v.remove_toc().unwrap(), "second remove is a no-op");
        assert_eq!(v.content_revision(), content);
        v.undo().unwrap();
        assert!(v.has_toc(), "one undo restores the imported table");
        let text = body_text(&v);
        assert!(
            text.contains("Contents") && text.contains("Old entry"),
            "undo restores the range as imported: {text:?}"
        );
        v.redo().unwrap();
        assert!(!v.has_toc(), "redo removes it again");

        // A locked imported range is not claimed: remove
        // is the exact no-op, never a success claim.
        let mut doc = Document::from_text("Old entry\t9\nAlpha");
        {
            let entry = doc.para_mut(StoryRef::Body, &Path::top(0)).unwrap();
            let n = entry.len();
            entry
                .insert_object(n, InlineObject::FieldEnd, &CharProps::default())
                .unwrap();
            entry
                .insert_object(
                    0,
                    InlineObject::FieldStart {
                        instr: "TOC \\o \"1-3\" \\h".into(),
                        locked: true,
                        dirty: false,
                    },
                    &CharProps::default(),
                )
                .unwrap();
        }
        let mut v = DocumentView::from_session(Session::new(doc), "b23".into());
        assert!(!v.has_toc(), "locked range is not claimed");
        let content = v.content_revision();
        assert!(!v.remove_toc().unwrap());
        assert_eq!(v.content_revision(), content, "locked no-op bumps nothing");
        assert!(body_text(&v).contains("Old entry"), "locked entry kept");
    }

    // Removing an imported range in a protected
    // document refuses and restores everything: the
    // range still stands, nothing bumps, not dirty.
    // Two imported ranges remove one at a time, each
    // removal real, until none stands.
    {
        use wordcraft_engine::doc::props::CharProps;
        use wordcraft_engine::doc::{InlineObject, Path};
        let range_doc = |text: &str, paras: &[usize], locked: bool| {
            let mut doc = Document::from_text(text);
            for para in paras {
                let entry = doc.para_mut(StoryRef::Body, &Path::top(*para)).unwrap();
                let n = entry.len();
                entry
                    .insert_object(n, InlineObject::FieldEnd, &CharProps::default())
                    .unwrap();
                entry
                    .insert_object(
                        0,
                        InlineObject::FieldStart {
                            instr: "TOC \\o \"1-3\" \\h".into(),
                            locked,
                            dirty: false,
                        },
                        &CharProps::default(),
                    )
                    .unwrap();
            }
            doc
        };
        let mut doc = range_doc("Old entry\t9\nAlpha\nBody text.", &[0], false);
        doc.settings.protection = Some("readOnly".into());
        let mut v = DocumentView::from_session(Session::new(doc), "b23".into());
        v.nav("caret.docStart", false).unwrap();
        assert!(v.has_toc());
        let content = v.content_revision();
        assert!(v.remove_toc().is_err(), "protected remove refused");
        assert!(v.has_toc(), "range still stands after refusal");
        assert!(body_text(&v).contains("Old entry"), "entry kept");
        assert_eq!(v.content_revision(), content, "refusal bumps nothing");
        assert!(!v.dirty(), "refusal records nothing");

        let doc = range_doc(
            "First entry\t9\nAlpha\nSecond entry\t9\nBeta",
            &[0, 2],
            false,
        );
        let mut v = DocumentView::from_session(Session::new(doc), "b23".into());
        v.nav("caret.docStart", false).unwrap();
        assert!(v.remove_toc().unwrap(), "first range removed");
        assert!(v.has_toc(), "second range still stands");
        assert!(
            !body_text(&v).contains("First entry"),
            "{:?}",
            body_text(&v)
        );
        assert!(v.remove_toc().unwrap(), "second range removed");
        assert!(!v.has_toc(), "no range left: {:?}", body_text(&v));
        assert!(
            !body_text(&v).contains("Second entry"),
            "{:?}",
            body_text(&v)
        );
        assert!(body_text(&v).contains("Alpha") && body_text(&v).contains("Beta"));
    }

    // Text sharing a paragraph with an imported TOC
    // range field is not part of the table and must
    // survive remove, update, and replace (Dot PR #40
    // round 2 P2): the engine's conversion folds a
    // prefix into the title paragraph and leaves a
    // suffix styled as an entry, so an unguarded
    // convert-then-remove deleted both. The bridge
    // splits the shared text into its own paragraph
    // first, inside the same undo step.
    {
        use wordcraft_engine::doc::props::CharProps;
        use wordcraft_engine::doc::{InlineObject, Path};
        // One paragraph holds prefix, range, and suffix;
        // it is entry-styled, as an imported entry is.
        let shared_doc = |style: &str| {
            let mut doc =
                Document::from_text("KeepBefore Old entry\t9 KeepAfter\nAlpha\nBody text.");
            {
                let entry = doc.para_mut(StoryRef::Body, &Path::top(0)).unwrap();
                entry.props.style = Some(style.into());
                entry
                    .insert_object(22, InlineObject::FieldEnd, &CharProps::default())
                    .unwrap();
                entry
                    .insert_object(
                        11,
                        InlineObject::FieldStart {
                            instr: "TOC \\o \"1-3\" \\h".into(),
                            locked: false,
                            dirty: false,
                        },
                        &CharProps::default(),
                    )
                    .unwrap();
                let heading = doc.para_mut(StoryRef::Body, &Path::top(1)).unwrap();
                heading.props.style = Some("Heading1".into());
            }
            doc
        };
        let kept = |v: &DocumentView| {
            let text = body_text(v);
            assert!(text.contains("KeepBefore"), "prefix kept: {text:?}");
            assert!(text.contains("KeepAfter"), "suffix kept: {text:?}");
            assert!(
                text.find("KeepBefore") < text.find("KeepAfter"),
                "order kept: {text:?}"
            );
            assert!(text.contains("Alpha"), "heading kept: {text:?}");
            assert!(text.contains("Body text."), "body kept: {text:?}");
            text
        };

        // Remove: the table goes, the shared text stays;
        // one undo brings the shared paragraph back
        // exactly, redo removes the table again.
        let mut v = DocumentView::from_session(Session::new(shared_doc("TOC1")), "b23".into());
        v.nav("caret.docStart", false).unwrap();
        assert!(v.has_toc());
        assert!(v.remove_toc().unwrap(), "shared range removed");
        assert!(!v.has_toc(), "no table left: {:?}", body_text(&v));
        assert!(!kept(&v).contains("Old entry"), "entry removed");
        v.undo().unwrap();
        assert!(v.has_toc(), "one undo restores the imported table");
        assert!(
            body_text(&v).contains("KeepBefore Old entry"),
            "undo restores the shared paragraph: {:?}",
            body_text(&v)
        );
        v.redo().unwrap();
        assert!(!v.has_toc());
        assert!(!kept(&v).contains("Old entry"), "redo removes it again");

        // A `TOCHeading`-styled shared paragraph is not
        // taken as the title either.
        let mut v =
            DocumentView::from_session(Session::new(shared_doc("TOCHeading")), "b23".into());
        v.nav("caret.docStart", false).unwrap();
        assert!(v.remove_toc().unwrap());
        assert!(!kept(&v).contains("Old entry"));

        // Update: entries rebuild around the shared
        // text, and a second update — which would treat
        // an entry-styled suffix paragraph as a stale
        // entry — still keeps both sides. Remove after
        // the updates keeps them too.
        let mut v = DocumentView::from_session(Session::new(shared_doc("TOC1")), "b23".into());
        v.nav("caret.docStart", false).unwrap();
        assert!(v.update_toc().unwrap(), "shared range updates");
        assert!(v.has_toc());
        assert!(!kept(&v).contains("Old entry"), "entry rebuilt");
        assert!(v.update_toc().unwrap(), "second update");
        assert!(!kept(&v).contains("Old entry"));
        assert!(v.remove_toc().unwrap(), "remove after update");
        assert!(!v.has_toc());
        kept(&v);
        v.undo().unwrap();
        assert!(v.has_toc(), "undo restores the updated table");
        kept(&v);

        // Replace (Insert over an existing table): the
        // new table stands where the range was, shared
        // text around it; one undo restores the range.
        let mut v = DocumentView::from_session(Session::new(shared_doc("TOC1")), "b23".into());
        v.nav("caret.docStart", false).unwrap();
        assert!(v.insert_toc(1).unwrap(), "existing table replaced");
        assert!(v.has_toc());
        let text = kept(&v);
        assert!(text.contains("Contents"), "new title: {text:?}");
        assert!(!text.contains("Old entry"), "old entry replaced");
        v.undo().unwrap();
        assert!(
            body_text(&v).contains("KeepBefore Old entry"),
            "one undo restores the shared range: {:?}",
            body_text(&v)
        );

        // Prefix and suffix in different paragraphs of a
        // multi-paragraph range: both survive a remove,
        // the entries between them do not.
        let mut doc = Document::from_text(
            "KeepBefore First entry\t9\nSecond entry\t9 KeepAfter\nAlpha\nBody text.",
        );
        {
            let first = doc.para_mut(StoryRef::Body, &Path::top(0)).unwrap();
            first.props.style = Some("TOC1".into());
            first
                .insert_object(
                    11,
                    InlineObject::FieldStart {
                        instr: "TOC \\o \"1-3\" \\h".into(),
                        locked: false,
                        dirty: false,
                    },
                    &CharProps::default(),
                )
                .unwrap();
            let last = doc.para_mut(StoryRef::Body, &Path::top(1)).unwrap();
            last.props.style = Some("TOC1".into());
            last.insert_object(14, InlineObject::FieldEnd, &CharProps::default())
                .unwrap();
            let heading = doc.para_mut(StoryRef::Body, &Path::top(2)).unwrap();
            heading.props.style = Some("Heading1".into());
        }
        let mut v = DocumentView::from_session(Session::new(doc), "b23".into());
        v.nav("caret.docStart", false).unwrap();
        assert!(v.remove_toc().unwrap(), "multi-paragraph range removed");
        assert!(!v.has_toc());
        let text = kept(&v);
        assert!(!text.contains("First entry"), "entries removed: {text:?}");
        assert!(!text.contains("Second entry"), "entries removed: {text:?}");

        // A protected document refuses all three, and
        // the preservation split never stands without
        // the action it served: text, selection,
        // revision, and dirty flag are exactly as
        // before, and redo survives the refusals.
        let mut v = DocumentView::from_session(Session::new(shared_doc("TOC1")), "b23".into());
        v.nav("caret.docEnd", false).unwrap();
        v.insert_text(" Tail.").unwrap();
        v.undo().unwrap();
        v.session.doc.settings.protection = Some("readOnly".into());
        v.nav("caret.docStart", false).unwrap();
        v.set_paragraph_selection_bytes(0, 4);
        let before = body_text(&v);
        let content = v.content_revision();
        let dirty = v.dirty();
        assert!(v.remove_toc().is_err(), "protected remove refused");
        assert!(v.update_toc().is_err(), "protected update refused");
        assert!(v.insert_toc(1).is_err(), "protected replace refused");
        assert_eq!(body_text(&v), before, "refusals mutate nothing");
        assert_eq!(
            v.paragraph_selection_bytes(),
            (0, 4),
            "selection restored exactly"
        );
        assert_eq!(v.content_revision(), content, "refusals bump nothing");
        assert_eq!(v.dirty(), dirty, "refusals record nothing");
        assert!(v.has_toc(), "range still stands");
        // Redo itself is protection-blocked; lift it to
        // prove the redo stack survived the refusals.
        v.session.doc.settings.protection = None;
        v.redo().unwrap();
        assert!(
            body_text(&v).contains("Tail."),
            "redo kept through refusals: {:?}",
            body_text(&v)
        );
    }

    // Text sharing the inline Field TOC's own
    // paragraph is not part of the table either (Dot
    // PR #40 round 3 P2): the engine's remove/replace
    // deletes that whole paragraph, so a prefix in a
    // non-title style and any suffix after the field
    // are split off first, in the same undo step. A
    // `TOCHeading` prefix is the title and goes with
    // the table. An update deletes no paragraph, so
    // it leaves shared text where it stands. Where a
    // split would orphan the title or move a section
    // break, the action refuses and mutates nothing.
    {
        use wordcraft_engine::doc::props::CharProps;
        use wordcraft_engine::doc::{InlineObject, Path, SectionProps};
        let field = || InlineObject::Field {
            instr: "TOC \\o \"1-3\" \\h".into(),
            result: String::new(),
            locked: false,
            dirty: false,
            code: false,
            form: String::new(),
        };
        // Prefix, field, and suffix in one paragraph,
        // an entry and a heading after it.
        let inline_doc = |style: &str, carrier: bool| {
            let mut doc =
                Document::from_text("KeepBefore KeepAfter\nOld entry\t9\nAlpha\nBody text.");
            {
                let para = doc.para_mut(StoryRef::Body, &Path::top(0)).unwrap();
                para.props.style = Some(style.into());
                if carrier {
                    para.section = Some(Box::new(SectionProps::default()));
                }
                para.insert_object(11, field(), &CharProps::default())
                    .unwrap();
                let entry = doc.para_mut(StoryRef::Body, &Path::top(1)).unwrap();
                entry.props.style = Some("TOC1".into());
                let heading = doc.para_mut(StoryRef::Body, &Path::top(2)).unwrap();
                heading.props.style = Some("Heading1".into());
            }
            doc
        };
        let kept = |v: &DocumentView| {
            let text = body_text(v);
            assert!(text.contains("KeepBefore"), "prefix kept: {text:?}");
            assert!(text.contains("KeepAfter"), "suffix kept: {text:?}");
            assert!(
                text.find("KeepBefore") < text.find("KeepAfter"),
                "order kept: {text:?}"
            );
            assert!(text.contains("Alpha"), "heading kept: {text:?}");
            assert!(text.contains("Body text."), "body kept: {text:?}");
            text
        };
        let sections = |v: &DocumentView| v.session.doc.sections().len();

        // Remove: the table goes, the shared text stays;
        // one undo brings the shared paragraph back
        // exactly, redo removes the table again.
        let mut v =
            DocumentView::from_session(Session::new(inline_doc("TOC1", false)), "b23".into());
        v.nav("caret.docStart", false).unwrap();
        assert!(v.has_toc());
        assert!(v.remove_toc().unwrap(), "shared inline table removed");
        assert!(!v.has_toc(), "no table left: {:?}", body_text(&v));
        assert!(!kept(&v).contains("Old entry"), "entry removed");
        v.undo().unwrap();
        assert!(v.has_toc(), "one undo restores the table");
        assert!(
            body_text(&v).contains("KeepBefore KeepAfter"),
            "undo restores the shared paragraph: {:?}",
            body_text(&v)
        );
        v.redo().unwrap();
        assert!(!v.has_toc());
        assert!(!kept(&v).contains("Old entry"), "redo removes it again");

        // Replace: the new table stands where the field
        // was, shared text around it; one undo restores
        // the shared paragraph.
        let mut v =
            DocumentView::from_session(Session::new(inline_doc("Normal", false)), "b23".into());
        v.nav("caret.docStart", false).unwrap();
        assert!(v.insert_toc(1).unwrap(), "existing table replaced");
        assert!(v.has_toc());
        let text = kept(&v);
        assert!(text.contains("Contents"), "new title: {text:?}");
        assert!(!text.contains("Old entry"), "old entry replaced");
        v.undo().unwrap();
        assert!(
            body_text(&v).contains("KeepBefore KeepAfter"),
            "one undo restores the shared paragraph: {:?}",
            body_text(&v)
        );

        // Update deletes no paragraph: the shared text
        // stays in the field's paragraph, entries
        // rebuild, and a remove afterwards still keeps
        // both sides.
        let mut v =
            DocumentView::from_session(Session::new(inline_doc("TOC1", false)), "b23".into());
        v.nav("caret.docStart", false).unwrap();
        assert!(v.update_toc().unwrap(), "shared inline table updates");
        let text = kept(&v);
        assert!(
            text.contains("KeepBefore KeepAfter"),
            "update leaves shared text in place: {text:?}"
        );
        assert!(!text.contains("Old entry"), "entry rebuilt");
        assert!(v.remove_toc().unwrap(), "remove after update");
        assert!(!v.has_toc());
        kept(&v);

        // A `TOCHeading` prefix is the title: it goes
        // with the table, the suffix after the field
        // stays — on remove and on replace alike.
        let titled_doc = || {
            let mut doc =
                Document::from_text("Contents KeepAfter\nOld entry\t9\nAlpha\nBody text.");
            {
                let para = doc.para_mut(StoryRef::Body, &Path::top(0)).unwrap();
                para.props.style = Some("TOCHeading".into());
                para.insert_object(8, field(), &CharProps::default())
                    .unwrap();
                let entry = doc.para_mut(StoryRef::Body, &Path::top(1)).unwrap();
                entry.props.style = Some("TOC1".into());
                let heading = doc.para_mut(StoryRef::Body, &Path::top(2)).unwrap();
                heading.props.style = Some("Heading1".into());
            }
            doc
        };
        let mut v = DocumentView::from_session(Session::new(titled_doc()), "b23".into());
        v.nav("caret.docStart", false).unwrap();
        assert!(v.remove_toc().unwrap());
        let text = body_text(&v);
        assert!(!text.contains("Contents"), "title removed: {text:?}");
        assert!(text.contains("KeepAfter"), "suffix kept: {text:?}");
        assert!(!text.contains("Old entry"), "entry removed: {text:?}");
        let mut v = DocumentView::from_session(Session::new(titled_doc()), "b23".into());
        v.nav("caret.docStart", false).unwrap();
        assert!(v.insert_toc(1).unwrap(), "titled table replaced");
        let text = body_text(&v);
        assert_eq!(text.matches("Contents").count(), 1, "one title: {text:?}");
        assert!(text.contains("KeepAfter"), "suffix kept: {text:?}");

        // The table's own title above a shared prefix:
        // remove and replace refuse exactly (a split
        // would orphan or duplicate the title), an
        // update still runs in place.
        let title_above_doc = || {
            let mut doc = Document::from_text(
                "Contents\nKeepBefore KeepAfter\nOld entry\t9\nAlpha\nBody text.",
            );
            {
                let title = doc.para_mut(StoryRef::Body, &Path::top(0)).unwrap();
                title.props.style = Some("TOCHeading".into());
                let para = doc.para_mut(StoryRef::Body, &Path::top(1)).unwrap();
                para.props.style = Some("Normal".into());
                para.insert_object(11, field(), &CharProps::default())
                    .unwrap();
                let entry = doc.para_mut(StoryRef::Body, &Path::top(2)).unwrap();
                entry.props.style = Some("TOC1".into());
                let heading = doc.para_mut(StoryRef::Body, &Path::top(3)).unwrap();
                heading.props.style = Some("Heading1".into());
            }
            doc
        };
        let mut v = DocumentView::from_session(Session::new(title_above_doc()), "b23".into());
        v.nav("caret.docEnd", false).unwrap();
        v.insert_text(" Tail.").unwrap();
        v.undo().unwrap();
        v.nav("caret.docStart", false).unwrap();
        let before = body_text(&v);
        let content = v.content_revision();
        assert!(v.remove_toc().is_err(), "title-above remove refused");
        assert!(v.insert_toc(1).is_err(), "title-above replace refused");
        assert_eq!(body_text(&v), before, "refusals mutate nothing");
        assert_eq!(v.content_revision(), content, "refusals bump nothing");
        assert!(v.has_toc(), "table still stands");
        v.redo().unwrap();
        assert!(
            body_text(&v).contains("Tail."),
            "redo kept through refusals: {:?}",
            body_text(&v)
        );
        v.undo().unwrap();
        assert!(v.update_toc().unwrap(), "update runs in place");
        let text = kept(&v);
        assert!(text.contains("Contents"), "title kept: {text:?}");
        assert!(!text.contains("Old entry"), "entry rebuilt: {text:?}");

        // A suffix alone under the title splits without
        // breaking adjacency: remove takes title and
        // table, keeps the suffix.
        let mut doc = Document::from_text("Contents\nKeepAfter\nOld entry\t9\nAlpha\nBody text.");
        {
            let title = doc.para_mut(StoryRef::Body, &Path::top(0)).unwrap();
            title.props.style = Some("TOCHeading".into());
            let para = doc.para_mut(StoryRef::Body, &Path::top(1)).unwrap();
            para.insert_object(0, field(), &CharProps::default())
                .unwrap();
            let entry = doc.para_mut(StoryRef::Body, &Path::top(2)).unwrap();
            entry.props.style = Some("TOC1".into());
            let heading = doc.para_mut(StoryRef::Body, &Path::top(3)).unwrap();
            heading.props.style = Some("Heading1".into());
        }
        let mut v = DocumentView::from_session(Session::new(doc), "b23".into());
        v.nav("caret.docStart", false).unwrap();
        assert!(v.remove_toc().unwrap());
        let text = body_text(&v);
        assert!(!text.contains("Contents"), "title removed: {text:?}");
        assert!(text.contains("KeepAfter"), "suffix kept: {text:?}");
        assert!(!v.has_toc());

        // Section-break carrier, suffix sharing it:
        // replace refuses exactly (the split would move
        // the rebuilt entries into the section before
        // the break), update runs in place, and remove
        // preserves the suffix as the carrier — the
        // break stays, after the kept text.
        let mut doc = titled_doc();
        doc.para_mut(StoryRef::Body, &Path::top(0)).unwrap().section =
            Some(Box::new(SectionProps::default()));
        let mut v = DocumentView::from_session(Session::new(doc), "b23".into());
        v.nav("caret.docStart", false).unwrap();
        assert_eq!(sections(&v), 2, "carrier ends the first section");
        let before = body_text(&v);
        let content = v.content_revision();
        assert!(v.insert_toc(1).is_err(), "carrier replace refused");
        assert_eq!(body_text(&v), before, "refusal mutates nothing");
        assert_eq!(v.content_revision(), content, "refusal bumps nothing");
        assert!(v.update_toc().unwrap(), "carrier update in place");
        assert_eq!(sections(&v), 2, "update keeps the break");
        assert!(
            body_text(&v).contains("Contents KeepAfter"),
            "suffix stays in the carrier: {:?}",
            body_text(&v)
        );
        assert!(v.remove_toc().unwrap(), "carrier remove preserves");
        assert!(!v.has_toc());
        let text = body_text(&v);
        assert!(!text.contains("Contents"), "title removed: {text:?}");
        assert!(text.contains("KeepAfter"), "suffix kept: {text:?}");
        assert_eq!(sections(&v), 2, "remove keeps the section break");
        let carrier = v.session.doc.sections()[0].0;
        assert!(
            v.session.doc.body[carrier]
                .as_para()
                .is_some_and(|para| para.plain_text().contains("KeepAfter")),
            "the kept suffix carries the break"
        );
        v.undo().unwrap();
        assert!(v.has_toc(), "one undo restores the carrier table");
        assert_eq!(sections(&v), 2);

        // Section-break carrier, prefix alone: the
        // break stays on the field's paragraph, so
        // remove and replace both preserve exactly.
        let prefix_carrier_doc = || {
            let mut doc = Document::from_text("KeepBefore \nOld entry\t9\nAlpha\nBody text.");
            {
                let para = doc.para_mut(StoryRef::Body, &Path::top(0)).unwrap();
                para.props.style = Some("Normal".into());
                para.section = Some(Box::new(SectionProps::default()));
                let n = para.len();
                para.insert_object(n, field(), &CharProps::default())
                    .unwrap();
                let entry = doc.para_mut(StoryRef::Body, &Path::top(1)).unwrap();
                entry.props.style = Some("TOC1".into());
                let heading = doc.para_mut(StoryRef::Body, &Path::top(2)).unwrap();
                heading.props.style = Some("Heading1".into());
            }
            doc
        };
        let mut v = DocumentView::from_session(Session::new(prefix_carrier_doc()), "b23".into());
        v.nav("caret.docStart", false).unwrap();
        assert!(v.remove_toc().unwrap(), "prefix carrier removed");
        assert!(body_text(&v).contains("KeepBefore"), "prefix kept");
        assert_eq!(sections(&v), 2, "break kept on the emptied carrier");
        let mut v = DocumentView::from_session(Session::new(prefix_carrier_doc()), "b23".into());
        v.nav("caret.docStart", false).unwrap();
        assert!(v.insert_toc(1).unwrap(), "prefix carrier replaced");
        let text = body_text(&v);
        assert!(text.contains("KeepBefore"), "prefix kept: {text:?}");
        assert!(text.contains("Contents"), "new title: {text:?}");
        assert_eq!(sections(&v), 2, "break kept through replace");

        // Both sides sharing the carrier paragraph:
        // replace refuses, remove keeps both sides and
        // the break (the suffix carries it, after the
        // entries it moved past).
        let mut v =
            DocumentView::from_session(Session::new(inline_doc("Normal", true)), "b23".into());
        v.nav("caret.docStart", false).unwrap();
        assert_eq!(sections(&v), 2);
        assert!(
            v.insert_toc(1).is_err(),
            "both-shared carrier replace refused"
        );
        assert!(v.remove_toc().unwrap(), "both-shared carrier removed");
        assert!(!kept(&v).contains("Old entry"), "entry removed");
        assert_eq!(sections(&v), 2, "break kept through remove");
        v.undo().unwrap();
        assert!(
            body_text(&v).contains("KeepBefore KeepAfter"),
            "one undo restores the shared carrier: {:?}",
            body_text(&v)
        );
        assert_eq!(sections(&v), 2);

        // A protected document refuses all three, and
        // the preservation split never stands without
        // the action it served: text, selection,
        // revision, and dirty flag are exactly as
        // before, and redo survives the refusals.
        let mut v =
            DocumentView::from_session(Session::new(inline_doc("TOC1", false)), "b23".into());
        v.nav("caret.docEnd", false).unwrap();
        v.insert_text(" Tail.").unwrap();
        v.undo().unwrap();
        v.session.doc.settings.protection = Some("readOnly".into());
        v.nav("caret.docStart", false).unwrap();
        v.set_paragraph_selection_bytes(0, 4);
        let before = body_text(&v);
        let content = v.content_revision();
        let dirty = v.dirty();
        assert!(v.remove_toc().is_err(), "protected remove refused");
        assert!(v.update_toc().is_err(), "protected update refused");
        assert!(v.insert_toc(1).is_err(), "protected replace refused");
        assert_eq!(body_text(&v), before, "refusals mutate nothing");
        assert_eq!(
            v.paragraph_selection_bytes(),
            (0, 4),
            "selection restored exactly"
        );
        assert_eq!(v.content_revision(), content, "refusals bump nothing");
        assert_eq!(v.dirty(), dirty, "refusals record nothing");
        assert!(v.has_toc(), "table still stands");
        v.session.doc.settings.protection = None;
        v.redo().unwrap();
        assert!(
            body_text(&v).contains("Tail."),
            "redo kept through refusals: {:?}",
            body_text(&v)
        );

        // The range shape's carrier check: a prefix in
        // the carrier first paragraph of a
        // multi-paragraph range — update and replace
        // refuse exactly (the conversion would move or
        // absorb the break), remove preserves with the
        // break handed back to the prefix paragraph.
        let range_carrier_doc = || {
            let mut doc = Document::from_text(
                "KeepBefore First entry\t9\nSecond entry\t9\nAlpha\nBody text.",
            );
            {
                let first = doc.para_mut(StoryRef::Body, &Path::top(0)).unwrap();
                first.props.style = Some("TOC1".into());
                first.section = Some(Box::new(SectionProps::default()));
                first
                    .insert_object(
                        11,
                        InlineObject::FieldStart {
                            instr: "TOC \\o \"1-3\" \\h".into(),
                            locked: false,
                            dirty: false,
                        },
                        &CharProps::default(),
                    )
                    .unwrap();
                let last = doc.para_mut(StoryRef::Body, &Path::top(1)).unwrap();
                last.props.style = Some("TOC1".into());
                let n = last.len();
                last.insert_object(n, InlineObject::FieldEnd, &CharProps::default())
                    .unwrap();
                let heading = doc.para_mut(StoryRef::Body, &Path::top(2)).unwrap();
                heading.props.style = Some("Heading1".into());
            }
            doc
        };
        let mut v = DocumentView::from_session(Session::new(range_carrier_doc()), "b23".into());
        v.nav("caret.docStart", false).unwrap();
        assert_eq!(sections(&v), 2);
        let before = body_text(&v);
        let content = v.content_revision();
        assert!(v.update_toc().is_err(), "range carrier update refused");
        assert!(v.insert_toc(1).is_err(), "range carrier replace refused");
        assert_eq!(body_text(&v), before, "refusals mutate nothing");
        assert_eq!(v.content_revision(), content, "refusals bump nothing");
        assert!(v.remove_toc().unwrap(), "range carrier remove preserves");
        assert!(!v.has_toc());
        let text = body_text(&v);
        assert!(text.contains("KeepBefore"), "prefix kept: {text:?}");
        assert!(!text.contains("First entry"), "entries removed: {text:?}");
        assert!(!text.contains("Second entry"), "entries removed: {text:?}");
        assert_eq!(sections(&v), 2, "break kept through remove");
        let carrier = v.session.doc.sections()[0].0;
        assert!(
            v.session.doc.body[carrier]
                .as_para()
                .is_some_and(|para| para.plain_text().contains("KeepBefore")),
            "the kept prefix carries the break"
        );
        v.undo().unwrap();
        assert!(v.has_toc(), "one undo restores the range");
        assert_eq!(sections(&v), 2);

        // One paragraph holding prefix, range, suffix,
        // and the break: the suffix takes the break, so
        // an update preserves all of it in place.
        let mut doc = Document::from_text("KeepBefore Old entry\t9 KeepAfter\nAlpha\nBody text.");
        {
            let para = doc.para_mut(StoryRef::Body, &Path::top(0)).unwrap();
            para.props.style = Some("TOC1".into());
            para.section = Some(Box::new(SectionProps::default()));
            para.insert_object(22, InlineObject::FieldEnd, &CharProps::default())
                .unwrap();
            para.insert_object(
                11,
                InlineObject::FieldStart {
                    instr: "TOC \\o \"1-3\" \\h".into(),
                    locked: false,
                    dirty: false,
                },
                &CharProps::default(),
            )
            .unwrap();
            let heading = doc.para_mut(StoryRef::Body, &Path::top(1)).unwrap();
            heading.props.style = Some("Heading1".into());
        }
        let mut v = DocumentView::from_session(Session::new(doc), "b23".into());
        v.nav("caret.docStart", false).unwrap();
        assert!(v.update_toc().unwrap(), "single-paragraph carrier updates");
        assert!(!kept(&v).contains("Old entry"), "entry rebuilt");
        assert_eq!(sections(&v), 2, "break kept through update");
        assert!(v.remove_toc().unwrap(), "remove after carrier update");
        kept(&v);
        assert_eq!(sections(&v), 2, "break kept through remove");

        // A prefix alone in a single-paragraph range
        // carrier: update and replace refuse (the
        // converted table would take the break and the
        // rebuilt entries would land after it), remove
        // preserves with the break on the emptied
        // carrier.
        let mut doc = Document::from_text("KeepBefore Old entry\t9\nAlpha\nBody text.");
        {
            let para = doc.para_mut(StoryRef::Body, &Path::top(0)).unwrap();
            para.props.style = Some("TOC1".into());
            para.section = Some(Box::new(SectionProps::default()));
            let n = para.len();
            para.insert_object(n, InlineObject::FieldEnd, &CharProps::default())
                .unwrap();
            para.insert_object(
                11,
                InlineObject::FieldStart {
                    instr: "TOC \\o \"1-3\" \\h".into(),
                    locked: false,
                    dirty: false,
                },
                &CharProps::default(),
            )
            .unwrap();
            let heading = doc.para_mut(StoryRef::Body, &Path::top(1)).unwrap();
            heading.props.style = Some("Heading1".into());
        }
        let mut v = DocumentView::from_session(Session::new(doc), "b23".into());
        v.nav("caret.docStart", false).unwrap();
        assert_eq!(sections(&v), 2);
        assert!(
            v.update_toc().is_err(),
            "prefix-only carrier update refused"
        );
        assert!(
            v.insert_toc(1).is_err(),
            "prefix-only carrier replace refused"
        );
        assert!(v.remove_toc().unwrap(), "prefix-only carrier removed");
        let text = body_text(&v);
        assert!(text.contains("KeepBefore"), "prefix kept: {text:?}");
        assert!(!text.contains("Old entry"), "entry removed: {text:?}");
        assert_eq!(sections(&v), 2, "break kept through remove");

        // A range prefix under the title refuses every
        // action: even an update's split would strand
        // the title for the next remove.
        let mut doc = Document::from_text("Contents\nKeepBefore Old entry\t9\nAlpha\nBody text.");
        {
            let title = doc.para_mut(StoryRef::Body, &Path::top(0)).unwrap();
            title.props.style = Some("TOCHeading".into());
            let entry = doc.para_mut(StoryRef::Body, &Path::top(1)).unwrap();
            entry.props.style = Some("TOC1".into());
            let n = entry.len();
            entry
                .insert_object(n, InlineObject::FieldEnd, &CharProps::default())
                .unwrap();
            entry
                .insert_object(
                    11,
                    InlineObject::FieldStart {
                        instr: "TOC \\o \"1-3\" \\h".into(),
                        locked: false,
                        dirty: false,
                    },
                    &CharProps::default(),
                )
                .unwrap();
            let heading = doc.para_mut(StoryRef::Body, &Path::top(2)).unwrap();
            heading.props.style = Some("Heading1".into());
        }
        let mut v = DocumentView::from_session(Session::new(doc), "b23".into());
        v.nav("caret.docStart", false).unwrap();
        let before = body_text(&v);
        let content = v.content_revision();
        assert!(v.update_toc().is_err(), "range title update refused");
        assert!(v.insert_toc(1).is_err(), "range title replace refused");
        assert!(v.remove_toc().is_err(), "range title remove refused");
        assert_eq!(body_text(&v), before, "refusals mutate nothing");
        assert_eq!(v.content_revision(), content, "refusals bump nothing");
        assert!(v.has_toc(), "range still stands");
    }

    // Quoted arguments and two tables (Dot PR #40
    // round 4 P2): the bridge once split the field
    // instruction on whitespace, so a quoted style
    // name holding `\c`/`\a` read as a table of
    // figures while the engine's parser kept the
    // quoted argument whole and acted on that table.
    // With a second, plain table below, preservation
    // split the second table's paragraph while the
    // engine deleted the first table's shared text.
    // The bridge now parses with the engine's own
    // `FieldCode`, so identity cannot drift: the
    // first table is the target, its shared text is
    // preserved in the same undo step, and the second
    // table stands untouched until a later action.
    {
        use wordcraft_engine::doc::props::CharProps;
        use wordcraft_engine::doc::{InlineObject, Path};
        let field = |instr: &str| InlineObject::Field {
            instr: instr.into(),
            result: String::new(),
            locked: false,
            dirty: false,
            code: false,
            form: String::new(),
        };
        // A quoted `\t` style name holding an escaped
        // quote and both figures switches as text.
        let quoted = "TOC \\o \"1-3\" \\t \"Appendix \\\" \\c \\a Style,1\" \\h";
        let plain = "TOC \\o \"1-3\" \\h";

        // Identity table: one field, claimed exactly
        // when the engine would act on it.
        for (instr, claimed) in [
            (quoted, true),
            ("TOC \\o \"1-3\" \\d \" \\c \" \\h", true),
            ("\"TOC\" \\o \"1-3\" \\h", true),
            ("=TOC \\o \"1-3\" \\h", true),
            ("TOC \\a \"Caption \\o\" \\h", false),
            ("TOC \\c\"Figure\" \\h", false),
        ] {
            let mut doc = Document::from_text("Contents\nAlpha");
            let para = doc.para_mut(StoryRef::Body, &Path::top(0)).unwrap();
            para.props.style = Some("TOCHeading".into());
            let n = para.len();
            para.insert_object(n, field(instr), &CharProps::default())
                .unwrap();
            let v = DocumentView::from_session(Session::new(doc), "b23".into());
            assert_eq!(v.has_toc(), claimed, "identity for {instr:?}");
        }

        // Two inline tables, the quoted one first, both
        // sharing their paragraph with kept text.
        let two_doc = || {
            let mut doc = Document::from_text(
                "KeepBefore KeepAfter\nOld entry\t9\nAlpha\n\
                 SecondBefore SecondAfter\nSecond entry\t9\nBeta\nBody text.",
            );
            for (block, style) in [
                (0, "Normal"),
                (1, "TOC1"),
                (2, "Heading1"),
                (3, "Normal"),
                (4, "TOC1"),
                (5, "Heading1"),
            ] {
                doc.para_mut(StoryRef::Body, &Path::top(block))
                    .unwrap()
                    .props
                    .style = Some(style.into());
            }
            doc.para_mut(StoryRef::Body, &Path::top(0))
                .unwrap()
                .insert_object(11, field(quoted), &CharProps::default())
                .unwrap();
            doc.para_mut(StoryRef::Body, &Path::top(3))
                .unwrap()
                .insert_object(13, field(plain), &CharProps::default())
                .unwrap();
            doc
        };
        let kept = |v: &DocumentView| {
            let text = body_text(v);
            for kept in [
                "KeepBefore",
                "KeepAfter",
                "SecondBefore",
                "SecondAfter",
                "Alpha",
                "Beta",
                "Body text.",
            ] {
                assert!(text.contains(kept), "{kept} kept: {text:?}");
            }
            text
        };

        // Remove acts on the quoted first table only:
        // its shared text stays, the second table and
        // its entry stand, one undo restores both
        // tables and the shared paragraph exactly, and
        // a second remove reaches the second table.
        let mut v = DocumentView::from_session(Session::new(two_doc()), "b23".into());
        v.nav("caret.docStart", false).unwrap();
        assert!(v.has_toc(), "quoted table claimed");
        assert!(v.remove_toc().unwrap(), "first table removed");
        let text = kept(&v);
        assert!(!text.contains("Old entry"), "first entry removed: {text:?}");
        assert!(
            text.contains("Second entry"),
            "second table stands: {text:?}"
        );
        assert!(v.has_toc(), "second table still claimed");
        v.undo().unwrap();
        let text = kept(&v);
        assert!(
            text.contains("KeepBefore KeepAfter") && text.contains("Old entry"),
            "one undo restores the quoted table exactly: {text:?}"
        );
        v.redo().unwrap();
        assert!(!kept(&v).contains("Old entry"), "redo removes it again");
        assert!(v.remove_toc().unwrap(), "second table removed");
        let text = kept(&v);
        assert!(
            !text.contains("Second entry"),
            "second entry removed: {text:?}"
        );
        assert!(!v.has_toc(), "no table left: {text:?}");

        // Replace rebuilds where the quoted table
        // stands, shared text and second table kept;
        // one undo restores it.
        let mut v = DocumentView::from_session(Session::new(two_doc()), "b23".into());
        v.nav("caret.docStart", false).unwrap();
        assert!(v.insert_toc(1).unwrap(), "quoted table replaced");
        let text = kept(&v);
        assert_eq!(text.matches("Contents").count(), 1, "one title: {text:?}");
        assert!(!text.contains("Old entry"), "old entry replaced: {text:?}");
        assert!(
            text.contains("Second entry"),
            "second table stands: {text:?}"
        );
        v.undo().unwrap();
        assert!(
            body_text(&v).contains("KeepBefore KeepAfter"),
            "one undo restores the shared paragraph: {:?}",
            body_text(&v)
        );

        // Update rebuilds the quoted table in place,
        // shared text where it stands, second table
        // untouched; removes then take them in order.
        let mut v = DocumentView::from_session(Session::new(two_doc()), "b23".into());
        v.nav("caret.docStart", false).unwrap();
        assert!(v.update_toc().unwrap(), "quoted table updates");
        let text = kept(&v);
        assert!(
            text.contains("KeepBefore KeepAfter"),
            "update leaves shared text in place: {text:?}"
        );
        assert!(!text.contains("Old entry"), "entry rebuilt: {text:?}");
        assert!(
            text.contains("Second entry"),
            "second table stands: {text:?}"
        );
        assert!(v.remove_toc().unwrap(), "first table removed after update");
        assert!(kept(&v).contains("Second entry"), "second table stands");
        assert!(v.remove_toc().unwrap(), "second table removed");
        assert!(!v.has_toc(), "no table left: {:?}", body_text(&v));
        kept(&v);

        // An imported quoted range above a plain inline
        // table: the engine acts on its inline field
        // first, so the range stands through the first
        // remove and is converted and removed by the
        // second, shared text kept throughout.
        let mut doc = Document::from_text(
            "RangeBefore RangeEntry RangeAfter\nAlpha\n\
             SecondBefore SecondAfter\nSecond entry\t9\nBeta",
        );
        for (block, style) in [
            (0, "TOC1"),
            (1, "Heading1"),
            (2, "Normal"),
            (3, "TOC1"),
            (4, "Heading1"),
        ] {
            doc.para_mut(StoryRef::Body, &Path::top(block))
                .unwrap()
                .props
                .style = Some(style.into());
        }
        {
            let para = doc.para_mut(StoryRef::Body, &Path::top(0)).unwrap();
            para.insert_object(22, InlineObject::FieldEnd, &CharProps::default())
                .unwrap();
            para.insert_object(
                12,
                InlineObject::FieldStart {
                    instr: quoted.into(),
                    locked: false,
                    dirty: false,
                },
                &CharProps::default(),
            )
            .unwrap();
        }
        doc.para_mut(StoryRef::Body, &Path::top(2))
            .unwrap()
            .insert_object(13, field(plain), &CharProps::default())
            .unwrap();
        let mut v = DocumentView::from_session(Session::new(doc), "b23".into());
        v.nav("caret.docStart", false).unwrap();
        assert!(v.has_toc());
        assert!(v.remove_toc().unwrap(), "inline table removed first");
        let text = body_text(&v);
        assert!(text.contains("RangeEntry"), "range stands: {text:?}");
        assert!(
            !text.contains("Second entry"),
            "inline entry removed: {text:?}"
        );
        assert!(
            text.contains("RangeBefore") && text.contains("RangeAfter"),
            "{text:?}"
        );
        assert!(
            text.contains("SecondBefore") && text.contains("SecondAfter"),
            "{text:?}"
        );
        assert!(v.has_toc(), "range still claimed");
        v.undo().unwrap();
        assert!(
            body_text(&v).contains("Second entry"),
            "one undo restores the inline table: {:?}",
            body_text(&v)
        );
        v.redo().unwrap();
        assert!(v.remove_toc().unwrap(), "range removed second");
        let text = body_text(&v);
        assert!(
            !text.contains("RangeEntry"),
            "range entry removed: {text:?}"
        );
        assert!(
            text.contains("RangeBefore") && text.contains("RangeAfter"),
            "{text:?}"
        );
        assert!(!v.has_toc(), "no table left: {text:?}");

        // A second field sharing the target's own
        // paragraph splits off with the suffix and is
        // preserved, not refused: removes take the
        // tables in order, undo walks both back.
        let mut doc = Document::from_text("KeepBefore KeepAfter\nOld entry\t9\nAlpha\nBody text.");
        for (block, style) in [(0, "Normal"), (1, "TOC1"), (2, "Heading1")] {
            doc.para_mut(StoryRef::Body, &Path::top(block))
                .unwrap()
                .props
                .style = Some(style.into());
        }
        {
            let para = doc.para_mut(StoryRef::Body, &Path::top(0)).unwrap();
            let n = para.len();
            para.insert_object(n, field(plain), &CharProps::default())
                .unwrap();
            para.insert_object(11, field(quoted), &CharProps::default())
                .unwrap();
        }
        let mut v = DocumentView::from_session(Session::new(doc), "b23".into());
        v.nav("caret.docStart", false).unwrap();
        assert!(v.remove_toc().unwrap(), "first table removed");
        let text = body_text(&v);
        assert!(
            text.contains("KeepBefore") && text.contains("KeepAfter"),
            "{text:?}"
        );
        assert!(!text.contains("Old entry"), "entry removed: {text:?}");
        assert!(v.has_toc(), "second field preserved");
        assert!(v.remove_toc().unwrap(), "second table removed");
        assert!(!v.has_toc(), "no table left: {:?}", body_text(&v));
        v.undo().unwrap();
        assert!(v.has_toc(), "undo restores the second table");
        v.undo().unwrap();
        assert!(
            body_text(&v).contains("KeepBefore KeepAfter"),
            "undo restores the shared paragraph: {:?}",
            body_text(&v)
        );

        // Update with a second (and third) inline TOC
        // in the same carrier paragraph refuses and
        // mutates nothing (Dot PR #40 rounds 5-6 P2):
        // the engine's regenerate clears the cached
        // result of every TOC field in that paragraph
        // before its layout passes, so an in-place
        // update would destroy the other tables'
        // caches and write page numbers computed from
        // the cleared state. Remove/replace still
        // split the other field off and preserve it
        // (above); update refuses until it is moved
        // out — section-break carrier included, with
        // text, caches, selection, revision, dirty
        // flag, and redo exactly as they stood.
        {
            let cached = |instr: &str, result: &str| InlineObject::Field {
                instr: instr.into(),
                result: result.into(),
                locked: false,
                dirty: false,
                code: false,
                form: String::new(),
            };
            let same_carrier_doc = |carrier: bool| {
                let mut doc =
                    Document::from_text("KeepBefore KeepAfter\nOld entry\t9\nAlpha\nBody text.");
                for (block, style) in [(0, "Normal"), (1, "TOC1"), (2, "Heading1")] {
                    doc.para_mut(StoryRef::Body, &Path::top(block))
                        .unwrap()
                        .props
                        .style = Some(style.into());
                }
                let para = doc.para_mut(StoryRef::Body, &Path::top(0)).unwrap();
                if carrier {
                    para.section = Some(Box::new(wordcraft_engine::doc::SectionProps::default()));
                }
                let n = para.len();
                para.insert_object(n, cached(plain, "ThirdCache"), &CharProps::default())
                    .unwrap();
                para.insert_object(n, cached(plain, "SecondCache"), &CharProps::default())
                    .unwrap();
                para.insert_object(11, cached(quoted, "FirstCache"), &CharProps::default())
                    .unwrap();
                doc
            };
            let caches = |v: &DocumentView| {
                v.session.doc.body[0]
                    .as_para()
                    .unwrap()
                    .objects
                    .iter()
                    .filter_map(|object| match object {
                        InlineObject::Field { result, .. } => Some(result.clone()),
                        _ => None,
                    })
                    .collect::<Vec<_>>()
            };

            // Plain carrier: refusal is exact, redo kept.
            let mut v =
                DocumentView::from_session(Session::new(same_carrier_doc(false)), "b23".into());
            v.nav("caret.docEnd", false).unwrap();
            v.insert_text(" Tail.").unwrap();
            v.undo().unwrap();
            v.nav("caret.docStart", false).unwrap();
            v.set_paragraph_selection_bytes(0, 4);
            let before = body_text(&v);
            let content = v.content_revision();
            let dirty = v.dirty();
            let err = v.update_toc().unwrap_err();
            assert!(
                err.contains("shares this one's paragraph"),
                "refusal says why: {err}"
            );
            assert_eq!(body_text(&v), before, "refusal mutates nothing");
            assert_eq!(
                caches(&v),
                ["FirstCache", "SecondCache", "ThirdCache"],
                "refusal keeps every cache"
            );
            assert_eq!(
                v.paragraph_selection_bytes(),
                (0, 4),
                "selection kept exactly"
            );
            assert_eq!(v.content_revision(), content, "refusal bumps nothing");
            assert_eq!(v.dirty(), dirty, "refusal records nothing");
            assert!(v.has_toc(), "tables still stand");
            v.redo().unwrap();
            assert!(
                body_text(&v).contains("Tail."),
                "redo kept through the refusal: {:?}",
                body_text(&v)
            );

            // The section-break carrier shape refuses the
            // same way: break and caches stay put.
            let mut v =
                DocumentView::from_session(Session::new(same_carrier_doc(true)), "b23".into());
            v.nav("caret.docStart", false).unwrap();
            assert_eq!(v.session.doc.sections().len(), 2);
            let before = body_text(&v);
            assert!(v.update_toc().is_err(), "carrier update refused");
            assert_eq!(body_text(&v), before, "refusal mutates nothing");
            assert_eq!(
                caches(&v),
                ["FirstCache", "SecondCache", "ThirdCache"],
                "carrier refusal keeps every cache"
            );
            assert_eq!(v.session.doc.sections().len(), 2, "break kept");
            assert!(
                v.session.doc.body[0]
                    .as_para()
                    .is_some_and(|para| para.section.is_some()),
                "break stays on the carrier"
            );

            // Long-cache page boundary (round 6): the
            // second cache is long enough to push the
            // heading over the page boundary, so an
            // update computing numbers with it cleared
            // would write the entry as page 1 while the
            // heading finally stands on page 2. The
            // refusal leaves the old entry's final
            // number (9) standing — no wrong number is
            // ever written — with caches and
            // instructions exactly as imported.
            let long_cache = "CacheWord ".repeat(400);
            let mut doc =
                Document::from_text("KeepBefore KeepAfter\nOld entry\t9\nAlpha\nBody text.");
            for (block, style) in [(0, "Normal"), (1, "TOC1"), (2, "Heading1")] {
                doc.para_mut(StoryRef::Body, &Path::top(block))
                    .unwrap()
                    .props
                    .style = Some(style.into());
            }
            {
                let para = doc.para_mut(StoryRef::Body, &Path::top(0)).unwrap();
                let n = para.len();
                para.insert_object(n, cached(plain, &long_cache), &CharProps::default())
                    .unwrap();
                para.insert_object(11, cached(quoted, "FirstCache"), &CharProps::default())
                    .unwrap();
            }
            let instrs = |v: &DocumentView| {
                v.session.doc.body[0]
                    .as_para()
                    .unwrap()
                    .objects
                    .iter()
                    .filter_map(|object| match object {
                        InlineObject::Field { instr, .. } => Some(instr.clone()),
                        _ => None,
                    })
                    .collect::<Vec<_>>()
            };
            let mut v = DocumentView::from_session(Session::new(doc), "b23".into());
            v.nav("caret.docStart", false).unwrap();
            let before = body_text(&v);
            let content = v.content_revision();
            assert!(v.update_toc().is_err(), "long-cache update refused");
            assert_eq!(body_text(&v), before, "refusal mutates nothing");
            assert_eq!(v.content_revision(), content, "refusal bumps nothing");
            assert_eq!(
                caches(&v),
                ["FirstCache", long_cache.as_str()],
                "long cache stands exactly"
            );
            assert_eq!(
                instrs(&v),
                [quoted, plain],
                "instructions stand exactly as imported"
            );
            let text = body_text(&v);
            assert!(
                text.contains("Old entry\t9"),
                "final number is the old entry's, untouched: {text:?}"
            );
            assert!(
                !text.contains("Alpha\t1") && !text.contains("Alpha\t2"),
                "no number computed from the cleared state: {text:?}"
            );
        }

        // A TOC range wholly in the inline table's
        // shared suffix likewise splits off with the
        // text and stands, then removes on its own.
        let mut doc =
            Document::from_text("KeepBefore KeepAfter RangeEntry RangeAfter\nOld entry\t9\nAlpha");
        for (block, style) in [(0, "Normal"), (1, "TOC1"), (2, "Heading1")] {
            doc.para_mut(StoryRef::Body, &Path::top(block))
                .unwrap()
                .props
                .style = Some(style.into());
        }
        {
            let para = doc.para_mut(StoryRef::Body, &Path::top(0)).unwrap();
            para.insert_object(31, InlineObject::FieldEnd, &CharProps::default())
                .unwrap();
            para.insert_object(
                21,
                InlineObject::FieldStart {
                    instr: plain.into(),
                    locked: false,
                    dirty: false,
                },
                &CharProps::default(),
            )
            .unwrap();
            para.insert_object(11, field(quoted), &CharProps::default())
                .unwrap();
        }
        let mut v = DocumentView::from_session(Session::new(doc), "b23".into());
        v.nav("caret.docStart", false).unwrap();
        assert!(v.remove_toc().unwrap(), "inline table removed");
        let text = body_text(&v);
        assert!(!text.contains("Old entry"), "entry removed: {text:?}");
        assert!(text.contains("RangeEntry"), "range preserved: {text:?}");
        assert!(
            text.contains("KeepBefore")
                && text.contains("KeepAfter")
                && text.contains("RangeAfter"),
            "{text:?}"
        );
        assert!(v.has_toc(), "range still claimed");
        assert!(v.remove_toc().unwrap(), "range removed second");
        let text = body_text(&v);
        assert!(
            !text.contains("RangeEntry"),
            "range entry removed: {text:?}"
        );
        assert!(
            text.contains("KeepAfter") && text.contains("RangeAfter"),
            "{text:?}"
        );
        assert!(!v.has_toc(), "no table left: {text:?}");
        v.undo().unwrap();
        assert!(v.has_toc(), "undo restores the range");
        v.undo().unwrap();
        assert!(
            body_text(&v).contains("KeepBefore KeepAfter"),
            "undo restores the shared paragraph: {:?}",
            body_text(&v)
        );

        // Uncertain overlap refuses exactly: a second
        // table inside the first one's entry run would
        // be deleted whole by any action, so update,
        // replace, and remove all refuse and mutate
        // nothing — text, selection, revision, dirty
        // flag, and redo exactly as before.
        let mut doc = Document::from_text("Contents\nOld entry\t9\nSecond entry\t9\nAlpha");
        for (block, style) in [(0, "TOCHeading"), (1, "TOC1"), (2, "TOC1"), (3, "Heading1")] {
            doc.para_mut(StoryRef::Body, &Path::top(block))
                .unwrap()
                .props
                .style = Some(style.into());
        }
        {
            let para = doc.para_mut(StoryRef::Body, &Path::top(0)).unwrap();
            let n = para.len();
            para.insert_object(n, field(plain), &CharProps::default())
                .unwrap();
            let para = doc.para_mut(StoryRef::Body, &Path::top(2)).unwrap();
            let n = para.len();
            para.insert_object(n, field(plain), &CharProps::default())
                .unwrap();
        }
        let mut v = DocumentView::from_session(Session::new(doc), "b23".into());
        v.nav("caret.docEnd", false).unwrap();
        v.insert_text(" Tail.").unwrap();
        v.undo().unwrap();
        v.nav("caret.docStart", false).unwrap();
        v.set_paragraph_selection_bytes(0, 4);
        let before = body_text(&v);
        let content = v.content_revision();
        let dirty = v.dirty();
        assert!(v.update_toc().is_err(), "overlap update refused");
        assert!(v.insert_toc(1).is_err(), "overlap replace refused");
        assert!(v.remove_toc().is_err(), "overlap remove refused");
        assert_eq!(body_text(&v), before, "refusals mutate nothing");
        assert_eq!(
            v.paragraph_selection_bytes(),
            (0, 4),
            "selection restored exactly"
        );
        assert_eq!(v.content_revision(), content, "refusals bump nothing");
        assert_eq!(v.dirty(), dirty, "refusals record nothing");
        assert!(v.has_toc(), "both tables still stand");
        v.redo().unwrap();
        assert!(
            body_text(&v).contains("Tail."),
            "redo kept through refusals: {:?}",
            body_text(&v)
        );

        // A TOC range nested inside an imported range's
        // result is the same uncertainty: conversion
        // would delete it with the result, so every
        // action refuses and mutates nothing.
        let mut doc = Document::from_text("Outer entry\t9\nInner entry\t9\nAlpha");
        for (block, style) in [(0, "TOC1"), (1, "TOC1"), (2, "Heading1")] {
            doc.para_mut(StoryRef::Body, &Path::top(block))
                .unwrap()
                .props
                .style = Some(style.into());
        }
        {
            let inner = doc.para_mut(StoryRef::Body, &Path::top(1)).unwrap();
            let n = inner.len();
            inner
                .insert_object(n, InlineObject::FieldEnd, &CharProps::default())
                .unwrap();
            inner
                .insert_object(n, InlineObject::FieldEnd, &CharProps::default())
                .unwrap();
            inner
                .insert_object(
                    0,
                    InlineObject::FieldStart {
                        instr: plain.into(),
                        locked: false,
                        dirty: false,
                    },
                    &CharProps::default(),
                )
                .unwrap();
            let outer = doc.para_mut(StoryRef::Body, &Path::top(0)).unwrap();
            outer
                .insert_object(
                    0,
                    InlineObject::FieldStart {
                        instr: quoted.into(),
                        locked: false,
                        dirty: false,
                    },
                    &CharProps::default(),
                )
                .unwrap();
        }
        let mut v = DocumentView::from_session(Session::new(doc), "b23".into());
        v.nav("caret.docStart", false).unwrap();
        assert!(v.has_toc(), "outer range claimed");
        let before = body_text(&v);
        let content = v.content_revision();
        assert!(v.update_toc().is_err(), "nested update refused");
        assert!(v.insert_toc(1).is_err(), "nested replace refused");
        assert!(v.remove_toc().is_err(), "nested remove refused");
        assert_eq!(body_text(&v), before, "refusals mutate nothing");
        assert_eq!(v.content_revision(), content, "refusals bump nothing");
        assert!(!v.dirty(), "refusals record nothing");
        assert!(v.has_toc(), "both ranges still stand");
    }

    // Read-only refuses the insert and creates nothing.
    let mut doc = Document::from_text("Alpha\nBody.");
    doc.settings.protection = Some("readOnly".into());
    let mut v = DocumentView::from_session(Session::new(doc), "b23".into());
    v.nav("caret.docStart", false).unwrap();
    assert!(v.insert_toc(3).is_err());
    assert!(!v.has_toc());

    std::fs::remove_dir_all(&dir).ok();
}

#[test]
fn refused_link_bookmark_acts_keep_autocap_pronoun_continuation() {
    // Batch 76 (the batch-68 class, the direct-run
    // acts): the AutoCorrect continuation behind an
    // auto-capitalised `I ` — Backspace restores the
    // lowercase `i` the user typed — is engine-private
    // state a failed command run clears. Running a
    // protected link insert, link removal, bookmark
    // add, or bookmark delete into the guard cleared
    // it, so a refusal that changed nothing ate the
    // reversal and the Backspace after it left `I`
    // standing. The guard's refusal is now asked for
    // at the standing selection before any command
    // runs, so no command runs and the reversal
    // survives all four.
    let mut v = view("Go Tail");
    v.set_paragraph_selection_bytes(0, 7);
    assert!(v.add_bookmark("TailMark").unwrap());
    // The marks land inside the offsets: the text
    // stands at bytes 3..10, the selection back on it.
    v.set_paragraph_selection_bytes(3, 10);
    assert_eq!(
        v.insert_link(&url("https://example.com"), None).unwrap(),
        None
    );
    // Typed as the keyboard types it, letter then
    // space, inside the linked text: the caret the
    // space leaves stands on the link, so the removal
    // below is judged there.
    v.set_paragraph_selection_bytes(6, 6);
    v.insert_text("i").unwrap();
    v.insert_text(" ").unwrap();
    assert!(
        body_text(&v).contains("Go I Tail"),
        "AutoCorrect capitalised the pronoun: {:?}",
        body_text(&v)
    );
    assert_eq!(
        v.link_state(),
        LinkState::One("https://example.com".into()),
        "the caret stands on the standing link"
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
        .insert_link(&url("https://example.org"), None)
        .unwrap_err();
    assert!(
        err.contains("insert.link") && err.contains("protected"),
        "{err}"
    );
    let err = v.remove_link().unwrap_err();
    assert!(
        err.contains("insert.removeLink") && err.contains("protected"),
        "{err}"
    );
    let err = v.add_bookmark("NewMark").unwrap_err();
    assert!(
        err.contains("insert.bookmark") && err.contains("protected"),
        "{err}"
    );
    let err = v.delete_bookmark("TailMark").unwrap_err();
    assert!(
        err.contains("insert.deleteBookmark") && err.contains("protected"),
        "{err}"
    );
    assert_eq!(
        v.link_state(),
        LinkState::One("https://example.com".into()),
        "the standing link is unmoved"
    );
    assert_eq!(
        v.session
            .doc
            .bookmarks()
            .into_iter()
            .map(|(name, _)| name)
            .collect::<Vec<_>>(),
        ["TailMark"],
        "no bookmark added or deleted"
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
        body_text(&v).contains("Go iTail"),
        "the lowercase-i reversal survives the refused link/bookmark acts: {:?}",
        body_text(&v)
    );
}
