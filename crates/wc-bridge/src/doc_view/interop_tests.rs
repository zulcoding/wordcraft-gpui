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

// Batches 585–586: Writer exported the package and Ben's insertion. Ana's
// paragraph mark deletion is a single OOXML insertion; see the fixture's provenance.
#[test]
fn acceptance_external_tracked_paragraph_mark_deletion_neighbor_revision_survives() {
    let fixture =
        Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/libreoffice-tracked-mark.docx");
    let original = std::fs::read(&fixture).unwrap();
    let dir = temp_dir("libreoffice-tracked-mark");

    let assert_state = |view: &DocumentView, joined: bool, phase: &str| {
        let (body, styles): (&str, &[&str]) = if joined {
            ("Aßx日yΩ\ntail NEW end", &["Heading1", "Normal"])
        } else {
            (
                "Aßx\n日yΩ\ntail NEW end",
                &["Heading1", "Heading2", "Normal"],
            )
        };
        assert_eq!(view.body_text(), body, "{phase}: body text");
        let doc = &view.session.doc;
        assert_eq!(doc.body.len(), styles.len(), "{phase}: paragraph count");
        assert_eq!(
            doc.styles.get("Heading1").unwrap().next.as_deref(),
            Some("BodyText"),
            "{phase}: imported Heading1 successor ID, not the builtin Normal"
        );
        for (idx, &style) in styles.iter().enumerate() {
            let para = doc.para_at(&Pos::body(idx, 0)).unwrap();
            assert_eq!(
                para.props.style.as_deref(),
                Some(style),
                "{phase}: paragraph {idx} style ID"
            );
            let (size, chars) = match style {
                "Heading1" => (20.0, if joined { 6 } else { 3 }),
                "Heading2" => (16.0, 3),
                _ => continue,
            };
            let mut covered = 0;
            for (range, props) in para.run_ranges() {
                let resolved = doc.styles.resolve_char(para.props.style.as_deref(), props);
                assert_eq!(
                    (resolved.size, resolved.bold),
                    (size, true),
                    "{phase}: {style} run {range:?}"
                );
                covered += para.text[range].chars().count();
            }
            assert_eq!(covered, chars, "{phase}: {style} run character coverage");
        }
    };
    let assert_open = |view: &DocumentView, path: &Path, phase: &str| {
        assert!(!view.dirty(), "{phase}: freshly opened DOCX is clean");
        assert_eq!(view.format(), Some(DocFormat::Docx), "{phase}: format");
        assert_eq!(view.path(), Some(path), "{phase}: path");
        assert!(
            view.track_changes_enabled(),
            "{phase}: trackRevisions is on"
        );
    };

    let deletion = TrackedChange {
        kind: TrackedChangeKind::Delete,
        author: "Ana".into(),
        date: "2026-12-24T10:00:00Z".into(),
        text: "\n".into(),
        description: None,
        start: Pos::body(0, 4), // Aßx is four UTF-8 bytes.
        end: Pos::body(1, 0),
    };
    let ben_at = |idx| TrackedChange {
        kind: TrackedChangeKind::Insert,
        author: "Ben".into(),
        date: "2026-12-24T11:00:00Z".into(),
        text: "NEW".into(),
        description: None,
        start: Pos::body(idx, 5),
        end: Pos::body(idx, 8),
    };
    for (accept, ben_idx, outcome) in [(true, 1, "accept"), (false, 2, "reject")] {
        let mut view = DocumentView::open_path(&fixture).unwrap();
        let phase = &format!("{outcome} / external open");
        assert_open(&view, &fixture, phase);
        assert_state(&view, false, phase);
        assert_eq!(
            view.tracked_changes(),
            [deletion.clone(), ben_at(2)],
            "{phase}: exact pending revisions in reading order"
        );

        assert!(view.navigate_change(true).unwrap(), "{outcome}: navigate");
        assert_eq!(
            view.session.sel,
            Selection {
                anchor: deletion.start.clone(),
                focus: deletion.end.clone(),
            },
            "{outcome}: select only the paragraph break"
        );
        assert!(!view.dirty(), "{outcome}: navigating to Ana stays clean");
        assert_eq!(
            view.resolve_change(accept, false).unwrap(),
            TrackedResolve::Resolved,
            "{outcome}: resolve only the selected deletion"
        );
        assert!(view.dirty(), "{outcome}: resolving Ana marks dirty");
        // Accept collapses to the join; reject collapses to the end of heading 1.
        assert_eq!(
            view.session.sel,
            Selection::caret(Pos::body(0, 4)),
            "{outcome}: post-resolve caret without moving to Ben's revision"
        );
        assert_state(&view, accept, outcome);
        assert_eq!(
            view.tracked_changes(),
            [ben_at(ben_idx)],
            "{outcome}: only Ben's insertion remains pending"
        );

        let target = dir.join(format!("{outcome}.docx"));
        view.save_to(&target).unwrap();
        assert!(!view.dirty(), "{outcome}: save-as clears dirty");
        let mut reopened = DocumentView::open_path(&target).unwrap();
        let phase = &format!("{outcome} / reopen");
        assert_open(&reopened, &target, phase);
        assert_state(&reopened, accept, phase);
        let ben = ben_at(ben_idx);
        assert_eq!(
            reopened.tracked_changes().as_slice(),
            std::slice::from_ref(&ben),
            "{phase}: only Ben's insertion is still pending"
        );
        assert!(reopened.navigate_change(true).unwrap(), "{phase}: navigate");
        assert_eq!(
            reopened.session.sel,
            Selection {
                anchor: ben.start,
                focus: ben.end,
            },
            "{phase}: select only Ben's insertion"
        );
        assert!(!reopened.dirty(), "{phase}: navigating to Ben stays clean");
        assert_eq!(
            reopened.resolve_change(accept, false).unwrap(),
            TrackedResolve::Resolved,
            "{outcome}: resolve Ben's insertion"
        );
        assert!(reopened.dirty(), "{outcome}: resolving Ben marks dirty");
        assert!(
            reopened.tracked_changes().is_empty(),
            "{outcome}: no revisions remain after resolving Ben"
        );
        let final_body = if accept {
            "Aßx日yΩ\ntail NEW end"
        } else {
            "Aßx\n日yΩ\ntail  end"
        };
        assert_eq!(reopened.body_text(), final_body, "{outcome}: resolved body");

        let final_target = dir.join(format!("{outcome}-ben-resolved.docx"));
        reopened.save_to(&final_target).unwrap();
        assert!(!reopened.dirty(), "{outcome}: second save-as clears dirty");
        let mut final_view = DocumentView::open_path(&final_target).unwrap();
        let phase = &format!("{outcome} / final reopen");
        assert_open(&final_view, &final_target, phase);
        assert!(
            final_view.tracked_changes().is_empty(),
            "{phase}: no revisions after reopen"
        );
        assert_eq!(final_view.body_text(), final_body, "{phase}: body text");
        assert!(
            std::fs::read(&fixture).unwrap() == original,
            "{phase}: save-as must not change the external fixture"
        );
    }
}

