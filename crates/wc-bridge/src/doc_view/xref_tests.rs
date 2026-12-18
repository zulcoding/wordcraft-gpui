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

    // The selection the field replaces is deleted
    // before the engine looks the target up again, so
    // a deletion that changes which entry that second
    // lookup finds refuses instead of bookmarking a
    // different heading than the one picked (Dot PR
    // #41 P2): deleting "Extra" would leave "Alpha
    // beta" standing before "Alpha", and the engine's
    // prefix match would take it. Nothing mutates,
    // selection included.
    for first in ["ExtraAlpha beta", "ExtraAlpha"] {
        let mut v = view(&format!("{first}\nAlpha\nBody."));
        v.set_para_style(ParaStyle::Heading1).unwrap();
        v.nav("caret.paraDown", false).unwrap();
        v.set_para_style(ParaStyle::Heading1).unwrap();
        v.nav("caret.docStart", false).unwrap();
        v.set_paragraph_selection_bytes(0, 5);
        assert_eq!(v.selected_text(), "Extra");
        let before = body_text(&v);
        let content = v.content_revision();
        let err = v
            .insert_cross_reference(&CrossRefKind::Heading, "Alpha", CrossRefShow::Text)
            .unwrap_err();
        assert!(
            err.contains("replacing the selection"),
            "refusal says why: {err}"
        );
        assert_eq!(body_text(&v), before, "refusal mutates nothing");
        assert_eq!(v.content_revision(), content, "refusal bumps nothing");
        assert_eq!(v.selected_text(), "Extra", "selection kept exactly");
        // The same target from a plain caret still
        // inserts, and Update Fields keeps it on
        // "Alpha", never the earlier heading.
        v.nav("caret.docEnd", false).unwrap();
        assert_eq!(
            v.insert_cross_reference(&CrossRefKind::Heading, "Alpha", CrossRefShow::Text)
                .unwrap(),
            "Alpha"
        );
        v.update_fields().unwrap();
        let text = body_text(&v);
        assert!(
            text.contains("Body.Alpha") && !text.contains("Body.Alpha beta"),
            "updated field still points at Alpha: {text:?}"
        );
    }

    // A selection whose deletion leaves the target's
    // resolution standing is still replaced, and the
    // field still points at the picked heading after
    // Update Fields.
    let mut v = view("Extra stuff\nAlpha\nBody.");
    v.nav("caret.paraDown", false).unwrap();
    v.set_para_style(ParaStyle::Heading1).unwrap();
    v.nav("caret.docStart", false).unwrap();
    v.set_paragraph_selection_bytes(0, 5);
    assert_eq!(
        v.insert_cross_reference(&CrossRefKind::Heading, "Alpha", CrossRefShow::Text)
            .unwrap(),
        "Alpha",
        "safe selection replacement still inserts"
    );
    v.update_fields().unwrap();
    let text = body_text(&v);
    assert!(
        text.starts_with("Alpha stuff\nAlpha\nBody."),
        "selection replaced, field on Alpha after update: {text:?}"
    );

    // Track Changes does not exempt the shift (Dot
    // PR #41 round 2 P2): "Extra" inserted by this
    // author under tracking is physically removed
    // when the engine deletes the selection, so
    // replacing it would leave "Alpha beta" standing
    // before "Alpha" and the second lookup would
    // bookmark the earlier heading. The simulation
    // is the engine's own deletion under the real
    // author, so this refuses exactly as the
    // untracked case above — document, selection,
    // content revision, tracked changes, and the
    // revision log all unchanged.
    let mut v = view("Alpha beta\nAlpha\nBody.");
    v.set_para_style(ParaStyle::Heading1).unwrap();
    v.nav("caret.paraDown", false).unwrap();
    v.set_para_style(ParaStyle::Heading1).unwrap();
    v.set_track_changes(true).unwrap();
    v.nav("caret.docStart", false).unwrap();
    v.insert_text("Extra").unwrap();
    assert!(body_text(&v).starts_with("ExtraAlpha beta\nAlpha"));
    v.set_paragraph_selection_bytes(0, 5);
    assert_eq!(v.selected_text(), "Extra");
    let changes = |v: &mut DocumentView| {
        v.tracked_changes()
            .into_iter()
            .map(|c| (format!("{:?}", c.kind), c.author, c.text))
            .collect::<Vec<_>>()
    };
    let before = body_text(&v);
    let content = v.content_revision();
    let revisions = v.session.doc.revisions.len();
    let tracked_before = changes(&mut v);
    assert_eq!(tracked_before.len(), 1, "the inserted Extra is tracked");
    let err = v
        .insert_cross_reference(&CrossRefKind::Heading, "Alpha", CrossRefShow::Text)
        .unwrap_err();
    assert!(
        err.contains("replacing the selection"),
        "refusal says why: {err}"
    );
    assert_eq!(body_text(&v), before, "refusal mutates nothing");
    assert_eq!(v.content_revision(), content, "refusal bumps nothing");
    assert_eq!(v.selected_text(), "Extra", "selection kept exactly");
    assert_eq!(
        v.session.doc.revisions.len(),
        revisions,
        "refusal writes no revision"
    );
    assert_eq!(changes(&mut v), tracked_before, "tracked changes kept");
    // The same target from a plain caret still
    // inserts under tracking, and Update Fields
    // keeps it on "Alpha", never the earlier
    // heading.
    v.nav("caret.docEnd", false).unwrap();
    assert_eq!(
        v.insert_cross_reference(&CrossRefKind::Heading, "Alpha", CrossRefShow::Text)
            .unwrap(),
        "Alpha"
    );
    v.update_fields().unwrap();
    let text = body_text(&v);
    assert!(
        text.contains("Body.Alpha") && !text.contains("Body.Alpha beta"),
        "updated field still points at Alpha: {text:?}"
    );

    // A tracked deletion the engine only marks —
    // "Extra" is original text, not this author's
    // insertion — leaves the heading standing, so
    // the lookup cannot shift and the replacement
    // still inserts; the field stays on "Alpha"
    // after Update Fields. (A simulation that
    // physically deleted every tracked selection
    // would refuse this safe case.)
    let mut v = view("ExtraAlpha beta\nAlpha\nBody.");
    v.set_para_style(ParaStyle::Heading1).unwrap();
    v.nav("caret.paraDown", false).unwrap();
    v.set_para_style(ParaStyle::Heading1).unwrap();
    v.set_track_changes(true).unwrap();
    v.nav("caret.docStart", false).unwrap();
    v.set_paragraph_selection_bytes(0, 5);
    assert_eq!(
        v.insert_cross_reference(&CrossRefKind::Heading, "Alpha", CrossRefShow::Text)
            .unwrap(),
        "Alpha",
        "marked-deleted Extra still inserts"
    );
    v.update_fields().unwrap();
    let text = body_text(&v);
    assert!(
        text.starts_with("AlphaExtraAlpha beta\nAlpha\nBody."),
        "Extra stands marked deleted, field on Alpha after update: {text:?}"
    );

    // A same-author inserted selection whose
    // physical removal shifts nothing — "Extra"
    // before a body paragraph, not a heading —
    // likewise still inserts under tracking, and
    // the field stays on the picked heading after
    // Update Fields.
    let mut v = view("Alpha beta\nAlpha\nBody.");
    v.nav("caret.paraDown", false).unwrap();
    v.set_para_style(ParaStyle::Heading1).unwrap();
    v.set_track_changes(true).unwrap();
    v.nav("caret.docStart", false).unwrap();
    v.insert_text("Extra").unwrap();
    v.set_paragraph_selection_bytes(0, 5);
    assert_eq!(
        v.insert_cross_reference(&CrossRefKind::Heading, "Alpha", CrossRefShow::Text)
            .unwrap(),
        "Alpha",
        "safe tracked replacement still inserts"
    );
    v.update_fields().unwrap();
    let text = body_text(&v);
    assert!(
        text.starts_with("AlphaAlpha beta\nAlpha\nBody."),
        "Extra physically gone, field on Alpha after update: {text:?}"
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

    // A chapter separator of ":" puts a colon inside
    // the label and number itself ("Figure 2:3:
    // Overview"), where the engine's label-and-number
    // cut at the first colon would show "Figure 2"
    // and bookmark only that much (Dot PR #41 P2).
    // That combination refuses and mutates nothing;
    // the caption itself, its renumbering, an
    // entire-caption reference, and Update Fields all
    // keep the full number.
    let mut v = view("One\nIntro.\nTwo\nBody.\nTail.");
    v.set_para_style(ParaStyle::Heading1).unwrap();
    v.nav("caret.paraDown", false).unwrap();
    v.nav("caret.paraDown", false).unwrap();
    v.set_para_style(ParaStyle::Heading1).unwrap();
    v.nav("caret.paraDown", false).unwrap();
    let colon_chapter = |text: &str| CaptionOptions {
        chapter: Some(1),
        separator: ":".to_string(),
        ..caption("Figure", text)
    };
    assert_eq!(
        v.insert_caption(&colon_chapter("First")).unwrap(),
        "Figure 2:1: First"
    );
    assert_eq!(
        v.insert_caption(&colon_chapter("Second")).unwrap(),
        "Figure 2:2: Second"
    );
    assert_eq!(
        v.insert_caption(&colon_chapter("Overview")).unwrap(),
        "Figure 2:3: Overview"
    );
    // One inserted above renumbers the chapter's
    // following captions, Overview included.
    v.nav("caret.docStart", false).unwrap();
    for _ in 0..3 {
        v.nav("caret.paraDown", false).unwrap();
    }
    assert_eq!(v.paragraph_text(), "Body.");
    let above = CaptionOptions {
        above: true,
        ..colon_chapter("Inserted")
    };
    assert_eq!(v.insert_caption(&above).unwrap(), "Figure 2:1: Inserted");
    let text = body_text(&v);
    assert!(
        text.contains("Figure 2:4: Overview"),
        "following captions renumber: {text:?}"
    );
    v.nav("caret.docEnd", false).unwrap();
    let figure = CrossRefKind::Caption("Figure".into());
    let before = body_text(&v);
    let content = v.content_revision();
    let err = v
        .insert_cross_reference(&figure, "Figure 2:4: Overview", CrossRefShow::Number)
        .unwrap_err();
    assert!(err.contains("label and number"), "refusal says why: {err}");
    assert_eq!(body_text(&v), before, "refusal mutates nothing");
    assert_eq!(v.content_revision(), content, "refusal bumps nothing");
    // Entire caption still inserts and survives an
    // update untruncated.
    assert_eq!(
        v.insert_cross_reference(&figure, "Figure 2:4: Overview", CrossRefShow::Text)
            .unwrap(),
        "Figure 2:4: Overview"
    );
    v.update_fields().unwrap();
    let text = body_text(&v);
    assert!(
        text.contains("Figure 2:4: Overview\nFigure 2:4: Overview")
            || text.ends_with("Figure 2:4: Overview"),
        "updated reference keeps the full caption: {text:?}"
    );
    assert!(
        !text.contains("Figure 2\n"),
        "no truncated label-and-number result: {text:?}"
    );

    // The same chapter numbering with a "-" separator
    // has no colon inside the label and number, so
    // label-and-number inserts and updates whole.
    let mut v = view("Kilns\nBody.\nTail.");
    v.set_para_style(ParaStyle::Heading1).unwrap();
    v.nav("caret.paraDown", false).unwrap();
    let dashed = CaptionOptions {
        chapter: Some(1),
        separator: "-".to_string(),
        ..caption("Figure", "The kiln")
    };
    assert_eq!(v.insert_caption(&dashed).unwrap(), "Figure 1-1: The kiln");
    v.nav("caret.docEnd", false).unwrap();
    assert_eq!(
        v.insert_cross_reference(&figure, "Figure 1-1: The kiln", CrossRefShow::Number)
            .unwrap(),
        "Figure 1-1"
    );
    v.update_fields().unwrap();
    assert!(
        body_text(&v).ends_with("Figure 1-1"),
        "label-and-number survives update: {:?}",
        body_text(&v)
    );

    // Update Fields runs the same TOC preflight as
    // Update Table (Dot PR #41 P2): two inline tables
    // of contents sharing one paragraph refuse,
    // because the engine's regenerate clears every
    // TOC cache in that paragraph before computing
    // page numbers — the non-target cache would be
    // lost and the numbers could be wrong. The
    // refusal mutates nothing, caches included.
    {
        use wordcraft_engine::doc::props::CharProps;
        use wordcraft_engine::doc::{InlineObject, Path};
        let cached = |result: &str| InlineObject::Field {
            instr: "TOC \\o \"1-3\" \\h \\z \\u".into(),
            result: result.into(),
            locked: false,
            dirty: false,
            code: false,
            form: String::new(),
        };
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
            para.insert_object(n, cached("SecondCache"), &CharProps::default())
                .unwrap();
            para.insert_object(11, cached("FirstCache"), &CharProps::default())
                .unwrap();
        }
        let mut v = DocumentView::from_session(Session::new(doc), "b24".into());
        v.nav("caret.docEnd", false).unwrap();
        v.insert_text(" Tail.").unwrap();
        v.undo().unwrap();
        v.nav("caret.docStart", false).unwrap();
        v.set_paragraph_selection_bytes(0, 4);
        let before = body_text(&v);
        let content = v.content_revision();
        let dirty = v.dirty();
        let err = v.update_fields().unwrap_err();
        assert!(
            err.contains("shares this one's paragraph"),
            "refusal says why: {err}"
        );
        assert_eq!(body_text(&v), before, "refusal mutates nothing");
        let caches: Vec<String> = v.session.doc.body[0]
            .as_para()
            .unwrap()
            .objects
            .iter()
            .filter_map(|object| match object {
                InlineObject::Field { result, .. } => Some(result.clone()),
                _ => None,
            })
            .collect();
        assert_eq!(
            caches,
            ["FirstCache", "SecondCache"],
            "refusal keeps every cache"
        );
        assert_eq!(
            v.paragraph_selection_bytes(),
            (0, 4),
            "selection kept exactly"
        );
        assert_eq!(v.content_revision(), content, "refusal bumps nothing");
        assert_eq!(v.dirty(), dirty, "refusal records nothing");
        v.redo().unwrap();
        assert!(
            body_text(&v).contains("Tail."),
            "redo kept through the refusal: {:?}",
            body_text(&v)
        );
    }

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

    // Protected with a table of contents: Update
    // Fields regenerates the table first, so that
    // refusal too restores everything exactly.
    let mut v = view("Kilns\nBody.");
    v.set_para_style(ParaStyle::Heading1).unwrap();
    v.nav("caret.docStart", false).unwrap();
    assert!(!v.insert_toc(1).unwrap(), "table inserted");
    v.session.doc.settings.protection = Some("readOnly".into());
    let before = body_text(&v);
    let content = v.content_revision();
    assert!(v.update_fields().is_err(), "protected table update refused");
    assert_eq!(body_text(&v), before, "refusal mutates nothing");
    assert_eq!(v.content_revision(), content, "refusal bumps nothing");
}

