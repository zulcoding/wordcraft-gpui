//! Batch 14 interop tests: format detection, Markdown
//! open / save-as round-trips, PDF export, lossy-write
//! classification, protected documents, and the Dot PR #30
//! P3 spanning-table page transition — through the bridge
//! API the GPUI shell uses, on real engine documents.
//! `.docx` stays primary: it is the only lossless format,
//! the recovery format, and the format a PDF export never
//! replaces.

use super::style_list_tests::{fixture_view, nested_styles_xml, numbering_xml, read_only_settings};
use super::*;
use wordcraft_engine::doc::Document;

fn temp_dir(name: &str) -> super::test_support::TestTempDir {
    super::test_support::temp_dir(&format!("interop-{name}"))
}

#[test]
fn format_detection_matrix() {
    for (name, want) in [
        ("doc.docx", Some(DocFormat::Docx)),
        ("DOC.DOCX", Some(DocFormat::Docx)),
        ("notes.md", Some(DocFormat::Markdown)),
        ("notes.markdown", Some(DocFormat::Markdown)),
        ("NOTES.MD", Some(DocFormat::Markdown)),
        ("out.pdf", Some(DocFormat::Pdf)),
        ("out.PDF", Some(DocFormat::Pdf)),
        ("a.b.docx", Some(DocFormat::Docx)),
        ("notes.txt", None),
        ("page.html", None),
        ("noext", None),
        ("trailingdot.", None),
        (".md", Some(DocFormat::Markdown)),
    ] {
        assert_eq!(DocFormat::from_name(name), want, "{name}");
        assert_eq!(DocFormat::from_path(Path::new(name)), want, "{name}");
    }
    // Lossy classification drives the shell's confirmation
    // row: only the primary format writes without warning.
    assert!(!DocFormat::Docx.is_lossy());
    assert!(DocFormat::Docx.lossy_warning().is_none());
    for f in [DocFormat::Markdown, DocFormat::Pdf] {
        assert!(f.is_lossy(), "{f:?}");
        assert!(
            f.lossy_warning().is_some_and(|w| w.contains(".docx")),
            "{f:?} warning names the primary format"
        );
    }
}

#[test]
fn markdown_open_edit_save_reopen_round_trip() {
    let dir = temp_dir("md-round-trip");
    let path = dir.join("notes.md");
    std::fs::write(
        &path,
        "# Title\n\nHello **bold** and *italic*.\n\n- one\n- two\n\n\
         | Item | Qty |\n| --- | --- |\n| Paper | 12 |\n",
    )
    .unwrap();

    let mut v = DocumentView::open_path(&path).unwrap();
    assert_eq!(v.format(), Some(DocFormat::Markdown));
    assert_eq!(v.path(), Some(path.as_path()));
    assert!(!v.dirty(), "freshly opened markdown is clean");
    v.nav("caret.docStart", false).unwrap();
    assert_eq!(v.para_style(), ParaStyle::Heading1, "# opens as Heading 1");

    // Edit and Ctrl+S: the working format stays Markdown.
    v.nav("caret.paraDown", false).unwrap();
    v.nav("caret.home", false).unwrap();
    v.insert_text("Say: ").unwrap();
    assert!(v.dirty());
    assert_eq!(v.save().unwrap(), path);
    assert!(!v.dirty(), "markdown save clears dirty");
    assert_eq!(v.format(), Some(DocFormat::Markdown));

    let text = std::fs::read_to_string(&path).unwrap();
    assert!(text.contains("# Title"), "heading survives: {text}");
    assert!(text.contains("**bold**"), "bold survives: {text}");
    assert!(text.contains("Say:"), "edit saved: {text}");
    assert!(text.contains("Paper"), "table cell survives: {text}");

    // Reopen: same structure through the engine importer.
    let mut again = DocumentView::open_path(&path).unwrap();
    again.nav("caret.docStart", false).unwrap();
    assert_eq!(again.para_style(), ParaStyle::Heading1);
    assert!(again.word_count() >= 8, "words: {}", again.word_count());
}

