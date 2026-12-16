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

    // Read-only refuses the insert and creates nothing.
    let mut doc = Document::from_text("Alpha\nBody.");
    doc.settings.protection = Some("readOnly".into());
    let mut v = DocumentView::from_session(Session::new(doc), "b23".into());
    v.nav("caret.docStart", false).unwrap();
    assert!(v.insert_toc(3).is_err());
    assert!(!v.has_toc());

    std::fs::remove_dir_all(&dir).ok();
}
