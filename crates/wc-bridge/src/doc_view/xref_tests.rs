//! Batch 24 tests: captions and cross-references
//! (engine `references.caption` /
//! `insert.crossReference` / `references.updateFields`,
//! target/label lists through the engine's own
//! `ref_targets` / `caption_labels`) through the
//! bridge API the shell uses. Numbering/renumbering,
//! options, ambiguity and inside-target refusals,
//! protected honesty, and `.docx` round-trips included.

use super::*;
use wordcraft_engine::doc::Document;

fn view(text: &str) -> DocumentView {
    let mut v = DocumentView::from_session(Session::new(Document::from_text(text)), "b24".into());
    v.nav("caret.docStart", false).unwrap();
    v
}

fn body_text(v: &DocumentView) -> String {
    v.session.doc.plain_text(StoryRef::Body)
}

fn caption(label: &str, text: &str) -> CaptionOptions {
    CaptionOptions {
        label: label.to_string(),
        text: text.to_string(),
        ..CaptionOptions::default()
    }
}

#[test]
fn caption_insert_numbering_options_and_honesty() {
    // Below the caret paragraph, numbered by the
    // engine's SEQ field; the caret lands at the
    // caption's end and the selection text is kept.
    let mut v = view("Alpha\nBeta\nGamma");
    let inserted = v.insert_caption(&caption("Figure", "The kiln")).unwrap();
    assert_eq!(inserted, "Figure 1: The kiln");
    assert_eq!(v.paragraph_text(), "Figure 1: The kiln", "caret in caption");
    assert!(body_text(&v).starts_with("Alpha\nFigure 1: The kiln\nBeta"));
    assert_eq!(v.caption_labels(), ["Figure"]);

    // A second caption numbers after the first; one
    // inserted above both renumbers the following.
    v.nav("caret.paraDown", false).unwrap();
    assert_eq!(v.paragraph_text(), "Beta");
    assert_eq!(
        v.insert_caption(&caption("Figure", "The lid")).unwrap(),
        "Figure 2: The lid"
    );
    v.nav("caret.docStart", false).unwrap();
    let above = CaptionOptions {
        above: true,
        ..caption("Figure", "The yard")
    };
    assert_eq!(v.insert_caption(&above).unwrap(), "Figure 1: The yard");
    let text = body_text(&v);
    assert!(
        text.contains("Figure 2: The kiln") && text.contains("Figure 3: The lid"),
        "following captions renumber: {text:?}"
    );
    v.undo().unwrap();
    assert!(
        body_text(&v).contains("Figure 1: The kiln"),
        "undo removes the caption and renumbers back"
    );
    v.redo().unwrap();
    assert!(body_text(&v).contains("Figure 2: The kiln"));

    // Custom label, roman format, exclude-label, and
    // chapter numbering are the engine's options.
    v.nav("caret.docEnd", false).unwrap();
    assert_eq!(
        v.insert_caption(&caption("Plate", "A rock")).unwrap(),
        "Plate 1: A rock"
    );
    let roman = CaptionOptions {
        format: CaptionFormat::UpperRoman,
        exclude_label: true,
        ..caption("Table", "Grid")
    };
    assert_eq!(v.insert_caption(&roman).unwrap(), "I: Grid");
    assert_eq!(v.caption_labels(), ["Figure", "Plate", "Table"]);

    let mut v = view("Kilns\nBody text.");
    v.set_para_style(ParaStyle::Heading1).unwrap();
    v.nav("caret.paraDown", false).unwrap();
    let chaptered = CaptionOptions {
        chapter: Some(1),
        separator: "-".to_string(),
        ..caption("Figure", "The court")
    };
    assert_eq!(
        v.insert_caption(&chaptered).unwrap(),
        "Figure 1-1: The court"
    );

    // Refusals change nothing: a label/text the engine
    // would silently rewrite, a bad chapter/separator,
    // and a caret outside the body.
    let before = body_text(&v);
    let content = v.content_revision();
    for bad in [
        caption("", "x"),
        caption("   ", "x"),
        caption(&"x".repeat(41), "x"),
        caption("Fig\"ure", "x"),
        caption("Fig\\ure", "x"),
        caption("Figure", "two\nlines"),
        CaptionOptions {
            chapter: Some(0),
            ..caption("Figure", "x")
        },
        CaptionOptions {
            chapter: Some(10),
            ..caption("Figure", "x")
        },
        CaptionOptions {
            chapter: Some(1),
            separator: "/".to_string(),
            ..caption("Figure", "x")
        },
    ] {
        assert!(v.insert_caption(&bad).is_err(), "refused: {bad:?}");
    }
    assert_eq!(body_text(&v), before, "refusals mutate nothing");
    assert_eq!(v.content_revision(), content, "refusals bump nothing");

    v.edit_header_footer(HeaderFooterKind::Header).unwrap();
    assert!(
        v.insert_caption(&caption("Figure", "Header caption"))
            .is_err(),
        "header caption refused"
    );
    v.close_header_footer().unwrap();
    assert_eq!(body_text(&v), before, "header refusal mutates nothing");

    // Reading labels is pure.
    let content = v.content_revision();
    let _ = v.caption_labels();
    assert_eq!(
        v.content_revision(),
        content,
        "reading labels edits nothing"
    );
}