#[test]
fn update_fields_pageref_follows_toc_growth_in_one_click() {
    // The engine computes PAGEREF page numbers
    // before it regenerates the table of contents
    // at the end of its field update, so a table
    // that grows by more than a page would leave a
    // page cross-reference stale — the page from
    // before the growth — until a second update
    // (Dot PR #41 round 2 P2). Update Fields
    // regenerates the table first, so one click
    // lands the PAGEREF on the target's final page,
    // matching the table's own entry, and the
    // result survives save/reopen.
    let chapters: Vec<String> = (1..=80).map(|n| format!("Chapter {n:02}")).collect();
    let text = format!("See page \nTarget\n{}", chapters.join("\n"));
    let mut v = view(&text);
    // Only "Target" is a heading when the table is
    // built and the page reference inserted, so
    // both start on page 1 with a one-entry table.
    v.nav("caret.paraDown", false).unwrap();
    assert_eq!(v.paragraph_text(), "Target");
    v.set_para_style(ParaStyle::Heading1).unwrap();
    v.nav("caret.docStart", false).unwrap();
    assert!(!v.insert_toc(1).unwrap(), "table inserted");
    for _ in 0..30 {
        if v.paragraph_text().starts_with("See page") {
            break;
        }
        v.nav("caret.paraDown", false).unwrap();
    }
    assert!(v.paragraph_text().starts_with("See page"));
    let end = v.paragraph_text().len();
    v.set_paragraph_selection_bytes(end, end);
    assert_eq!(
        v.insert_cross_reference(&CrossRefKind::Heading, "Target", CrossRefShow::Page)
            .unwrap(),
        "1",
        "target starts on page 1"
    );
    // The chapters become headings after the
    // target, so they do not move it themselves —
    // only the table's growth on update can, by
    // more than a page of new entries.
    for _ in 0..30 {
        if v.paragraph_text().starts_with("Chapter") {
            break;
        }
        v.nav("caret.paraDown", false).unwrap();
    }
    for _ in 0..chapters.len() {
        assert!(v.paragraph_text().starts_with("Chapter"));
        v.set_para_style(ParaStyle::Heading1).unwrap();
        let _ = v.nav("caret.paraDown", false);
    }
    let before = body_text(&v);
    assert!(
        before.contains("See page 1"),
        "stale page stands: {before:?}"
    );
    assert!(
        !before.contains("Chapter 01\t"),
        "table still has its one entry: {before:?}"
    );

    // One click: the table grows past a page, the
    // target moves with it, and the PAGEREF reads
    // the final page — the same page the table's
    // own Target entry reads.
    v.update_fields().unwrap();
    let page_of = |text: &str, prefix: &str| -> String {
        text.lines()
            .find_map(|line| line.strip_prefix(prefix))
            .unwrap_or_else(|| panic!("no line {prefix:?} in {text:?}"))
            .trim()
            .to_string()
    };
    let text = body_text(&v);
    let pageref = page_of(&text, "See page ");
    let entry = page_of(&text, "Target\t");
    assert_ne!(pageref, "1", "target moved off page 1: {text:?}");
    assert_eq!(pageref, entry, "PAGEREF matches the final layout: {text:?}");
    assert!(
        text.contains("Chapter 80\t"),
        "table grew to every chapter: {text:?}"
    );

    // The table, the fields, and the growth are one
    // undo step: one undo restores the one-entry
    // table and the page-1 reference, redo replays
    // the final state.
    v.undo().unwrap();
    assert_eq!(
        body_text(&v),
        before,
        "one undo restores the pre-update state"
    );
    v.redo().unwrap();
    assert_eq!(body_text(&v), text, "redo replays the final state");

    // Save/reopen keeps the final page, and a
    // further update there is stable.
    let dir = std::env::temp_dir().join(format!("wc-bridge-xref-toc-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("toc-pageref.docx");
    v.save_to(&path).unwrap();
    let mut reopened = DocumentView::open_path(&path).unwrap();
    let text = body_text(&reopened);
    assert_eq!(
        page_of(&text, "See page "),
        pageref,
        "reopened PAGEREF final"
    );
    assert_eq!(page_of(&text, "Target\t"), pageref, "reopened entry final");
    reopened.update_fields().unwrap();
    let text = body_text(&reopened);
    assert_eq!(page_of(&text, "See page "), pageref, "second update stable");
    assert_eq!(page_of(&text, "Target\t"), pageref, "entry stable");
    std::fs::remove_dir_all(&dir).ok();
}

#[test]
fn update_fields_pageref_after_heading_field_grows_toc() {
    // Dot PR #41 round 3 P2: heading TITLE field
    // cached short, property long. One Update
    // Fields must land PAGEREF on final page.
    let chapters: Vec<String> = (1..=5).map(|n| format!("Chapter {n:02}")).collect();
    let text = format!("T\nSee page \nTarget\n{}", chapters.join("\n"));
    let mut v = view(&text);
    v.set_para_style(ParaStyle::Heading1).unwrap();
    // Replace heading text "T" with TITLE field cached "T".
    v.set_paragraph_selection_bytes(0, 1);
    v.session
        .run(
            "insert.field",
            &serde_json::json!({"instr":"TITLE","result":"T"}),
        )
        .unwrap();
    v.nav("caret.paraDown", false).unwrap();
    v.nav("caret.paraDown", false).unwrap();
    assert_eq!(v.paragraph_text(), "Target");
    v.set_para_style(ParaStyle::Heading1).unwrap();
    for ch in &chapters {
        v.nav("caret.paraDown", false).unwrap();
        assert_eq!(&v.paragraph_text(), ch);
        v.set_para_style(ParaStyle::Heading1).unwrap();
    }
    v.nav("caret.docStart", false).unwrap();
    assert!(!v.insert_toc(1).unwrap());
    for _ in 0..30 {
        if v.paragraph_text().starts_with("See page") {
            break;
        }
        v.nav("caret.paraDown", false).unwrap();
    }
    assert!(
        v.paragraph_text().starts_with("See page"),
        "{}",
        v.paragraph_text()
    );
    let end = v.paragraph_text().len();
    v.set_paragraph_selection_bytes(end, end);
    let page = v
        .insert_cross_reference(&CrossRefKind::Heading, "Target", CrossRefShow::Page)
        .unwrap();
    v.session.doc.core.title = "LongTitleWord ".repeat(120).trim().to_string();
    let before = body_text(&v);
    v.update_fields().unwrap();
    let text = body_text(&v);
    let page_of = |prefix: &str| {
        text.lines()
            .find_map(|l| l.strip_prefix(prefix))
            .unwrap_or_else(|| panic!("no {prefix:?} in {text:?}"))
            .trim()
            .to_string()
    };
    let pageref = page_of("See page ");
    let entry = page_of("Target\t");
    assert_ne!(pageref, page, "target moved: {text:?}");
    assert_eq!(pageref, entry, "PAGEREF final page: {text:?}");
    v.undo().unwrap();
    assert_eq!(body_text(&v), before, "one undo");
}

#[test]
fn update_fields_property_setter_one_pass_semantics() {
    // Dot PR #41 round 4 P2: reader before setter
    // keeps old value in one pass; with TOC the
    // combination refuses unchanged.
    let mut v = view("Reader \nSetter ");
    v.session.doc.core.title = "Lama".into();
    v.set_paragraph_selection_bytes(7, 7);
    v.session
        .run(
            "insert.field",
            &serde_json::json!({"instr":"TITLE","result":"?"}),
        )
        .unwrap();
    v.nav("caret.paraDown", false).unwrap();
    let end = v.paragraph_text().len();
    v.set_paragraph_selection_bytes(end, end);
    v.session
        .run(
            "insert.field",
            &serde_json::json!({"instr":"TITLE \"Baru\"","result":"?"}),
        )
        .unwrap();
    v.session.doc.core.title = "Lama".into();
    v.update_fields().unwrap();
    let text = body_text(&v);
    assert!(text.contains("Reader Lama"), "{text:?}");
    assert_eq!(v.session.doc.core.title, "Baru");
    // With TOC: still one-pass reader semantics.
    v.session.doc.core.title = "Lama".into();
    v.nav("caret.docStart", false).unwrap();
    v.set_para_style(ParaStyle::Heading1).unwrap();
    assert!(!v.insert_toc(1).unwrap());
    v.update_fields().unwrap();
    let text = body_text(&v);
    assert!(
        text.lines().any(|l| l.starts_with("Reader Lama\t")),
        "TOC entry: {text:?}"
    );
    assert!(!text.contains("Reader Baru"), "{text:?}");
    assert_eq!(v.session.doc.core.title, "Baru");
}

#[test]
fn update_fields_pageref_without_toc_after_field_grows() {
    let mut text = String::from("See page \n");
    for _ in 0..30 {
        text.push_str("Word T word\n");
    }
    text.push_str("Target");
    let mut v = view(&text);
    for _ in 0..30 {
        v.nav("caret.paraDown", false).unwrap();
        v.set_paragraph_selection_bytes(5, 6);
        v.session
            .run(
                "insert.field",
                &serde_json::json!({"instr":"TITLE","result":"T"}),
            )
            .unwrap();
    }
    v.nav("caret.paraDown", false).unwrap();
    assert_eq!(v.paragraph_text(), "Target");
    v.set_para_style(ParaStyle::Heading1).unwrap();
    v.nav("caret.docStart", false).unwrap();
    let end = v.paragraph_text().len();
    v.set_paragraph_selection_bytes(end, end);
    let page = v
        .insert_cross_reference(&CrossRefKind::Heading, "Target", CrossRefShow::Page)
        .unwrap();
    v.session.doc.core.title = "LongTitleWord\n".repeat(20).trim().to_string();
    v.update_fields().unwrap();
    let text = body_text(&v);
    let pageref = text
        .lines()
        .find_map(|l| l.strip_prefix("See page "))
        .unwrap()
        .trim()
        .to_string();
    assert_ne!(
        pageref, page,
        "target moved, PAGEREF final: {pageref} vs {page}"
    );
    v.update_fields().unwrap();
    let text2 = body_text(&v);
    assert_eq!(
        text2
            .lines()
            .find_map(|l| l.strip_prefix("See page "))
            .unwrap()
            .trim(),
        pageref
    );
}

#[test]
fn update_fields_empty_setter_keeps_heading_and_toc() {
    let mut v = view("T\nSetter ");
    v.session.doc.core.title = "Lama".into();
    v.set_para_style(ParaStyle::Heading1).unwrap();
    v.set_paragraph_selection_bytes(0, 1);
    v.session
        .run(
            "insert.field",
            &serde_json::json!({"instr":"TITLE","result":"T"}),
        )
        .unwrap();
    v.nav("caret.paraDown", false).unwrap();
    let end = v.paragraph_text().len();
    v.set_paragraph_selection_bytes(end, end);
    v.session
        .run(
            "insert.field",
            &serde_json::json!({"instr":"TITLE \"\"","result":"?"}),
        )
        .unwrap();
    v.session.doc.core.title = "Lama".into();
    v.nav("caret.docStart", false).unwrap();
    assert!(!v.insert_toc(1).unwrap());
    let before = body_text(&v);
    v.update_fields().unwrap();
    let text = body_text(&v);
    assert!(
        text.lines().any(|l| l.starts_with("Lama\t")),
        "TOC entry Lama: {text:?}"
    );
    assert!(text.contains("\nLama\n"), "heading Lama: {text:?}");
    assert_eq!(v.session.doc.core.title, "");
    v.undo().unwrap();
    assert_eq!(body_text(&v), before, "one undo");
}

#[test]
fn update_fields_preserves_each_field_lock_identity() {
    let mut v = view("A T\nB T");
    v.session.doc.core.title = "Lama".into();
    for locked in [false, true] {
        v.set_paragraph_selection_bytes(2, 3);
        v.session
            .run(
                "insert.field",
                &serde_json::json!({"instr":"TITLE","result":"Lama"}),
            )
            .unwrap();
        if locked {
            // Lock the just-inserted field directly.
            let path = v.session.doc.para_paths(StoryRef::Body)[1].clone();
            let para = v.session.doc.para_mut(StoryRef::Body, &path).unwrap();
            for o in &mut para.objects {
                if let wordcraft_engine::doc::InlineObject::Field { locked, .. } = o {
                    *locked = true;
                }
            }
        }
        v.nav("caret.paraDown", false).unwrap();
    }
    v.update_fields().unwrap();
    let locks: Vec<bool> = v
        .session
        .doc
        .body
        .iter()
        .filter_map(|b| b.as_para())
        .flat_map(|p| &p.objects)
        .filter_map(|o| match o {
            wordcraft_engine::doc::InlineObject::Field { locked, .. } => Some(*locked),
            _ => None,
        })
        .collect();
    assert_eq!(locks, [false, true]);
    v.session.doc.core.title = "Baru".into();
    v.update_fields().unwrap();
    let text = body_text(&v);
    assert!(text.contains("A Baru"), "{text:?}");
    assert!(text.contains("B Lama"), "{text:?}");
}

#[test]
fn refused_caption_cross_reference_keep_autocap_pronoun_continuation() {
    // Batch 76 (the batch-68 class, the direct-run
    // acts): the AutoCorrect continuation behind an
    // auto-capitalised `I ` — Backspace restores the
    // lowercase `i` the user typed — is engine-private
    // state a failed command run clears. Running a
    // protected caption or cross-reference insert
    // into the guard cleared it, so a refusal the
    // docs call mutating nothing ate the reversal and
    // the Backspace after it left `I` standing. The
    // guard's refusal is now asked for at the
    // standing selection before any command runs, so
    // no command runs and the reversal survives both.
    let mut v = view("Tail\nKilns");
    v.nav("caret.paraDown", false).unwrap();
    v.set_para_style(ParaStyle::Heading1).unwrap();
    v.nav("caret.docStart", false).unwrap();
    v.insert_text("i").unwrap();
    v.insert_text(" ").unwrap();
    assert!(
        body_text(&v).starts_with("I Tail"),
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
        .insert_caption(&caption("Figure", "The kiln"))
        .unwrap_err();
    assert!(
        err.contains("references.caption") && err.contains("protected"),
        "{err}"
    );
    let err = v
        .insert_cross_reference(&CrossRefKind::Heading, "Kilns", CrossRefShow::Text)
        .unwrap_err();
    assert!(
        err.contains("insert.crossReference") && err.contains("protected"),
        "{err}"
    );
    assert!(v.caption_labels().is_empty(), "no caption landed");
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
        body_text(&v).starts_with("iTail"),
        "the lowercase-i reversal survives the refused caption/cross-reference: {:?}",
        body_text(&v)
    );
}