// Batch 586: unmodified external Writer output; see
// tests/fixtures/libreoffice-footnotes.PROVENANCE.md.
#[test]
fn acceptance_external_libreoffice_footnote_reference_deletion_round_trips() {
    use std::process::Command;
    use wordcraft_engine::doc::para::{InlineObject, NoteKind as EngineNoteKind};

    const FIRST: &str = "First ß note.";
    const SECOND: &str = "Second 日 note Ω.";
    let fixture =
        Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/libreoffice-footnotes.docx");
    let original = std::fs::read(&fixture).unwrap();

    let assert_open = |view: &DocumentView, path: &Path, phase: &str| {
        assert!(!view.dirty(), "{phase}: freshly opened DOCX is clean");
        assert_eq!(view.format(), Some(DocFormat::Docx), "{phase}: format");
        assert_eq!(view.path(), Some(path), "{phase}: path");
    };
    let assert_state = |view: &DocumentView, deleted: bool, refs: &[(usize, u32)], phase: &str| {
        // An automatic note reference contributes nothing to body_text().
        // The stored paragraph has one U+FFFC object slot per reference, so
        // check both the stored text and which note ID sits at each byte offset.
        assert_eq!(
            view.body_text(),
            "Aßx\nAlpha beta Gamma delta.",
            "{phase}: plain body text"
        );
        let doc = &view.session.doc;
        assert_eq!(doc.body.len(), 2, "{phase}: paragraph count");
        let body = doc.para_at(&Pos::body(1, 0)).unwrap();
        let stored = if deleted {
            "Alpha beta Gamma\u{fffc} delta."
        } else {
            "Alpha\u{fffc} beta Gamma\u{fffc} delta."
        };
        assert_eq!(body.text, stored, "{phase}: body text with reference slots");
        let actual_refs: Vec<_> = body
            .objects_with_offsets()
            .map(|(off, object)| match object {
                InlineObject::NoteRef {
                    kind: EngineNoteKind::Footnote,
                    id,
                    ..
                } => (off, *id),
                _ => panic!("{phase}: unexpected body object at {off}: {object:?}"),
            })
            .collect();
        assert_eq!(
            actual_refs, refs,
            "{phase}: footnote positions and note IDs"
        );

        let heading = doc.para_at(&Pos::body(0, 0)).unwrap();
        let style_id = heading.props.style.as_deref();
        assert_eq!(style_id, Some("Heading1"), "{phase}: heading style ID");
        let style = doc.styles.get("Heading1").unwrap();
        assert_eq!(
            style.next.as_deref(),
            Some("BodyText"),
            "{phase}: Heading1 successor"
        );
        assert_eq!(
            (style.chr.size, style.chr.bold),
            (Some(20.0), Some(true)),
            "{phase}: Heading1 style definition"
        );
        let mut covered = 0;
        for (range, props) in heading.run_ranges() {
            assert_eq!(
                (props.size, props.bold, props.size_cs, props.bold_cs),
                (None, None, None, None),
                "{phase}: heading run {range:?} has no direct size or bold"
            );
            let resolved = doc.styles.resolve_char(style_id, props);
            assert_eq!(
                (resolved.size, resolved.bold),
                (20.0, true),
                "{phase}: heading run {range:?}"
            );
            covered += heading.text[range].chars().count();
        }
        assert_eq!(covered, 3, "{phase}: heading run character coverage");
        let props = &heading.mark;
        assert_eq!(
            (props.size, props.bold, props.size_cs, props.bold_cs),
            (None, None, None, None),
            "{phase}: heading paragraph mark has no direct size or bold"
        );
        let mark = doc.styles.resolve_char(style_id, props);
        assert_eq!(
            (mark.size, mark.bold),
            (20.0, true),
            "{phase}: heading paragraph mark"
        );
    };

    let mut view = DocumentView::open_path(&fixture).unwrap();
    assert_open(&view, &fixture, "external open");
    let imported = view.notes();
    let [first, second] = imported.as_slice() else {
        panic!("external open: expected exactly two notes, got {imported:?}");
    };
    assert_eq!(
        [
            (first.kind, first.text.as_str()),
            (second.kind, second.text.as_str())
        ],
        [(NoteKind::Footnote, FIRST), (NoteKind::Footnote, SECOND)],
        "external open: exact notes in order"
    );
    assert_ne!(first.id, second.id, "external open: distinct note IDs");
    assert_state(
        &view,
        false,
        &[(5, first.id), (19, second.id)],
        "external open",
    );

    view.nav("caret.docStart", false).unwrap();
    assert_eq!(view.next_footnote().unwrap(), NextFootnoteOutcome::Moved);
    // Next Footnote lands immediately before the object: forward Delete
    // removes only its slot, not the preceding letter or following space.
    assert_eq!(view.session.sel, Selection::caret(Pos::body(1, 5)));
    assert!(view.delete_forward().unwrap(), "reference deletion landed");
    // Capture immediately, but assert last so a live orphan cannot mask what
    // was serialized or what a fresh import sees.
    let notes_after_delete = view.notes();
    assert!(view.dirty(), "reference deletion dirties the document");
    assert_state(&view, true, &[(16, second.id)], "after delete");

    let dir = temp_dir("libreoffice-footnotes");
    let target = dir.join("round-trip.docx");
    view.save_to(&target).unwrap();
    assert!(!view.dirty(), "save-as clears dirty");

    // Check the package itself, independently of the engine importer.
    let inspect = Command::new("python3")
        .args([
            "-I",
            "-c",
            r#"
import sys
from xml.etree import ElementTree as ET
from zipfile import ZipFile

w = '{http://schemas.openxmlformats.org/wordprocessingml/2006/main}'
with ZipFile(sys.argv[1]) as docx:
    def read_part(name):
        entry = docx.getinfo(name)
        assert entry.file_size <= 1024 * 1024, f'unexpectedly large DOCX part: {name}'
        return docx.read(entry)

    document = ET.fromstring(read_part('word/document.xml'))
    notes_xml = read_part('word/footnotes.xml').decode('utf-8')
    footnotes = ET.fromstring(notes_xml)

refs = list(document.iter(w + 'footnoteReference'))
assert len(refs) == 1, f'expected one serialized footnote reference, got {len(refs)}'
notes = [note for note in footnotes.findall(w + 'footnote')
         if note.get(w + 'type') not in ('separator', 'continuationSeparator')]
assert len(notes) == 1, f'expected one serialized ordinary footnote, got {len(notes)}'
note = notes[0]
assert note.get(w + 'type', 'normal') == 'normal', 'remaining footnote is not ordinary'
assert refs[0].attrib[w + 'id'] == note.attrib[w + 'id'], 'serialized footnote IDs do not match'
text = ''.join(t.text or '' for t in note.iter(w + 't'))
assert text == sys.argv[3], f'wrong serialized footnote text: {text!r}'
first = sys.argv[2]
assert first not in notes_xml and first not in ''.join(footnotes.itertext()), 'deleted note text was serialized'
"#,
        ])
        .arg(&target)
        .args([FIRST, SECOND])
        .output()
        .expect("launch python3 to inspect saved footnotes");
    assert!(
        inspect.status.success(),
        "saved DOCX footnote integrity ({}): {}",
        inspect.status,
        String::from_utf8_lossy(&inspect.stderr)
    );

    let mut reopened = DocumentView::open_path(&target).unwrap();
    assert_open(&reopened, &target, "after reopen");
    // IDs are session-local part handles: reopening can allocate new IDs.
    // Check the new ID against the reopened reference, not the old session.
    let reopened_notes = reopened.notes();
    let [remaining] = reopened_notes.as_slice() else {
        panic!("after reopen: expected exactly one footnote, got {reopened_notes:?}");
    };
    assert_eq!(
        (remaining.kind, remaining.text.as_str()),
        (NoteKind::Footnote, SECOND),
        "after reopen: exact surviving note"
    );
    assert_state(&reopened, true, &[(16, remaining.id)], "after reopen");
    assert!(
        std::fs::read(&fixture).unwrap() == original,
        "save-as must not change the external fixture"
    );
    assert_eq!(
        notes_after_delete.as_slice(),
        std::slice::from_ref(second),
        "immediately after delete: notes() must contain only the surviving footnote with its imported ID (no orphan)"
    );
}