#[test]
fn cross_reference_insert_targets_and_honesty() {
    let mut v = view("Kilns\nAlpha beta gamma.\nSee also.");
    v.set_para_style(ParaStyle::Heading1).unwrap();
    v.nav("caret.paraDown", false).unwrap();
    v.insert_caption(&caption("Figure", "The kiln")).unwrap();
    v.insert_caption(&caption("Figure", "The lid")).unwrap();
    // Bookmark "beta" in the second paragraph.
    v.nav("caret.docStart", false).unwrap();
    v.nav("caret.paraDown", false).unwrap();
    v.set_paragraph_selection_bytes(6, 10);
    assert!(v.add_bookmark("Spot").unwrap());

    // Targets are the engine's lists; hidden bookmarks
    // are never listed, and reading is pure.
    let content = v.content_revision();
    assert_eq!(v.cross_ref_targets(&CrossRefKind::Heading), ["Kilns"]);
    assert_eq!(v.cross_ref_targets(&CrossRefKind::Bookmark), ["Spot"]);
    assert_eq!(
        v.cross_ref_targets(&CrossRefKind::Caption("Figure".into())),
        ["Figure 1: The kiln", "Figure 2: The lid"]
    );
    assert_eq!(v.content_revision(), content, "listing edits nothing");

    // Label-and-number, entire caption, page, heading
    // text, and bookmark text at the document end.
    v.nav("caret.docEnd", false).unwrap();
    let figure = CrossRefKind::Caption("Figure".into());
    assert_eq!(
        v.insert_cross_reference(&figure, "Figure 1: The kiln", CrossRefShow::Number)
            .unwrap(),
        "Figure 1"
    );
    v.insert_text(" / ").unwrap();
    assert_eq!(
        v.insert_cross_reference(&figure, "Figure 2: The lid", CrossRefShow::Text)
            .unwrap(),
        "Figure 2: The lid"
    );
    v.insert_text(" / p. ").unwrap();
    assert_eq!(
        v.insert_cross_reference(&CrossRefKind::Heading, "Kilns", CrossRefShow::Page)
            .unwrap(),
        "1"
    );
    v.insert_text(" / ").unwrap();
    assert_eq!(
        v.insert_cross_reference(&CrossRefKind::Bookmark, "Spot", CrossRefShow::Text)
            .unwrap(),
        "beta"
    );
    let text = body_text(&v);
    assert!(
        text.contains("See also.Figure 1 / Figure 2: The lid / p. 1 / beta"),
        "fields show their results: {text:?}"
    );
    // The hidden _Ref bookmarks the inserts created
    // stay unlisted.
    assert_eq!(v.cross_ref_targets(&CrossRefKind::Bookmark), ["Spot"]);

    // A selection is replaced by the field, as Word.
    v.set_paragraph_selection_bytes(0, 3);
    assert_eq!(v.selected_text(), "See");
    v.insert_cross_reference(&CrossRefKind::Heading, "Kilns", CrossRefShow::Text)
        .unwrap();
    assert!(body_text(&v).contains("Kilns also."), "selection replaced");
    v.undo().unwrap();
    assert!(body_text(&v).contains("See also."), "undo restores");

    // Refusals mutate nothing: missing target,
    // label-and-number for a heading, a hidden
    // bookmark, and a caret inside the target.
    let before = body_text(&v);
    let content = v.content_revision();
    assert!(
        v.insert_cross_reference(&figure, "Figure 9: Nope", CrossRefShow::Text)
            .is_err(),
        "missing target refused"
    );
    assert!(
        v.insert_cross_reference(&CrossRefKind::Heading, "Kilns", CrossRefShow::Number)
            .is_err(),
        "number is captions only"
    );
    assert!(
        v.insert_cross_reference(&CrossRefKind::Bookmark, "_Ref000000001", CrossRefShow::Text)
            .is_err(),
        "hidden bookmark refused"
    );
    v.nav("caret.docStart", false).unwrap();
    assert!(
        v.insert_cross_reference(&CrossRefKind::Heading, "Kilns", CrossRefShow::Text)
            .is_err(),
        "caret inside the target heading refused"
    );
    assert_eq!(body_text(&v), before, "refusals mutate nothing");
    assert_eq!(v.content_revision(), content, "refusals bump nothing");

    // Ambiguity refuses instead of pointing at the
    // wrong entry: duplicated heading text, and an
    // earlier heading the target is a prefix of (the
    // engine's prefix match would take the earlier).
    let mut v = view("Same\nSame\nBody.");
    v.set_para_style(ParaStyle::Heading1).unwrap();
    v.nav("caret.paraDown", false).unwrap();
    v.set_para_style(ParaStyle::Heading1).unwrap();
    v.nav("caret.docEnd", false).unwrap();
    assert!(
        v.insert_cross_reference(&CrossRefKind::Heading, "Same", CrossRefShow::Text)
            .is_err(),
        "duplicate target refused"
    );

    let mut v = view("Alpha beta\nAlpha\nBody.");
    v.set_para_style(ParaStyle::Heading1).unwrap();
    v.nav("caret.paraDown", false).unwrap();
    v.set_para_style(ParaStyle::Heading1).unwrap();
    v.nav("caret.docEnd", false).unwrap();
    assert!(
        v.insert_cross_reference(&CrossRefKind::Heading, "Alpha", CrossRefShow::Text)
            .is_err(),
        "prefix-shadowed target refused"
    );
    assert_eq!(
        v.insert_cross_reference(&CrossRefKind::Heading, "Alpha beta", CrossRefShow::Text)
            .unwrap(),
        "Alpha beta",
        "the longer exact target still resolves"
    );
}