// Batch 572: LibreOffice wrote this fixture (see
// tests/fixtures/libreoffice-interop.PROVENANCE.md), so the first open exercises
// an external writer's package, not just a Wordcraft-to-Wordcraft round-trip.
#[test]
fn acceptance_external_libreoffice_docx_opens_and_round_trips() {
    let fixture =
        Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/libreoffice-interop.docx");
    let original = std::fs::read(&fixture).unwrap();

    let assert_open_state = |v: &mut DocumentView, path: &Path, phase: &str| {
        assert!(!v.dirty(), "{phase}: freshly opened DOCX is clean");
        assert_eq!(v.format(), Some(DocFormat::Docx), "{phase}: format");
        assert_eq!(v.path(), Some(path), "{phase}: path");
        assert_eq!(
            v.body_text(),
            "Interop Heading\nPlain start bold middle plain end.\nSecond paragraph stays plain.",
            "{phase}: body text"
        );
        v.nav("caret.docStart", false).unwrap();
        assert_eq!(
            v.para_style(),
            ParaStyle::Heading1,
            "{phase}: heading style"
        );

        let doc = &v.session.doc;
        assert_eq!(doc.body.len(), 3, "{phase}: paragraph count");
        let heading = doc.para_at(&Pos::body(0, 0)).unwrap();
        assert_eq!(
            heading.props.style.as_deref(),
            Some("Heading1"),
            "{phase}: heading style ID"
        );

        // Batch 573: the style ID alone cannot distinguish the external sheet
        // from the built-in Heading1 (Inter, 20 pt, non-bold).
        let style = heading.props.style.as_deref();
        let expected_heading = ("Noto Sans", 24.0, true);
        let mut heading_chars = 0;
        for (range, props) in heading.run_ranges() {
            let resolved = doc.styles.resolve_char(style, props);
            assert_eq!(
                (resolved.font.as_str(), resolved.size, resolved.bold),
                expected_heading,
                "{phase}: heading run {range:?}"
            );
            heading_chars += heading.text[range].chars().count();
        }
        assert_eq!(
            heading_chars,
            "Interop Heading".chars().count(),
            "{phase}: heading run character coverage"
        );

        // The fixture's paragraph mark has no direct formatting (empty pPr/rPr).
        let mark = doc.styles.resolve_char(style, &heading.mark);
        assert_eq!(
            (mark.font.as_str(), mark.size, mark.bold),
            expected_heading,
            "{phase}: heading paragraph mark"
        );

        // Run ranges are byte offsets; count characters in each slice so the
        // map checks bold coverage, not the writer's choice of run boundaries.
        let bold_map = |idx| {
            let para = doc.para_at(&Pos::body(idx, 0)).unwrap();
            let style = para.props.style.as_deref();
            para.run_ranges()
                .flat_map(|(range, props)| {
                    let bold = doc.styles.resolve_char(style, props).bold;
                    std::iter::repeat_n(bold, para.text[range].chars().count())
                })
                .collect::<Vec<bool>>()
        };
        let expected_mixed: Vec<bool> = [
            ("Plain start ", false),
            ("bold middle", true),
            (" plain end.", false),
        ]
        .into_iter()
        .flat_map(|(text, bold)| std::iter::repeat_n(bold, text.chars().count()))
        .collect();
        assert_eq!(
            bold_map(1),
            expected_mixed,
            "{phase}: mixed paragraph bold map"
        );
        assert_eq!(
            bold_map(2),
            vec![false; "Second paragraph stays plain.".chars().count()],
            "{phase}: last paragraph bold map"
        );
    };

    let mut view = DocumentView::open_path(&fixture).unwrap();
    assert_open_state(&mut view, &fixture, "external open");

    let dir = temp_dir("libreoffice-round-trip");
    let target = dir.join("round-trip.docx");
    view.save_to(&target).unwrap();
    assert!(
        std::fs::read(&target).unwrap().starts_with(b"PK\x03\x04"),
        "saved DOCX has ZIP magic"
    );
    assert!(!view.dirty(), "save-as leaves the document clean");
    assert_eq!(view.format(), Some(DocFormat::Docx));

    let mut reopened = DocumentView::open_path(&target).unwrap();
    assert_open_state(&mut reopened, &target, "after reopen");
    assert!(
        std::fs::read(&fixture).unwrap() == original,
        "save-as must not change the external fixture"
    );
}

