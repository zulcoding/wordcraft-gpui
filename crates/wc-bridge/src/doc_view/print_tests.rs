//! Batch 30 tests: print panel (engine print plan
//! behind `file.printPdf` / `file.printMarkup`)
//! through the bridge API the shell uses. Range,
//! parity, copies, imposition, paper, markup,
//! refusal and protected honesty, and the
//! not-a-save write included. No printer is wired:
//! every job here is a PDF file.

use super::style_list_tests::{fixture_view, nested_styles_xml, numbering_xml, read_only_settings};
use super::*;

fn temp_dir(tag: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("wc-bridge-print-{tag}-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

/// Four pages, one line each, caret at the start.
fn four_pages() -> DocumentView {
    let mut v = DocumentView::from_session(
        Session::new(wordcraft_engine::doc::Document::from_text("Page one.")),
        "b30".into(),
    );
    for line in ["Page two.", "Page three.", "Page four."] {
        v.nav("caret.docEnd", false).unwrap();
        v.run("insert.pageBreak", serde_json::json!({})).unwrap();
        v.insert_text(line).unwrap();
    }
    v.nav("caret.docStart", false).unwrap();
    assert_eq!(v.page_count(), 4, "fixture paginates to four pages");
    v
}

fn settings(range: PrintRange) -> PrintSettings {
    PrintSettings {
        range,
        ..PrintSettings::default()
    }
}

#[test]
fn state_ranges_parity_copies_and_not_a_save() {
    let dir = temp_dir("ranges");
    let mut v = four_pages();
    // State describes the print layout: four pages,
    // caret on page 1, no selection, markup off, and
    // the fixture edits stand dirty.
    let state = v.print_state(false);
    assert_eq!(state.pages, 4);
    assert_eq!(state.caret_page, 1);
    assert_eq!(
        (state.selection_first_page, state.selection_last_page),
        (1, 1)
    );
    assert!(!state.has_selection);
    assert!(!state.print_markup);
    assert!(state.dirty);
    // Selecting all spans every page in the state.
    v.select_all().unwrap();
    let state = v.print_state(false);
    assert!(state.has_selection);
    assert_eq!(
        (state.selection_first_page, state.selection_last_page),
        (1, 4)
    );
    v.nav("caret.docStart", false).unwrap();

    // All pages, two collated copies: the outcome is
    // the engine plan's, and printing is not a save —
    // dirty, name, and content revision stand.
    let content = v.content_revision();
    let pdf = dir.join("all.pdf");
    let mut job = settings(PrintRange::All);
    job.copies = 2;
    let outcome = v.print_to_pdf(&job, &pdf).unwrap();
    assert_eq!(outcome.chosen, 4);
    assert_eq!(outcome.copies, 2);
    assert_eq!(outcome.plan_pages, 8);
    assert!(outcome.bytes > 1000, "non-trivial PDF: {outcome:?}");
    assert!(std::fs::read(&pdf).unwrap().starts_with(b"%PDF-"));
    assert!(v.dirty(), "print does not clear dirty");
    assert_eq!(v.content_revision(), content, "print edits nothing");
    assert_eq!(v.name, "b30");

    // Overwriting backs the old file up once, like a
    // save; a third print keeps that first backup.
    std::fs::write(&pdf, b"%PDF-old").unwrap();
    v.print_to_pdf(&settings(PrintRange::All), &pdf).unwrap();
    assert_eq!(std::fs::read(dir.join("all.pdf.bak")).unwrap(), b"%PDF-old");
    v.print_to_pdf(&settings(PrintRange::Current), &pdf)
        .unwrap();
    assert_eq!(
        std::fs::read(dir.join("all.pdf.bak")).unwrap(),
        b"%PDF-old",
        "backup is once, not per print"
    );

    // Current page follows the caret; selection at a
    // collapsed caret is the caret page, honestly.
    v.nav("caret.docEnd", false).unwrap();
    assert_eq!(v.print_state(false).caret_page, 4);
    let outcome = v
        .print_to_pdf(&settings(PrintRange::Current), &dir.join("current.pdf"))
        .unwrap();
    assert_eq!(outcome.chosen, 1);
    let outcome = v
        .print_to_pdf(&settings(PrintRange::Selection), &dir.join("sel.pdf"))
        .unwrap();
    assert_eq!(outcome.chosen, 1, "collapsed selection is the caret page");
    v.select_all().unwrap();
    let outcome = v
        .print_to_pdf(&settings(PrintRange::Selection), &dir.join("sel-all.pdf"))
        .unwrap();
    assert_eq!(outcome.chosen, 4);
    v.nav("caret.docStart", false).unwrap();

    // Custom ranges parse in the engine: document
    // order, repeats dropped, open ends allowed.
    let mut job = settings(PrintRange::Custom);
    job.pages = "3, 1-2, 2".into();
    let outcome = v.print_to_pdf(&job, &dir.join("custom.pdf")).unwrap();
    assert_eq!(outcome.chosen, 3);
    job.pages = "3-".into();
    let outcome = v.print_to_pdf(&job, &dir.join("custom-open.pdf")).unwrap();
    assert_eq!(outcome.chosen, 2);

    // Parity filters after the range.
    let mut job = settings(PrintRange::All);
    job.parity = PrintParity::Odd;
    assert_eq!(
        v.print_to_pdf(&job, &dir.join("odd.pdf")).unwrap().chosen,
        2
    );
    job.parity = PrintParity::Even;
    assert_eq!(
        v.print_to_pdf(&job, &dir.join("even.pdf")).unwrap().chosen,
        2
    );
    std::fs::remove_dir_all(&dir).ok();
}

#[test]
fn refusals_write_nothing() {
    let dir = temp_dir("refusals");
    let mut v = four_pages();
    let target = dir.join("refused.pdf");
    let refused = |v: &mut DocumentView, job: &PrintSettings| {
        let err = v.print_to_pdf(job, &target).unwrap_err();
        assert!(!target.exists(), "refusal wrote a file: {err}");
        err
    };
    // Copies outside 1–999 refuse here, never clamp.
    let mut job = settings(PrintRange::All);
    job.copies = 0;
    assert!(refused(&mut v, &job).contains("copies"));
    job.copies = 1000;
    assert!(refused(&mut v, &job).contains("copies"));
    // Custom range: empty, control characters, and
    // over-long refuse before the engine; a page
    // that does not exist and a backwards range
    // refuse in it.
    let mut job = settings(PrintRange::Custom);
    assert!(refused(&mut v, &job).contains("type the pages"));
    job.pages = "1\u{7}".into();
    assert!(refused(&mut v, &job).contains("control"));
    job.pages = "1,".repeat(300);
    assert!(refused(&mut v, &job).contains("too long"));
    job.pages = "5".into();
    assert!(refused(&mut v, &job).contains("doesn't exist"));
    job.pages = "3-1".into();
    assert!(refused(&mut v, &job).contains("backwards"));
    // Parity that leaves no page refuses.
    let mut job = settings(PrintRange::Custom);
    job.pages = "1".into();
    job.parity = PrintParity::Even;
    assert!(refused(&mut v, &job).contains("no pages"));
    // A paper outside the engine's list refuses.
    let mut job = settings(PrintRange::All);
    job.paper = Some("A6".into());
    assert!(refused(&mut v, &job).contains("unknown paper"));
    // Non-PDF targets refuse, like an export.
    let docx = dir.join("refused.docx");
    assert!(v.print_to_pdf(&settings(PrintRange::All), &docx).is_err());
    assert!(!docx.exists());
    // A protected recovery copy is never a target.
    let recovery = dir.join("offer.pdf");
    std::fs::write(&recovery, b"%PDF-offer").unwrap();
    v.protect_recovery(std::slice::from_ref(&recovery));
    assert!(
        v.print_to_pdf(&settings(PrintRange::All), &recovery)
            .is_err()
    );
    assert_eq!(std::fs::read(&recovery).unwrap(), b"%PDF-offer");
    // The document's own file is never a target.
    let own = dir.join("own.pdf");
    std::fs::write(&own, b"%PDF-own").unwrap();
    v.path = Some(own.clone());
    let err = v
        .print_to_pdf(&settings(PrintRange::All), &own)
        .unwrap_err();
    assert!(err.contains("own file"), "{err}");
    assert_eq!(std::fs::read(&own).unwrap(), b"%PDF-own");
    std::fs::remove_dir_all(&dir).ok();
}

#[test]
fn imposition_paper_and_markup_shape_the_pdf() {
    let dir = temp_dir("shaping");
    let mut v = four_pages();
    // Every offered paper prints; A4 scaling and
    // 2-up/booklet imposition change the bytes, not
    // the document (page count and revision stand).
    let content = v.content_revision();
    let plain = dir.join("plain.pdf");
    v.print_to_pdf(&settings(PrintRange::All), &plain).unwrap();
    let plain_bytes = std::fs::read(&plain).unwrap();
    for paper in PRINT_PAPERS {
        let mut job = settings(PrintRange::Current);
        job.paper = Some(paper.to_string());
        let outcome = v
            .print_to_pdf(&job, &dir.join("paper.pdf"))
            .unwrap_or_else(|e| panic!("paper {paper}: {e}"));
        assert_eq!(outcome.chosen, 1, "paper {paper}");
    }
    let mut job = settings(PrintRange::All);
    job.paper = Some("A4".into());
    let a4 = dir.join("a4.pdf");
    v.print_to_pdf(&job, &a4).unwrap();
    assert_ne!(std::fs::read(&a4).unwrap(), plain_bytes, "A4 scales");
    for per_sheet in [
        PagesPerSheet::Two,
        PagesPerSheet::Four,
        PagesPerSheet::Booklet,
        PagesPerSheet::BookletReverse,
    ] {
        let mut job = settings(PrintRange::All);
        job.pages_per_sheet = per_sheet;
        let imposed = dir.join("imposed.pdf");
        let outcome = v.print_to_pdf(&job, &imposed).unwrap();
        assert_eq!(outcome.chosen, 4, "{per_sheet:?} chooses all pages");
        assert_ne!(
            std::fs::read(&imposed).unwrap(),
            plain_bytes,
            "{per_sheet:?} imposes"
        );
    }
    assert_eq!(v.page_count(), 4);
    assert_eq!(v.content_revision(), content);

    // Print Markup: the preference flips without an
    // edit, and a markup job on a commented document
    // differs from a clean one (balloons print).
    v.set_paragraph_selection_bytes(0, 4);
    v.add_comment("Check this page.").unwrap();
    let content = v.content_revision();
    let dirty = v.dirty();
    assert!(v.set_print_markup(true).unwrap());
    assert!(v.print_markup_pref());
    assert!(v.print_state(true).print_markup);
    assert_eq!(v.content_revision(), content, "markup pref edits nothing");
    assert_eq!(v.dirty(), dirty);
    let mut job = settings(PrintRange::All);
    job.markup = true;
    let markup = dir.join("markup.pdf");
    v.print_to_pdf(&job, &markup).unwrap();
    job.markup = false;
    let clean = dir.join("clean.pdf");
    v.print_to_pdf(&job, &clean).unwrap();
    assert_ne!(
        std::fs::read(&markup).unwrap(),
        std::fs::read(&clean).unwrap(),
        "markup prints the comment"
    );
    assert!(!v.set_print_markup(false).unwrap());
    assert!(!v.print_markup_pref());
    assert!(!v.print_state(false).print_markup);
    std::fs::remove_dir_all(&dir).ok();
}

#[test]
fn protected_document_prints() {
    let dir = temp_dir("protected");
    // Same protected fixture shape as batch 14:
    // protection guards editing, not reading, so the
    // print job writes the full document.
    let mut v = fixture_view(
        r#"<w:p><w:permStart w:id="1" w:edGrp="everyone"/><w:r><w:t>editable plain</w:t></w:r></w:p><w:p><w:permEnd w:id="1"/><w:r><w:t>protected plain</w:t></w:r></w:p>"#,
        &nested_styles_xml(0),
        &numbering_xml(&["decimal"; 9]),
        Some(&read_only_settings()),
    );
    let pdf = dir.join("protected.pdf");
    let outcome = v.print_to_pdf(&settings(PrintRange::All), &pdf).unwrap();
    assert_eq!(outcome.chosen, 1);
    assert!(std::fs::read(&pdf).unwrap().starts_with(b"%PDF-"));
    std::fs::remove_dir_all(&dir).ok();
}

#[test]
fn current_page_is_caret_not_selection_span() {
    let dir = temp_dir("caret-vs-span");
    let mut v = four_pages();
    // Pin the PDF creation date (the engine writer
    // otherwise stamps the clock) so exported bytes
    // identify the page that went out, reproducibly.
    v.session.doc.core.created = "2026-01-01T00:00:00Z".into();
    // Caret positions on pages 2 and 3, hit-tested
    // on those pages (the fixture is one paragraph
    // with page-break runs, so paragraph navigation
    // cannot reach them) and checked against the
    // caret geometry before they mean anything.
    let at = |v: &mut DocumentView, page: usize| {
        let (pw, ph) = v.page_size(page);
        assert!(v.hit(page, pw / 2.0, ph / 2.0, false), "hit page {page}");
        assert_eq!(
            v.caret_rect().expect("caret").0,
            page,
            "hit lands on page {page}"
        );
        v.session.sel.focus.clone()
    };
    let two = at(&mut v, 1);
    let three = at(&mut v, 2);
    // Reference exports by explicit page: the
    // identity Current/Selection must match.
    let reference = |v: &mut DocumentView, pages: &str| {
        let mut job = settings(PrintRange::Custom);
        job.pages = pages.into();
        let pdf = dir.join(format!("ref-{pages}.pdf"));
        let outcome = v.print_to_pdf(&job, &pdf).unwrap();
        (outcome.chosen, std::fs::read(&pdf).unwrap())
    };
    let (chosen, page_two) = reference(&mut v, "2");
    assert_eq!(chosen, 1);
    let (chosen, page_three) = reference(&mut v, "3");
    assert_eq!(chosen, 1);
    let (chosen, span) = reference(&mut v, "2-3");
    assert_eq!(chosen, 2);
    assert_ne!(page_two, page_three, "pages identify themselves");

    // Forward selection, pages 2→3: the span is 2–3
    // but the caret stands on page 3, and Current
    // exports page 3 — not the span's first page,
    // which is what the engine's own `current`
    // would have taken.
    v.session.sel = Selection {
        anchor: two.clone(),
        focus: three.clone(),
    };
    let state = v.print_state(false);
    assert!(state.has_selection);
    assert_eq!(state.caret_page, 3, "forward caret is the focus page");
    assert_eq!(
        (state.selection_first_page, state.selection_last_page),
        (2, 3)
    );
    let pdf = dir.join("forward-current.pdf");
    let outcome = v
        .print_to_pdf(&settings(PrintRange::Current), &pdf)
        .unwrap();
    assert_eq!(outcome.chosen, 1);
    assert_eq!(
        std::fs::read(&pdf).unwrap(),
        page_three,
        "forward Current exports the caret page"
    );
    let pdf = dir.join("forward-selection.pdf");
    let outcome = v
        .print_to_pdf(&settings(PrintRange::Selection), &pdf)
        .unwrap();
    assert_eq!(outcome.chosen, 2);
    assert_eq!(
        std::fs::read(&pdf).unwrap(),
        span,
        "forward Selection exports the span"
    );
    assert_eq!(v.session.sel.anchor, two, "printing moves no anchor");
    assert_eq!(v.session.sel.focus, three, "printing moves no caret");

    // Reverse selection over the same pages: the
    // span is still 2–3, the caret now stands on
    // page 2, Current follows it there, and
    // Selection exports the identical span.
    v.session.sel = Selection {
        anchor: three.clone(),
        focus: two.clone(),
    };
    let state = v.print_state(false);
    assert!(state.has_selection);
    assert_eq!(state.caret_page, 2, "reverse caret is the focus page");
    assert_eq!(
        (state.selection_first_page, state.selection_last_page),
        (2, 3),
        "the ordered span is direction-blind"
    );
    let pdf = dir.join("reverse-current.pdf");
    let outcome = v
        .print_to_pdf(&settings(PrintRange::Current), &pdf)
        .unwrap();
    assert_eq!(outcome.chosen, 1);
    assert_eq!(
        std::fs::read(&pdf).unwrap(),
        page_two,
        "reverse Current exports the caret page"
    );
    let pdf = dir.join("reverse-selection.pdf");
    let outcome = v
        .print_to_pdf(&settings(PrintRange::Selection), &pdf)
        .unwrap();
    assert_eq!(outcome.chosen, 2);
    assert_eq!(
        std::fs::read(&pdf).unwrap(),
        span,
        "reverse Selection exports the same span"
    );
    assert_eq!(v.session.sel.anchor, three, "printing moves no anchor");
    assert_eq!(v.session.sel.focus, two, "printing moves no caret");
    std::fs::remove_dir_all(&dir).ok();
}

/// Dot PR #62 P2: hidden text shown on screen by its
/// formatting mark moves the screen pagination, but
/// the print panel indication and every range stand
/// on the print layout, where the hidden text takes
/// no space. The fixture's visible tail stands pages
/// later on screen than in print; the heading state
/// names the print page, Current/Selection/All export
/// the print page's actual content (byte-identical to
/// an explicit Custom page 1, not merely the same
/// count), a custom page that exists only on screen
/// refuses against the print count, and the same
/// holds under Print Markup on — the indication is
/// read under the job's own Markup choice.
#[test]
fn hidden_text_moves_screen_but_print_state_and_ranges_stand_in_print_layout() {
    let dir = temp_dir("hidden-print-layout");
    let mut v = DocumentView::from_session(
        Session::new(wordcraft_engine::doc::Document::from_text("PrintAlpha")),
        "b45-hidden".into(),
    );
    v.session.doc.core.created = "2026-01-01T00:00:00Z".into();
    v.nav("caret.docEnd", false).unwrap();
    v.new_paragraph().unwrap();
    let hidden = "hiddenword ".repeat(1500);
    v.insert_text(&hidden).unwrap();
    v.set_paragraph_selection_bytes(0, hidden.len());
    v.run("format.hidden", serde_json::json!({ "value": true }))
        .unwrap();
    v.nav("caret.docEnd", false).unwrap();
    v.new_paragraph().unwrap();
    v.insert_text("PrintBeta").unwrap();
    // Show hidden text on screen: it joins the screen
    // layout and pushes PrintBeta off the first page.
    v.set_mark_toggle(MarkToggle::Hidden, true).unwrap();
    v.nav("caret.docEnd", false).unwrap();
    assert!(
        v.page_count() > 1,
        "hidden text paginates the screen: {} pages",
        v.page_count()
    );
    assert!(
        v.caret_rect().expect("caret").0 > 0,
        "caret stands past screen page 1"
    );

    // The indication stands in the print layout under
    // either Markup choice: one print page, caret and
    // the whole selection on it.
    v.select_all().unwrap();
    for markup in [false, true] {
        let state = v.print_state(markup);
        assert_eq!(state.pages, 1, "print pages, markup {markup}: {state:?}");
        assert_eq!(state.caret_page, 1, "print caret page, markup {markup}");
        assert!(state.has_selection);
        assert_eq!(
            (state.selection_first_page, state.selection_last_page),
            (1, 1),
            "print selection span, markup {markup}"
        );
        assert_eq!(state.print_markup, markup);
    }
    assert!(
        v.page_count() > 1,
        "reading print state moves no screen layout"
    );

    // Content, not count: Current (caret at PrintBeta),
    // Selection (the whole document), and All each
    // export exactly the explicit print page 1 — the
    // page holding PrintAlpha and PrintBeta — under
    // the same Markup choice.
    for markup in [false, true] {
        let mut reference_job = settings(PrintRange::Custom);
        reference_job.pages = "1".into();
        reference_job.markup = markup;
        let reference = dir.join(format!("ref-{markup}.pdf"));
        assert_eq!(
            v.print_to_pdf(&reference_job, &reference).unwrap().chosen,
            1
        );
        let reference_bytes = std::fs::read(&reference).unwrap();
        for range in [PrintRange::Current, PrintRange::Selection, PrintRange::All] {
            let mut job = settings(range);
            job.markup = markup;
            let pdf = dir.join(format!("{range:?}-{markup}.pdf"));
            let outcome = v.print_to_pdf(&job, &pdf).unwrap();
            assert_eq!(outcome.chosen, 1, "{range:?} markup {markup}");
            assert_eq!(
                std::fs::read(&pdf).unwrap(),
                reference_bytes,
                "{range:?} markup {markup} exports print page 1 itself"
            );
        }
    }

    // A custom page that exists only on screen refuses
    // against the print count and writes nothing.
    let mut job = settings(PrintRange::Custom);
    job.pages = "2".into();
    let refused = dir.join("screen-only-page.pdf");
    let err = v.print_to_pdf(&job, &refused).unwrap_err();
    assert!(
        err.contains("doesn't exist") && err.contains("1 page"),
        "custom range validates on print pages: {err}"
    );
    assert!(!refused.exists(), "refusal wrote a file");
    std::fs::remove_dir_all(&dir).ok();
}