// Batch 575: the reverse direction. LibreOffice must consume DOCX written by
// Wordcraft, and the oracle must not share Wordcraft's importer or style resolver.
#[test]
fn acceptance_libreoffice_consumes_wordcraft_multibyte_mixed_bold_docx() {
    const PREFIX: &str = "Zürich — café ";
    const BOLD: &str = "日本語 ß";
    const SUFFIX: &str = " Ωμέγα ☃ 𝄞 fin.";
    const PLAIN: &str = "Plain ßΩ日 tail — naïve.";

    // Guard the oracle even when local development skips the external tool.
    assert!(lo_paragraphs("", "<w:styles/>").is_err());
    assert!(lo_paragraphs("<w:document><w:body/></w:document>", "<w:styles/>").is_err());
    let with_break =
        "<w:document><w:body><w:p><w:r><w:t>x</w:t><w:br/></w:r></w:p></w:body></w:document>";
    assert_eq!(
        lo_paragraphs(with_break, "<w:styles/>").unwrap_err(),
        "unexpected <w:br> in run"
    );
    // Writer normally emits direct bold for this case. Exercise the style
    // fallback and precedence independently so a direct-only oracle can't pass.
    let styles = r#"<w:styles>
        <w:docDefaults><w:rPrDefault><w:rPr><w:b/></w:rPr></w:rPrDefault></w:docDefaults>
        <w:style w:styleId="Plain"><w:pPr><w:rPr><w:b/></w:rPr></w:pPr>
            <w:rPr><w:b w:val="off"/></w:rPr></w:style>
        <w:style w:styleId="Para"><w:basedOn w:val="Plain"/></w:style>
        <w:style w:styleId="Char"><w:rPr><w:b/></w:rPr></w:style>
        <w:style w:styleId="Derived"><w:basedOn w:val="Char"/></w:style>
    </w:styles>"#;
    let styled = r#"<w:document><w:body>
        <w:p><w:pPr><w:pStyle w:val="Para"/></w:pPr>
            <w:r><w:rPr><w:rStyle w:val="Derived"/><w:b w:val="0"/></w:rPr><w:t>1</w:t></w:r>
            <w:r><w:rPr><w:rStyle w:val="Derived"/></w:rPr><w:t>&#x1D11E;</w:t><w:t>&amp;</w:t></w:r>
            <w:r><w:rPr><w:bCs/><w:bidi/></w:rPr><w:t>&#51;</w:t></w:r>
        </w:p><w:p><w:r><w:t>4</w:t></w:r></w:p>
    </w:body></w:document>"#;
    assert_eq!(
        lo_paragraphs(styled, styles).unwrap(),
        [
            ("1𝄞&3".to_owned(), vec![false, true, true, false]),
            ("4".to_owned(), vec![true]),
        ]
    );
    let cyclic = styles.replace(r#"w:basedOn w:val="Char""#, r#"w:basedOn w:val="Derived""#);
    assert_eq!(
        lo_paragraphs(styled, &cyclic).unwrap_err(),
        "cyclic basedOn chain at style \"Derived\""
    );

    // Writer can retain hidden text in XML while omitting it from rendering.
    let hidden_run = |props: &str| {
        format!(
            "<w:document><w:body><w:p><w:r><w:rPr>{props}</w:rPr><w:t>x</w:t></w:r></w:p></w:body></w:document>"
        )
    };
    for (tag, other) in [("w:vanish", "w:webHidden"), ("w:webHidden", "w:vanish")] {
        let hidden = format!("hidden text in run (<{tag}>)");
        let direct = hidden_run(&format!("<w:b/><{tag}/>"));
        assert_eq!(lo_paragraphs(&direct, styles).unwrap_err(), hidden);
        let invalid = hidden_run(&format!(r#"<{tag} w:val="maybe"/>"#));
        assert_eq!(
            lo_paragraphs(&invalid, styles).unwrap_err(),
            format!("invalid {tag} value \"maybe\"")
        );

        let inherited = styles.replace(
            r#"<w:style w:styleId="Char"><w:rPr><w:b/>"#,
            &format!(r#"<w:style w:styleId="Char"><w:rPr><w:b/><{tag}/>"#),
        );
        let char_style = r#"<w:rStyle w:val="Derived"/>"#;
        assert_eq!(
            lo_paragraphs(&hidden_run(char_style), &inherited).unwrap_err(),
            hidden
        );
        let other_off = hidden_run(&format!(r#"{char_style}<{other} w:val="false"/>"#));
        assert_eq!(lo_paragraphs(&other_off, &inherited).unwrap_err(), hidden);
        let visible = hidden_run(&format!(r#"{char_style}<{tag} w:val="false"/>"#));
        assert_eq!(
            lo_paragraphs(&visible, &inherited).unwrap(),
            [("x".to_owned(), vec![true])]
        );
    }

    let first = format!("{PREFIX}{BOLD}{SUFFIX}");
    let body = format!("{first}\n{PLAIN}");
    let mut view = DocumentView::from_document(Document::from_text(&body), "interop".into());
    view.nav("caret.docStart", false).unwrap();
    view.set_paragraph_selection_bytes(PREFIX.len(), PREFIX.len() + BOLD.len());
    view.toggle_bold().unwrap();
    assert_eq!(view.body_text(), body, "body before save");

    let Some((document_xml, styles_xml, diagnostics)) =
        lo_convert_wordcraft_docx(&mut view, "libreoffice-external-consumer")
    else {
        return;
    };
    let paragraphs = lo_paragraphs(&document_xml, &styles_xml)
        .unwrap_or_else(|err| panic!("parse LibreOffice output: {err}\n{diagnostics}"));
    assert_eq!(paragraphs.len(), 2, "paragraph count\n{diagnostics}");

    let expected_mixed: Vec<bool> = [(PREFIX, false), (BOLD, true), (SUFFIX, false)]
        .into_iter()
        .flat_map(|(text, bold)| std::iter::repeat_n(bold, text.chars().count()))
        .collect();
    let expected_plain = vec![false; PLAIN.chars().count()];
    for (idx, ((text, bold), (expected_text, expected_bold))) in paragraphs
        .iter()
        .zip([(first.as_str(), expected_mixed), (PLAIN, expected_plain)])
        .enumerate()
    {
        assert_eq!(text, expected_text, "paragraph {idx} text\n{diagnostics}");
        let chars = text.chars().count();
        assert!(
            text.len() > chars,
            "paragraph {idx} must be multibyte\n{diagnostics}"
        );
        // LibreOffice can split/merge runs at script boundaries; compare
        // character coverage, including the spaces on either side of a split.
        assert_eq!(
            bold.len(),
            chars,
            "paragraph {idx} run coverage\n{diagnostics}"
        );
        assert_eq!(
            bold, &expected_bold,
            "paragraph {idx} bold map\n{diagnostics}"
        );
    }
}

// Batch 576: Writer must keep Heading1 typography inherited while preserving
// the direct bold override on one multibyte character.
#[test]
fn acceptance_libreoffice_consumes_wordcraft_heading1_inherited_formatting() {
    const PREFIX: &str = "Café heading: ";
    const BOLD: &str = "ß";
    const SUFFIX: &str = "-proof.";
    const PLAIN: &str = "Plain control ß stays plain.";
    const HEADING_COLOR: &str = "0F4761";

    lo_guard_heading_oracle(); // Run even when LibreOffice is unavailable.

    let first = format!("{PREFIX}{BOLD}{SUFFIX}");
    let body = format!("{first}\n{PLAIN}");
    let mut view = DocumentView::from_document(Document::from_text(&body), "interop".into());
    view.nav("caret.docStart", false).unwrap();
    view.set_para_style(ParaStyle::Heading1).unwrap();
    assert_eq!(view.para_style(), ParaStyle::Heading1);
    view.set_paragraph_selection_bytes(PREFIX.len(), PREFIX.len() + BOLD.len());
    view.toggle_bold().unwrap();
    assert_eq!(view.body_text(), body, "body before save");

    let Some((document_xml, styles_xml, diagnostics)) =
        lo_convert_wordcraft_docx(&mut view, "libreoffice-heading-inherited")
    else {
        return;
    };
    let scanned = lo_scan_document(&document_xml, &styles_xml)
        .unwrap_or_else(|err| panic!("parse LibreOffice output: {err}\n{diagnostics}"));
    let [heading, plain] = scanned.paragraphs.as_slice() else {
        panic!(
            "expected two paragraphs, got {}\n{diagnostics}",
            scanned.paragraphs.len()
        );
    };
    for (para, style, text) in [
        (heading, "Heading1", first.as_str()),
        (plain, "Normal", PLAIN),
    ] {
        assert_eq!(para.style, Some(style), "paragraph style\n{diagnostics}");
        assert_eq!(para.text, text, "{style} text\n{diagnostics}");
        assert_eq!(
            para.chars.len(),
            text.chars().count(),
            "{style} run coverage\n{diagnostics}"
        );
        assert_eq!(
            para.direct_bold.len(),
            para.chars.len(),
            "{style} direct bold coverage\n{diagnostics}"
        );
    }

    let style = scanned
        .styles
        .get("Heading1")
        .unwrap_or_else(|| panic!("missing Heading1 definition\n{diagnostics}"));
    assert!(
        style
            .name
            .is_some_and(|name| name.eq_ignore_ascii_case("heading 1")),
        "Heading1 name: {:?}\n{diagnostics}",
        style.name
    );
    assert_eq!(
        style.based_on,
        Some("Normal"),
        "Heading1 base\n{diagnostics}"
    );
    assert_eq!(
        style.outline_level,
        Some(0),
        "Heading1 outline level\n{diagnostics}"
    );
    assert_eq!(
        style.props.size,
        Some(40),
        "Heading1 style size\n{diagnostics}"
    );
    assert_eq!(
        style.props.font,
        Some("Inter"),
        "Heading1 style font\n{diagnostics}"
    );
    assert!(
        style
            .props
            .color
            .is_some_and(|color| color.eq_ignore_ascii_case(HEADING_COLOR)),
        "Heading1 style color: {:?}\n{diagnostics}",
        style.props.color
    );
    assert!(
        !heading.has_run_typography,
        "Heading1 typography must not be flattened into runs\n{diagnostics}"
    );

    let bold_start = PREFIX.chars().count();
    let bold_range = bold_start..bold_start + BOLD.chars().count();
    for (idx, (props, &direct_bold)) in heading.chars.iter().zip(&heading.direct_bold).enumerate() {
        let is_bold = bold_range.contains(&idx);
        assert_eq!(
            (props.size, props.font, props.bold.unwrap_or(false)),
            (Some(40), Some("Inter"), is_bold),
            "Heading1 size/font/bold at character {idx}\n{diagnostics}"
        );
        assert_eq!(
            direct_bold,
            is_bold.then_some(true),
            "Heading1 direct bold at character {idx}\n{diagnostics}"
        );
        assert!(
            props
                .color
                .is_some_and(|color| color.eq_ignore_ascii_case(HEADING_COLOR)),
            "Heading1 color at character {idx}: {:?}\n{diagnostics}",
            props.color
        );
    }
    for (idx, (props, &direct_bold)) in plain.chars.iter().zip(&plain.direct_bold).enumerate() {
        // Writer 24.2 explicitly emits automatic color on Normal.
        assert_eq!(
            (props.size, props.color, props.bold.unwrap_or(false)),
            (Some(24), Some("auto"), false),
            "Normal size/color/bold at character {idx}\n{diagnostics}"
        );
        assert_eq!(
            direct_bold, None,
            "Normal direct bold at character {idx}\n{diagnostics}"
        );
    }
}

#[test]
fn acceptance_libreoffice_preserves_explicit_bold_off_in_heading1() {
    const PREFIX: &str = "Café heading: ";
    const CLEARED: &str = "ß";
    const SUFFIX: &str = "-proof.";
    const PLAIN: &str = "Plain control ß stays plain.";

    lo_guard_heading_oracle(); // Run even when LibreOffice is unavailable.

    let first = format!("{PREFIX}{CLEARED}{SUFFIX}");
    let body = format!("{first}\n{PLAIN}");
    let mut view = DocumentView::from_document(Document::from_text(&body), "interop".into());
    // Unlike default Heading1, the Basic style set gives Heading1 its own bold.
    view.apply_style_set("basic").unwrap();
    view.nav("caret.docStart", false).unwrap();
    view.set_para_style(ParaStyle::Heading1).unwrap();
    view.set_paragraph_selection_bytes(PREFIX.len(), PREFIX.len() + CLEARED.len());
    view.toggle_bold().unwrap();
    assert_eq!(view.body_text(), body, "body before save");

    let Some((document_xml, styles_xml, diagnostics)) =
        lo_convert_wordcraft_docx(&mut view, "libreoffice-heading-bold-off")
    else {
        return;
    };
    let scanned = lo_scan_document(&document_xml, &styles_xml)
        .unwrap_or_else(|err| panic!("parse LibreOffice output: {err}\n{diagnostics}"));
    let [heading, plain] = scanned.paragraphs.as_slice() else {
        panic!(
            "expected two paragraphs, got {}\n{diagnostics}",
            scanned.paragraphs.len()
        );
    };
    for (para, style, text) in [
        (heading, "Heading1", first.as_str()),
        (plain, "Normal", PLAIN),
    ] {
        assert_eq!(para.style, Some(style), "paragraph style\n{diagnostics}");
        assert_eq!(para.text, text, "{style} text\n{diagnostics}");
        assert_eq!(
            para.chars.len(),
            text.chars().count(),
            "{style} run coverage\n{diagnostics}"
        );
        assert_eq!(
            para.direct_bold.len(),
            para.chars.len(),
            "{style} direct bold coverage\n{diagnostics}"
        );
    }
    let style = scanned
        .styles
        .get("Heading1")
        .unwrap_or_else(|| panic!("missing Heading1 definition\n{diagnostics}"));
    assert_eq!(
        (style.based_on, style.outline_level, style.props.bold),
        (Some("Normal"), Some(0), Some(true)),
        "Heading1 base, outline and own bold\n{diagnostics}"
    );
    assert!(
        !heading.has_char_style,
        "Heading1 bold must not come from a character style\n{diagnostics}"
    );

    // Writer 24.2 re-exports the override as <w:b w:val="false"/>;
    // the neighbouring runs still have no direct w:b.
    let cleared_idx = PREFIX.chars().count();
    for (idx, (props, &direct_bold)) in heading.chars.iter().zip(&heading.direct_bold).enumerate() {
        let cleared = idx == cleared_idx;
        assert_eq!(
            (props.bold, direct_bold),
            (Some(!cleared), cleared.then_some(false)),
            "Heading1 resolved/direct bold at character {idx}\n{diagnostics}"
        );
    }
    for (idx, (props, &direct_bold)) in plain.chars.iter().zip(&plain.direct_bold).enumerate() {
        assert_eq!(
            (props.bold.unwrap_or(false), direct_bold),
            (false, None),
            "Normal resolved/direct bold at character {idx}\n{diagnostics}"
        );
    }
}

fn lo_guard_heading_oracle() {
    let styled_run = |props: &str| {
        format!(
            r#"<w:document><w:body><w:p><w:pPr><w:pStyle w:val="Derived"/></w:pPr>
            <w:r><w:rPr>{props}</w:rPr><w:t>x</w:t></w:r></w:p></w:body></w:document>"#
        )
    };
    let direct_bold = styled_run("<w:b/>");
    for tag in ["w:vanish", "w:webHidden"] {
        let hidden = format!("hidden text in run (<{tag}>)");
        let para_hidden = format!(
            r#"<w:styles><w:style w:styleId="Base"><w:rPr><{tag}/></w:rPr></w:style>
            <w:style w:styleId="Derived"><w:basedOn w:val="Base"/></w:style></w:styles>"#
        );
        assert_eq!(
            lo_paragraphs(&direct_bold, &para_hidden).unwrap_err(),
            hidden
        );
        let defaults_hidden = format!(
            r#"<w:styles><w:docDefaults><w:rPrDefault><w:rPr><{tag}/></w:rPr></w:rPrDefault></w:docDefaults>
            <w:style w:styleId="Derived"/></w:styles>"#
        );
        assert_eq!(
            lo_paragraphs(&direct_bold, &defaults_hidden).unwrap_err(),
            hidden
        );
        let visible = styled_run(&format!(r#"<w:b/><{tag} w:val="false"/>"#));
        assert_eq!(
            lo_paragraphs(&visible, &para_hidden).unwrap(),
            [("x".to_owned(), vec![true])]
        );
    }

    // Each field sees competing values at all four levels. Explicit bold and
    // visibility on run c must not stop typography from resolving through Base.
    let styles = r#"<w:styles>
        <w:docDefaults><w:rPrDefault><w:rPr>
            <w:sz w:val="20"/><w:color w:val="111111"/><w:rFonts w:ascii="Default"/>
        </w:rPr></w:rPrDefault></w:docDefaults>
        <w:style w:styleId="Base"><w:rPr>
            <w:b/><w:sz w:val="30"/><w:color w:val="222222"/><w:rFonts w:ascii="Para"/>
        </w:rPr></w:style>
        <w:style w:styleId="Derived"><w:basedOn w:val="Base"/></w:style>
        <w:style w:styleId="Char"><w:rPr>
            <w:sz w:val="40"/><w:color w:val="333333"/><w:rFonts w:ascii="Char"/>
        </w:rPr></w:style>
        <w:style w:styleId="ColorOnly"><w:rPr><w:color w:val="555555"/></w:rPr></w:style>
        <w:style w:type="character" w:styleId="Strong"><w:rPr><w:b/></w:rPr></w:style>
    </w:styles>"#;
    let document = r#"<w:document><w:body>
        <w:p><w:pPr><w:pStyle w:val="Derived"/></w:pPr>
            <w:r><w:rPr><w:rStyle w:val="Char"/>
                <w:sz w:val="50"/><w:color w:val="444444"/><w:rFonts w:ascii="Direct"/>
            </w:rPr><w:t>a</w:t></w:r>
            <w:r><w:rPr><w:rStyle w:val="Char"/><w:b/></w:rPr><w:t>b</w:t></w:r>
            <w:r><w:rPr><w:b w:val="0"/><w:vanish w:val="0"/><w:webHidden w:val="0"/></w:rPr><w:t>c</w:t></w:r>
            <w:r><w:rPr><w:rStyle w:val="ColorOnly"/><w:sz w:val="60"/></w:rPr><w:t>d</w:t></w:r>
        </w:p><w:p>
            <w:r><w:rPr><w:b/></w:rPr><w:t>e</w:t></w:r>
            <w:r><w:rPr><w:b/></w:rPr><w:t/></w:r>
            <w:r><w:rPr><w:rStyle w:val="Strong"/></w:rPr><w:t>f</w:t></w:r>
            <w:r><w:t>g</w:t></w:r>
        </w:p>
    </w:body></w:document>"#;
    let scanned = lo_scan_document(document, styles).unwrap();
    assert!(scanned.paragraphs[0].has_run_typography);
    assert!(!scanned.paragraphs[1].has_run_typography);
    assert!(
        scanned.paragraphs[1].has_char_style,
        "Strong is a run style"
    );
    assert_eq!(
        scanned.paragraphs[0].direct_bold,
        [None, Some(true), Some(false), None],
        "paragraph-style bold is not direct; direct bold-off is explicit"
    );
    assert_eq!(
        scanned.paragraphs[1].direct_bold,
        [Some(true), None, None],
        "direct bold excludes empty runs and character-style bold"
    );
    let actual: Vec<_> = scanned
        .paragraphs
        .iter()
        .flat_map(|para| &para.chars)
        .map(|props| (props.size, props.color, props.font, props.bold))
        .collect();
    assert_eq!(
        actual,
        [
            (Some(50), Some("444444"), Some("Direct"), Some(true)),
            (Some(40), Some("333333"), Some("Char"), Some(true)),
            (Some(30), Some("222222"), Some("Para"), Some(false)),
            (Some(60), Some("555555"), Some("Para"), Some(true)),
            (Some(20), Some("111111"), Some("Default"), Some(true)),
            (Some(20), Some("111111"), Some("Default"), Some(true)),
            (Some(20), Some("111111"), Some("Default"), None),
        ]
    );
    let invalid = styled_run(r#"<w:sz w:val="oops"/>"#);
    assert_eq!(
        lo_paragraphs(&invalid, styles).unwrap_err(),
        "invalid w:sz value \"oops\""
    );
}

fn lo_convert_wordcraft_docx(
    view: &mut DocumentView,
    dir_name: &str,
) -> Option<(String, String, String)> {
    use std::fmt::Write as _;
    use std::fs;
    use std::process::{Command, Stdio};
    use std::time::{Duration, Instant};

    const ZIP_MAGIC: &[u8] = b"PK\x03\x04";

    let dir = temp_dir(dir_name);
    // Writer can misresolve a relative --outdir; pass absolute paths.
    let work_dir = std::path::absolute(dir.as_ref()).unwrap();
    let source = work_dir.join("wordcraft-generated.docx");
    view.save_to(&source).unwrap();
    let original = fs::read(&source).unwrap();
    assert!(
        original.starts_with(ZIP_MAGIC),
        "Wordcraft DOCX has ZIP magic"
    );
    assert!(!view.dirty(), "save-as leaves the document clean");

    // Build a local file URI; the enclosing temp path can contain spaces,
    // non-ASCII characters or URI delimiters supplied by the environment.
    let profile = work_dir.join("lo-profile");
    let profile = profile
        .to_str()
        .expect("LibreOffice profile path must be UTF-8");
    #[cfg(windows)]
    let profile = format!("/{}", profile.replace('\\', "/"));
    assert!(
        profile.starts_with('/') && !profile.starts_with("//"),
        "expected an absolute local profile path, got {profile:?}"
    );
    let mut profile_arg = String::from("-env:UserInstallation=file://");
    for byte in profile.bytes() {
        if byte.is_ascii_alphanumeric() || b"/-._~:".contains(&byte) {
            profile_arg.push(char::from(byte));
        } else {
            write!(profile_arg, "%{byte:02X}").unwrap();
        }
    }

    let out_dir = work_dir.join("lo-out");
    fs::create_dir(&out_dir).unwrap();
    let stdout = work_dir.join("soffice.stdout");
    let stderr = work_dir.join("soffice.stderr");
    let logs = || {
        let read = |path| {
            fs::read(path).map_or_else(
                |err| format!("<could not read log: {err}>"),
                |bytes| String::from_utf8_lossy(&bytes).into_owned(),
            )
        };
        format!(
            "soffice stdout:\n{}\nsoffice stderr:\n{}",
            read(&stdout),
            read(&stderr)
        )
    };
    let soffice = std::env::var_os("WC_SOFFICE").unwrap_or_else(|| "soffice".into());
    let mut command = Command::new(&soffice);
    // HTML drops spaces at LibreOffice font-span boundaries. DOCX re-export
    // preserves them and allows exact text checks without the Wordcraft reader.
    command
        .arg(profile_arg)
        .args([
            "--headless",
            "--norestore",
            "--convert-to",
            "docx:MS Word 2007 XML",
            "--outdir",
        ])
        .arg(&out_dir)
        .arg(&source)
        .stdin(Stdio::null())
        // Files let the child log without filling pipes while we poll or wait
        // for pipe EOF from descendants after a timeout.
        .stdout(fs::File::create(&stdout).unwrap())
        .stderr(fs::File::create(&stderr).unwrap());
    #[cfg(unix)]
    {
        use std::os::unix::process::CommandExt as _;
        command.process_group(0);
    }
    let mut child = match command.spawn() {
        Ok(child) => child,
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => {
            // Local development may lack LibreOffice; the CI leg must run.
            assert!(
                !matches!(std::env::var("WC_REQUIRE_LIBREOFFICE").as_deref(), Ok("1")),
                "WC_REQUIRE_LIBREOFFICE=1 but could not launch {soffice:?}: {err}\n{}",
                logs()
            );
            eprintln!("Skipping LibreOffice external consumer: {soffice:?} not found ({err})");
            return None;
        }
        Err(err) => panic!("spawn {soffice:?}: {err}\n{}", logs()),
    };
    let deadline = Instant::now() + Duration::from_secs(120);
    let status = loop {
        let err = match child.try_wait() {
            Ok(Some(status)) => break status,
            Ok(None) if Instant::now() < deadline => {
                std::thread::sleep(Duration::from_millis(50));
                continue;
            }
            Ok(None) => "LibreOffice conversion timed out after 120s".to_owned(),
            Err(err) => format!("poll LibreOffice conversion: {err}"),
        };
        #[cfg(unix)]
        // SAFETY: the unreaped child was spawned in its own process group.
        // Kill the group so the soffice.bin worker is stopped too.
        unsafe {
            libc::kill(-(child.id() as libc::pid_t), libc::SIGKILL);
        }
        let _ = child.kill();
        let _ = child.wait();
        panic!("{err}\n{}", logs());
    };
    let diagnostics = logs();
    assert!(
        status.success(),
        "LibreOffice conversion exited with {status}\n{diagnostics}"
    );

    let converted = out_dir.join("wordcraft-generated.docx");
    let bytes = fs::read(&converted).unwrap_or_else(|err| {
        panic!("read LibreOffice output {converted:?}: {err}\n{diagnostics}")
    });
    assert!(
        !bytes.is_empty(),
        "LibreOffice output is empty\n{diagnostics}"
    );
    assert!(
        bytes.starts_with(ZIP_MAGIC),
        "LibreOffice output lacks ZIP magic\n{diagnostics}"
    );
    assert!(
        bytes != original,
        "LibreOffice output is identical to input\n{diagnostics}"
    );
    assert!(
        fs::read(&source).unwrap_or_else(|err| panic!("reread input: {err}\n{diagnostics}"))
            == original,
        "LibreOffice changed the original DOCX\n{diagnostics}"
    );

    // Python only unpacks these small, fixed parts; the test scans the XML.
    let extract = Command::new("python3")
        .args([
            "-c",
            r#"
import sys
from pathlib import Path
from zipfile import ZipFile
with ZipFile(sys.argv[1]) as docx:
    for name in ('word/document.xml', 'word/styles.xml', 'docProps/app.xml'):
        entry = docx.getinfo(name)
        if entry.file_size > 1024 * 1024:
            raise ValueError(f'unexpectedly large DOCX part: {name}')
        (Path(sys.argv[2]) / Path(name).name).write_bytes(docx.read(entry))
"#,
        ])
        .arg(&converted)
        .arg(&work_dir)
        .output()
        .unwrap_or_else(|err| {
            panic!("launch python3 to extract LibreOffice output: {err}\n{diagnostics}")
        });
    assert!(
        extract.status.success(),
        "extract LibreOffice output ({}): {}\n{diagnostics}",
        extract.status,
        String::from_utf8_lossy(&extract.stderr)
    );
    let part = |name| {
        fs::read_to_string(work_dir.join(name))
            .unwrap_or_else(|err| panic!("read extracted {name}: {err}\n{diagnostics}"))
    };
    assert!(
        part("app.xml").contains("LibreOffice"),
        "output is not marked LibreOffice\n{diagnostics}"
    );
    Some((part("document.xml"), part("styles.xml"), diagnostics))
}

// Bounded scanner for the w:-prefixed XML that Writer emits for these fixtures.
// It scans immediate children, assumes escaped markup and no same-name nesting
// within a scanned element, and is deliberately not a general XML parser.
struct LoElement<'a> {
    name: &'a str,
    attrs: &'a str,
    content: &'a str,
}

impl<'a> LoElement<'a> {
    fn attr(&self, key: &str) -> Result<Option<&'a str>, String> {
        let mut attrs = self.attrs.trim_start();
        while !attrs.is_empty() {
            let bad_attr = || format!("invalid attribute in <{}>: {attrs:?}", self.name);
            let (name, value) = attrs.split_once('=').ok_or_else(bad_attr)?;
            let value = value.trim_start();
            let quote = value.chars().next().filter(|&c| matches!(c, '\'' | '"'));
            let quote = quote.ok_or_else(bad_attr)?;
            let (value, rest) = value[1..].split_once(quote).ok_or_else(bad_attr)?;
            if name.trim_end() == key {
                return Ok(Some(value));
            }
            attrs = rest.trim_start();
        }
        Ok(None)
    }

    fn val(&self) -> Result<&'a str, String> {
        self.attr("w:val")?
            .ok_or_else(|| format!("<{}> missing w:val", self.name))
    }

    fn child(&self, name: &str) -> Result<Option<LoElement<'a>>, String> {
        let mut content = self.content;
        lo_find_child(&mut content, name)
    }
}

fn lo_child_val<'a>(element: &LoElement<'a>, name: &str) -> Result<Option<&'a str>, String> {
    element.child(name)?.map(|node| node.val()).transpose()
}

fn lo_next_child<'a>(xml: &mut &'a str) -> Result<Option<LoElement<'a>>, String> {
    let rest = xml.trim_start();
    if rest.is_empty() {
        return Ok(None);
    }
    let (head, tail) = rest
        .strip_prefix('<')
        .and_then(|rest| rest.split_once('>'))
        .ok_or_else(|| "expected an XML opening tag".to_owned())?;
    let head = head.trim_end();
    let self_closing = head.ends_with('/');
    let tag = head.strip_suffix('/').unwrap_or(head).trim_end();
    let (name, attrs) = tag
        .split_once(|c: char| c.is_ascii_whitespace())
        .unwrap_or((tag, ""));
    if name.is_empty() || name.starts_with(['/', '!', '?']) {
        return Err(format!("expected an opening element, got <{head}>"));
    }
    let (content, remaining) = if self_closing {
        ("", tail)
    } else {
        let closing = format!("</{name}>");
        tail.split_once(closing.as_str())
            .ok_or_else(|| format!("missing closing tag for <{name}>"))?
    };
    *xml = remaining;
    Ok(Some(LoElement {
        name,
        attrs,
        content,
    }))
}

fn lo_find_child<'a>(xml: &mut &'a str, name: &str) -> Result<Option<LoElement<'a>>, String> {
    while let Some(element) = lo_next_child(xml)? {
        if element.name == name {
            return Ok(Some(element));
        }
    }
    Ok(None)
}

fn lo_root<'a>(xml: &'a str, name: &str) -> Result<LoElement<'a>, String> {
    let mut xml = xml.trim_start_matches('\u{feff}').trim_start();
    if let Some(declaration) = xml.strip_prefix("<?xml") {
        (_, xml) = declaration
            .split_once("?>")
            .ok_or_else(|| "unterminated XML declaration".to_owned())?;
    }
    match lo_next_child(&mut xml)? {
        Some(root) if root.name == name && xml.trim().is_empty() => Ok(root),
        _ => Err(format!("expected a single <{name}> root")),
    }
}