#[test]
fn acceptance_external_libreoffice_multibyte_mixed_bold_round_trips() {
    let fixture =
        Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/libreoffice-multibyte.docx");
    let original = std::fs::read(&fixture).unwrap();

    let assert_open_state = |v: &DocumentView, path: &Path, phase: &str| {
        assert!(!v.dirty(), "{phase}: freshly opened DOCX is clean");
        assert_eq!(v.format(), Some(DocFormat::Docx), "{phase}: format");
        assert_eq!(v.path(), Some(path), "{phase}: path");
        assert_eq!(
            v.body_text(),
            "Café — naïve 日本語 ß Ωμέγα ☃ 𝄞 end.\nPlain ßΩ日 tail.",
            "{phase}: body text"
        );

        let doc = &v.session.doc;
        assert_eq!(doc.body.len(), 2, "{phase}: paragraph count");
        let expected_mixed: Vec<bool> = [
            ("Café — naïve ", false),
            ("日本語 ß", true),
            (" Ωμέγα ☃ 𝄞 end.", false),
        ]
        .into_iter()
        .flat_map(|(text, bold)| std::iter::repeat_n(bold, text.chars().count()))
        .collect();
        let expected_plain = vec![false; "Plain ßΩ日 tail.".chars().count()];
        for (idx, expected) in [expected_mixed, expected_plain].into_iter().enumerate() {
            let para = doc.para_at(&Pos::body(idx, 0)).unwrap();
            let style = para.props.style.as_deref();
            let char_count = para.text.chars().count();
            assert!(
                para.text.len() > char_count,
                "{phase}: paragraph {idx} contains multibyte text"
            );

            // A byte/character offset mix-up at a bold boundary can split a
            // UTF-8 character or shift its bold coverage. Slice by byte range
            // and compare per character, regardless of how runs are split.
            let bold_map: Vec<bool> = para
                .run_ranges()
                .flat_map(|(range, props)| {
                    let bold = doc.styles.resolve_char(style, props).bold;
                    std::iter::repeat_n(bold, para.text[range].chars().count())
                })
                .collect();
            assert_eq!(
                bold_map.len(),
                char_count,
                "{phase}: paragraph {idx} run character coverage"
            );
            assert_eq!(bold_map, expected, "{phase}: paragraph {idx} bold map");
        }
    };

    let mut view = DocumentView::open_path(&fixture).unwrap();
    assert_open_state(&view, &fixture, "external open");

    let dir = temp_dir("libreoffice-multibyte-round-trip");
    let target = dir.join("round-trip.docx");
    view.save_to(&target).unwrap();
    assert!(
        std::fs::read(&target).unwrap().starts_with(b"PK\x03\x04"),
        "saved DOCX has ZIP magic"
    );
    assert!(!view.dirty(), "save-as leaves the document clean");
    assert_eq!(view.format(), Some(DocFormat::Docx));
    assert_eq!(view.path(), Some(target.as_path()));

    let reopened = DocumentView::open_path(&target).unwrap();
    assert_open_state(&reopened, &target, "after reopen");
    assert!(
        std::fs::read(&fixture).unwrap() == original,
        "save-as must not change the external fixture"
    );
}

#[test]
fn docx_to_markdown_is_lossy_and_back_to_docx_works() {
    let dir = temp_dir("docx-md-lossy");
    let mut v = DocumentView::from_session(
        Session::new(Document::from_text("styled plain")),
        "styled".into(),
    );
    v.nav("caret.docStart", false).unwrap();
    v.select_paragraph().unwrap();
    v.toggle_underline().unwrap();
    v.set_font_family("Georgia").unwrap();
    v.set_font_color(FontColor::Rgb(0xC00000)).unwrap();

    let md = dir.join("styled.md");
    v.save_to(&md).unwrap();
    assert_eq!(
        v.format(),
        Some(DocFormat::Markdown),
        "path switches to .md"
    );
    assert!(!v.dirty());
    let text = std::fs::read_to_string(&md).unwrap();
    assert!(text.contains("styled plain"), "text survives: {text}");
    assert!(
        !text.contains("Georgia") && !text.contains("C00000") && !text.contains("<u>"),
        "font/color/underline are dropped, not faked: {text}"
    );

    // Reopened Markdown really has lost them.
    let mut back = DocumentView::open_path(&md).unwrap();
    back.nav("caret.docStart", false).unwrap();
    back.select_paragraph().unwrap();
    assert!(!back.format_state().underline, "underline lost in .md");
    assert_ne!(
        back.font_state().family.as_deref(),
        Some("Georgia"),
        "font family lost in .md"
    );

    // And Markdown -> .docx (primary) round-trips the text.
    let docx = dir.join("styled.docx");
    back.save_to(&docx).unwrap();
    assert_eq!(back.format(), Some(DocFormat::Docx));
    let mut again = DocumentView::open_path(&docx).unwrap();
    again.nav("caret.docStart", false).unwrap();
    assert!(again.paragraph_text().contains("styled plain"));
}