#[test]
fn caption_xref_update_fields_protected_and_roundtrip() {
    // Renaming a heading leaves the cross-reference
    // result stale until Update Fields, as Word.
    let mut v = view("Kilns\nSee ");
    v.set_para_style(ParaStyle::Heading1).unwrap();
    v.nav("caret.docEnd", false).unwrap();
    v.insert_cross_reference(&CrossRefKind::Heading, "Kilns", CrossRefShow::Text)
        .unwrap();
    v.insert_caption(&caption("Figure", "The kiln")).unwrap();
    v.nav("caret.docStart", false).unwrap();
    // The hidden _Ref bookmark's 3-byte start mark sits
    // before "Kilns", so its text is bytes 3..8.
    v.set_paragraph_selection_bytes(3, 8);
    v.insert_text("Ovens").unwrap();
    v.update_fields().unwrap();
    let text = body_text(&v);
    assert!(
        text.contains("See Ovens") && text.contains("Figure 1: The kiln"),
        "field results updated: {text:?}"
    );

    // Captions and cross-references round-trip .docx:
    // labels, targets, and results survive, and the
    // reopened document still updates its fields.
    let dir = std::env::temp_dir().join(format!("wc-bridge-xref-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("xref.docx");
    v.save_to(&path).unwrap();
    let mut reopened = DocumentView::open_path(&path).unwrap();
    assert_eq!(reopened.caption_labels(), ["Figure"]);
    assert_eq!(
        reopened.cross_ref_targets(&CrossRefKind::Caption("Figure".into())),
        ["Figure 1: The kiln"]
    );
    assert_eq!(
        reopened.cross_ref_targets(&CrossRefKind::Heading),
        ["Ovens"]
    );
    assert!(body_text(&reopened).contains("See Ovens"));
    reopened.update_fields().unwrap();
    assert!(body_text(&reopened).contains("Figure 1: The kiln"));
    std::fs::remove_dir_all(&dir).ok();

    // A protected document refuses caption,
    // cross-reference, and field update, mutating
    // nothing.
    let mut v = view("Kilns\nBody.");
    v.set_para_style(ParaStyle::Heading1).unwrap();
    v.nav("caret.docEnd", false).unwrap();
    v.session.doc.settings.protection = Some("readOnly".into());
    let before = body_text(&v);
    let content = v.content_revision();
    assert!(
        v.insert_caption(&caption("Figure", "x")).is_err(),
        "protected caption refused"
    );
    assert!(
        v.insert_cross_reference(&CrossRefKind::Heading, "Kilns", CrossRefShow::Text)
            .is_err(),
        "protected cross-reference refused"
    );
    assert!(v.update_fields().is_err(), "protected update refused");
    assert_eq!(body_text(&v), before, "refusals mutate nothing");
    assert_eq!(v.content_revision(), content, "refusals bump nothing");
}