fn lo_append_text(dest: &mut String, mut text: &str) -> Result<(), String> {
    if text.contains('<') {
        return Err("unexpected markup inside <w:t>".to_owned());
    }
    while let Some((plain, entity)) = text.split_once('&') {
        dest.push_str(plain);
        let (entity, rest) = entity
            .split_once(';')
            .ok_or_else(|| "unterminated XML entity in <w:t>".to_owned())?;
        dest.push(match entity {
            "amp" => '&',
            "lt" => '<',
            "gt" => '>',
            "quot" => '"',
            "apos" => '\'',
            _ => {
                let code = if let Some(hex) = entity.strip_prefix("#x") {
                    u32::from_str_radix(hex, 16).ok()
                } else {
                    entity.strip_prefix('#').and_then(|n| n.parse().ok())
                };
                code.and_then(char::from_u32)
                    .ok_or_else(|| format!("invalid XML entity &{entity}; in <w:t>"))?
            }
        });
        text = rest;
    }
    dest.push_str(text);
    Ok(())
}

fn lo_on_off(rpr: &LoElement<'_>, tag: &str) -> Result<Option<bool>, String> {
    let Some(toggle) = rpr.child(tag)? else {
        return Ok(None);
    };
    match toggle.attr("w:val")? {
        None | Some("true" | "1" | "on" | "yes") => Ok(Some(true)),
        Some("false" | "0" | "off" | "no") => Ok(Some(false)),
        Some(value) => Err(format!("invalid {tag} value {value:?}")),
    }
}