#[test]
fn pdf_export_keeps_path_dirty_and_is_not_a_save() {
    let dir = temp_dir("pdf-export");
    let docx = dir.join("doc.docx");
    let mut v = DocumentView::sample();
    v.save_to(&docx).unwrap();
    v.nav("caret.docStart", false).unwrap();
    v.insert_text("Edited. ").unwrap();
    assert!(v.dirty());
    let edits = v.edits_since_save();

    let pdf = dir.join("doc.pdf");
    v.export_pdf(&pdf).unwrap();
    let bytes = std::fs::read(&pdf).unwrap();
    assert!(bytes.starts_with(b"%PDF-"), "real PDF magic");
    assert!(bytes.len() > 1000, "non-trivial PDF: {} bytes", bytes.len());
    // Export is not a save: path, format, dirty, counters stay.
    assert_eq!(v.path(), Some(docx.as_path()));
    assert_eq!(v.format(), Some(DocFormat::Docx));
    assert!(v.dirty(), "export does not clear dirty");
    assert_eq!(v.edits_since_save(), edits);

    // Overwriting an existing PDF backs it up once, like a save.
    std::fs::write(&pdf, b"%PDF-old").unwrap();
    v.export_pdf(&pdf).unwrap();
    assert_eq!(std::fs::read(dir.join("doc.pdf.bak")).unwrap(), b"%PDF-old");

    // Save As onto .pdf and opening a PDF are both refused:
    // PDF can never become the working format by accident.
    let pdf2 = dir.join("other.pdf");
    assert!(v.save_to(&pdf2).is_err());
    assert!(!pdf2.exists(), "refused save writes nothing");
    assert!(DocumentView::open_path(&pdf).is_err(), "PDF open refused");
    // Export onto a non-.pdf name is refused too.
    assert!(v.export_pdf(&dir.join("x.docx")).is_err());
}

#[test]
fn open_and_save_reject_unsupported_formats() {
    let dir = temp_dir("reject");
    for name in ["a.txt", "a.html", "a.rtf", "noext"] {
        let p = dir.join(name);
        std::fs::write(&p, "hello").unwrap();
        let err = DocumentView::open_path(&p).err().expect("refused");
        assert!(err.contains(".docx"), "{name}: {err}");
    }
    let mut v = DocumentView::sample();
    for name in ["save-a.txt", "save-a.html", "save-noext"] {
        let p = dir.join(name);
        assert!(v.save_to(&p).is_err(), "{name}");
        assert!(!p.exists(), "{name} not written");
    }
    assert_eq!(v.format(), None, "refused saves never set a path");
    // Uppercase extensions are the same formats.
    let upper = dir.join("UPPER.MD");
    v.save_to(&upper).unwrap();
    assert_eq!(v.format(), Some(DocFormat::Markdown));
    assert!(DocumentView::open_path(&upper).is_ok());
}

#[test]
fn markdown_save_backs_up_overwrite_once() {
    let dir = temp_dir("md-backup");
    let path = dir.join("notes.md");
    std::fs::write(&path, "# Old\n").unwrap();
    let mut v = DocumentView::open_path(&path).unwrap();
    v.nav("caret.docStart", false).unwrap();
    v.insert_text("New ").unwrap();
    v.save().unwrap();
    assert_eq!(
        std::fs::read_to_string(dir.join("notes.md.bak")).unwrap(),
        "# Old\n",
        "first overwrite keeps the previous file"
    );
}