fn lo_child_u32(element: &LoElement<'_>, tag: &str) -> Result<Option<u32>, String> {
    lo_child_val(element, tag)?
        .map(|value| {
            value
                .parse()
                .map_err(|_| format!("invalid {tag} value {value:?}"))
        })
        .transpose()
}

#[derive(Clone, Copy, Debug, Default)]
struct LoRunProps<'a> {
    bold: Option<bool>,
    // Independent toggles: explicitly clearing one must not mask the other.
    vanish: Option<bool>,
    web_hidden: Option<bool>,
    size: Option<u32>, // half-points
    color: Option<&'a str>,
    font: Option<&'a str>, // w:ascii
}

impl<'a> LoRunProps<'a> {
    fn parse(rpr: &LoElement<'a>) -> Result<Self, String> {
        let font = match rpr.child("w:rFonts")? {
            Some(fonts) => fonts.attr("w:ascii")?,
            None => None,
        };
        Ok(Self {
            bold: lo_on_off(rpr, "w:b")?,
            vanish: lo_on_off(rpr, "w:vanish")?,
            web_hidden: lo_on_off(rpr, "w:webHidden")?,
            size: lo_child_u32(rpr, "w:sz")?,
            color: lo_child_val(rpr, "w:color")?,
            font,
        })
    }

    fn with_fallback(self, other: Self) -> Self {
        Self {
            bold: self.bold.or(other.bold),
            vanish: self.vanish.or(other.vanish),
            web_hidden: self.web_hidden.or(other.web_hidden),
            size: self.size.or(other.size),
            color: self.color.or(other.color),
            font: self.font.or(other.font),
        }
    }

    fn hidden_tag(self) -> Option<&'static str> {
        if self.vanish == Some(true) {
            Some("w:vanish")
        } else if self.web_hidden == Some(true) {
            Some("w:webHidden")
        } else {
            None
        }
    }
}

#[derive(Debug)]
struct LoStyle<'a> {
    name: Option<&'a str>,
    based_on: Option<&'a str>,
    outline_level: Option<u32>,
    props: LoRunProps<'a>,
}

fn lo_style_fallback<'a>(
    styles: &HashMap<&'a str, LoStyle<'a>>,
    mut id: Option<&'a str>,
    mut props: LoRunProps<'a>,
) -> Result<LoRunProps<'a>, String> {
    let mut seen = HashSet::new();
    // Traverse the full chain: each property has its own fallback, and a
    // resolved value must not hide a bad style reference.
    while let Some(key) = id {
        if !seen.insert(key) {
            return Err(format!("cyclic basedOn chain at style {key:?}"));
        }
        let style = styles
            .get(key)
            .ok_or_else(|| format!("unknown style {key:?}"))?;
        props = props.with_fallback(style.props);
        id = style.based_on;
    }
    Ok(props)
}