#[test]
fn protected_doc_exports_and_markdown_save_drops_protection() {
    let dir = temp_dir("protected");
    // Paragraph 1 editable exception, paragraph 2 protected
    // (same fixture shape as batch 10/12/13).
    let mut v = fixture_view(
        r#"<w:p><w:permStart w:id="1" w:edGrp="everyone"/><w:r><w:t>editable plain</w:t></w:r></w:p><w:p><w:permEnd w:id="1"/><w:r><w:t>protected plain</w:t></w:r></w:p>"#,
        &nested_styles_xml(0),
        &numbering_xml(&["decimal"; 9]),
        Some(&read_only_settings()),
    );
    v.nav("caret.paraDown", false).unwrap();
    v.set_paragraph_selection_bytes(5, 5);
    assert!(v.insert_text("X").is_err(), "protected edit refused");

    // Protection guards editing, not reading: PDF export and
    // a Markdown copy both work and carry the full text.
    let pdf = dir.join("protected.pdf");
    v.export_pdf(&pdf).unwrap();
    assert!(std::fs::read(&pdf).unwrap().starts_with(b"%PDF-"));
    let md = dir.join("protected.md");
    v.save_to(&md).unwrap();
    let text = std::fs::read_to_string(&md).unwrap();
    assert!(text.contains("editable plain"), "{text}");
    assert!(text.contains("protected plain"), "{text}");

    // The Markdown copy has no protection (lossy, as the
    // warning says): the formerly protected text edits.
    let mut copy = DocumentView::open_path(&md).unwrap();
    copy.nav("caret.docStart", false).unwrap();
    copy.nav("caret.paraDown", false).unwrap();
    copy.set_paragraph_selection_bytes(5, 5);
    copy.insert_text("X").unwrap();
}

/// Dot PR #30 P3: a table spanning a page break. Tabbing
/// from the first cell to the last crosses onto a later
/// page (caret page follows), Shift+Tab crosses back, both
/// pages extract scenes, and a whole-column selection
/// shades cells on both sides of the break.
#[test]
fn spanning_table_page_transition() {
    let rows = 60;
    let mut v =
        DocumentView::from_session(Session::new(Document::from_text("before")), "span".into());
    v.nav("caret.docStart", false).unwrap();
    v.insert_table(rows, 2).unwrap();
    for r in 0..rows {
        if r > 0 {
            v.tab().unwrap();
        }
        v.insert_text(&format!("row{r}")).unwrap();
        v.tab().unwrap();
        v.insert_text("x").unwrap();
    }
    assert!(v.page_count() >= 2, "table spans pages: {}", v.page_count());
    let (last_page, _) = v.caret_rect().expect("caret in last cell");
    assert!(
        last_page >= 1,
        "last cell is past the break: page {last_page}"
    );
    assert_eq!(
        v.table_state().map(|t| (t.rows, t.row)),
        Some((rows, rows - 1))
    );
    assert!(v.scene(0).is_some(), "first page extracts");
    assert!(v.scene(last_page).is_some(), "last page extracts");

    // Whole-column selection shades across the page break.
    v.select_column().unwrap();
    let pages: std::collections::HashSet<usize> =
        v.selection_rects().iter().map(|(p, _)| *p).collect();
    assert!(pages.contains(&0), "shading on page 1: {pages:?}");
    assert!(
        pages.iter().any(|p| *p >= 1),
        "shading past the break: {pages:?}"
    );

    // Shift+Tab back to the first cell crosses back to page 1,
    // and pure navigation records nothing.
    let (rev, dirty) = (v.revision(), v.dirty());
    for _ in 0..(rows * 2 - 1) {
        v.back_tab().unwrap();
    }
    let (first_page, _) = v.caret_rect().expect("caret in first cell");
    assert_eq!(first_page, 0, "first cell back on page 1");
    assert_eq!(v.table_state().map(|t| t.row), Some(0));
    assert_eq!(v.revision(), rev, "navigation bumps no revision");
    assert_eq!(v.dirty(), dirty, "navigation does not dirty");
}