type LoParagraph = (String, Vec<bool>);

#[derive(Debug)]
struct LoParagraphDetail<'a> {
    style: Option<&'a str>,
    text: String,
    chars: Vec<LoRunProps<'a>>,
    // Parallel to chars; None means the run's own rPr has no w:b.
    direct_bold: Vec<Option<bool>>,
    has_char_style: bool,
    // Set before paragraph-style/default fallback, so an equal run-level
    // value can't masquerade as inheritance from the heading style.
    has_run_typography: bool,
}

#[derive(Debug)]
struct LoDocument<'a> {
    paragraphs: Vec<LoParagraphDetail<'a>>,
    styles: HashMap<&'a str, LoStyle<'a>>,
}

fn lo_paragraphs(document: &str, styles_xml: &str) -> Result<Vec<LoParagraph>, String> {
    Ok(lo_scan_document(document, styles_xml)?
        .paragraphs
        .into_iter()
        .map(|para| {
            let bold = para
                .chars
                .into_iter()
                .map(|props| props.bold.unwrap_or(false))
                .collect();
            (para.text, bold)
        })
        .collect())
}

fn lo_scan_document<'a>(document: &'a str, styles_xml: &'a str) -> Result<LoDocument<'a>, String> {
    let doc = lo_root(document, "w:document")?;
    let styles_root = lo_root(styles_xml, "w:styles")?;
    let mut defaults = LoRunProps::default();
    let mut styles = HashMap::new();
    let mut entries = styles_root.content;
    while let Some(entry) = lo_next_child(&mut entries)? {
        match entry.name {
            "w:docDefaults" => {
                if let Some(default) = entry.child("w:rPrDefault")?
                    && let Some(rpr) = default.child("w:rPr")?
                {
                    defaults = LoRunProps::parse(&rpr)?;
                }
            }
            "w:style" => {
                let id = entry.attr("w:styleId")?.ok_or("style missing w:styleId")?;
                let name = lo_child_val(&entry, "w:name")?;
                let based_on = lo_child_val(&entry, "w:basedOn")?;
                // Bounded Writer-layout heuristic: its style-level rPr comes
                // after pPr when present (not the paragraph mark rPr in pPr),
                // or is the first rPr when pPr is absent.
                let mut props = entry.content;
                let outline_level = if let Some(ppr) = lo_find_child(&mut props, "w:pPr")? {
                    lo_child_u32(&ppr, "w:outlineLvl")?
                } else {
                    props = entry.content;
                    None
                };
                let props = match lo_find_child(&mut props, "w:rPr")? {
                    Some(rpr) => LoRunProps::parse(&rpr)?,
                    None => LoRunProps::default(),
                };
                let style = LoStyle {
                    name,
                    based_on,
                    outline_level,
                    props,
                };
                if styles.insert(id, style).is_some() {
                    return Err(format!("duplicate style {id:?}"));
                }
            }
            _ => {}
        }
    }

    let mut body = doc.child("w:body")?.ok_or("missing <w:body>")?.content;
    let mut paragraphs = Vec::new();
    while let Some(para) = lo_next_child(&mut body)? {
        if para.name == "w:sectPr" && body.trim().is_empty() {
            break;
        }
        if para.name != "w:p" {
            return Err(format!("unexpected <{}> in body", para.name));
        }
        let mut runs = para.content;
        let mut para_style = None;
        let mut text = String::new();
        let mut chars = Vec::new();
        let mut direct_bold = Vec::new();
        let mut has_char_style = false;
        let mut has_run_typography = false;
        while let Some(run) = lo_next_child(&mut runs)? {
            if run.name == "w:pPr" {
                para_style = lo_child_val(&run, "w:pStyle")?;
                continue;
            }
            if run.name != "w:r" {
                return Err(format!("unexpected <{}> in paragraph", run.name));
            }
            let mut direct = LoRunProps::default();
            let mut char_style = None;
            let mut children = run.content;
            let start = text.len();
            while let Some(part) = lo_next_child(&mut children)? {
                match part.name {
                    "w:rPr" => {
                        direct = LoRunProps::parse(&part)?;
                        char_style = lo_child_val(&part, "w:rStyle")?;
                    }
                    "w:t" => lo_append_text(&mut text, part.content)?,
                    // Includes tabs, line breaks, and field instructions:
                    // these aren't text runs in this two-paragraph document.
                    name => return Err(format!("unexpected <{name}> in run")),
                }
            }
            let run_direct_bold = direct.bold;
            let props = lo_style_fallback(&styles, char_style, direct)?;
            has_run_typography |=
                props.size.is_some() || props.color.is_some() || props.font.is_some();
            let props = lo_style_fallback(&styles, para_style, props)?.with_fallback(defaults);
            // Reject even empty hidden runs: these fixtures have no reason
            // to carry any hidden content, and text in XML need not be visible.
            if let Some(tag) = props.hidden_tag() {
                return Err(format!("hidden text in run (<{tag}>)"));
            }
            let char_count = text[start..].chars().count();
            has_char_style |= char_count != 0 && char_style.is_some();
            chars.extend(std::iter::repeat_n(props, char_count));
            direct_bold.extend(std::iter::repeat_n(run_direct_bold, char_count));
        }
        paragraphs.push(LoParagraphDetail {
            style: para_style,
            text,
            chars,
            direct_bold,
            has_char_style,
            has_run_typography,
        });
    }
    if paragraphs.is_empty() {
        return Err("no paragraphs in <w:body>".to_owned());
    }
    Ok(LoDocument { paragraphs, styles })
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
