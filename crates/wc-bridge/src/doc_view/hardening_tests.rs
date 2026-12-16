//! Batch 16 hardening tests: malformed-input fuzzing,
//! property-style random edit sequences, and autosave /
//! recovery / large-document soaks.
//!
//! Everything here is deterministic (a seeded xorshift PRNG,
//! no new dependencies): a failure reproduces from its seed
//! and iteration number, which every assertion message
//! carries. The fuzz cases assert the only contract a
//! malformed file has — open either succeeds with a usable
//! document or fails with an error, never a panic, hang, or
//! a half-built view. The property cases assert the undo
//! invariant over random edit sequences: undo-all returns
//! the exact starting document, redo-all returns the exact
//! edited document. The soaks assert autosave/recovery and
//! large documents survive many cycles with counters,
//! dirty state, and content intact.

use super::*;
use wordcraft_engine::doc::Document;

/// Deterministic PRNG (xorshift64*). Seeds are fixed per
/// test so CI failures reproduce locally from the seed and
/// iteration printed in the assertion message.
struct Rng(u64);

impl Rng {
    fn new(seed: u64) -> Self {
        // Zero is a fixed point for xorshift; never allow it.
        Self(seed | 1)
    }

    fn next_u64(&mut self) -> u64 {
        let mut x = self.0;
        x ^= x >> 12;
        x ^= x << 25;
        x ^= x >> 27;
        self.0 = x;
        x.wrapping_mul(0x2545_F491_4F6C_DD1D)
    }

    /// Uniform-ish value in `0..n` (`n` must be non-zero).
    fn below(&mut self, n: usize) -> usize {
        (self.next_u64() % n as u64) as usize
    }

    fn byte(&mut self) -> u8 {
        (self.next_u64() >> 32) as u8
    }
}

fn temp_dir(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("wc-hardening-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

/// Whole-document snapshot through the Markdown exporter:
/// captures text, paragraph structure, headings, lists, and
/// bold/italic — the state the undo invariant is about —
/// without depending on internal id counters a JSON dump
/// would expose (edits legitimately advance those).
fn snapshot(v: &DocumentView) -> String {
    let bytes = io::save_bytes("snapshot.md", &v.session.doc).expect("snapshot export");
    String::from_utf8(bytes).expect("markdown snapshot is UTF-8")
}

/// A document that opened from malformed input must still
/// be a usable document: layout exists, geometry and word
/// count answer, navigation and a round-trip export do not
/// panic. Errors from individual operations are acceptable
/// (a recovered oddity may refuse an edit); panics are not.
fn exercise_opened(v: &mut DocumentView, label: &str) {
    let pages = v.page_count();
    assert!(pages >= 1, "{label}: opened document has no pages");
    if pages <= 200 {
        assert!(v.scene(0).is_some(), "{label}: first page has no scene");
        assert!(
            v.scene(pages - 1).is_some(),
            "{label}: last page has no scene"
        );
    }
    let _ = v.word_count();
    let _ = v.paragraph_text();
    let _ = v.caret_rect();
    let _ = v.nav("caret.docEnd", false);
    let _ = v.paragraph_text();
    let _ = v.nav("caret.docStart", false);
    // Exporting whatever survived must not panic either;
    // a refusal is an honest outcome, a crash is not.
    let _ = io::save_bytes("round-trip.docx", &v.session.doc);
    let _ = io::save_bytes("round-trip.md", &v.session.doc);
}

/// Mutate `seed` bytes one of several ways: truncation,
/// single/multi byte flips, zeroed span, appended garbage,
/// chunk swap, or pure random bytes of similar length.
fn mutate(rng: &mut Rng, seed: &[u8]) -> Vec<u8> {
    let mut out = seed.to_vec();
    match rng.below(7) {
        0 => out.truncate(rng.below(seed.len() + 1)),
        1 => {
            for _ in 0..1 + rng.below(8) {
                let at = rng.below(out.len());
                out[at] ^= 1 << rng.below(8);
            }
        }
        2 => {
            let at = rng.below(out.len());
            let len = (1 + rng.below(64)).min(out.len() - at);
            out[at..at + len].fill(0);
        }
        3 => {
            for _ in 0..rng.below(128) {
                out.push(rng.byte());
            }
        }
        4 => {
            let a = rng.below(out.len());
            let b = rng.below(out.len());
            out.swap(a, b);
            let at = rng.below(out.len());
            out[at] = rng.byte();
        }
        5 => {
            // Delete a span outright (torn write / short read).
            let at = rng.below(out.len());
            let len = (1 + rng.below(256)).min(out.len() - at);
            out.drain(at..at + len).for_each(drop);
        }
        _ => {
            out = (0..rng.below(512)).map(|_| rng.byte()).collect();
        }
    }
    out
}

#[test]
fn fuzz_docx_malformed_never_panics() {
    let dir = temp_dir("fuzz-docx");
    // Seed: a real .docx written by the bridge itself.
    let seed_path = dir.join("seed.docx");
    let mut seed_view = DocumentView::from_session(
        Session::new(Document::from_text(
            "Hardening seed paragraph one.\nSecond paragraph with more words to compress.",
        )),
        "seed".into(),
    );
    seed_view.save_to(&seed_path).unwrap();
    let seed = std::fs::read(&seed_path).unwrap();
    assert!(seed.starts_with(b"PK\x03\x04"), "seed is a zip package");

    // Hand-picked malformed shapes first: empty, magic only,
    // text/XML/HTML/RTF renamed .docx, zip local header with
    // no central directory, and every truncation boundary
    // class (quarter / half / one byte short).
    let mut cases: Vec<Vec<u8>> = vec![
        Vec::new(),
        b"PK".to_vec(),
        b"PK\x03\x04".to_vec(),
        b"plain text renamed to docx\n".to_vec(),
        b"<w:document><w:body><w:p>".to_vec(),
        b"<html><body><p>unclosed".to_vec(),
        b"{\\rtf1 unclosed".to_vec(),
        vec![0u8; 1024],
        vec![0xFFu8; 1024],
    ];
    for cut in [1, 4, 30, seed.len() / 4, seed.len() / 2, seed.len() - 1] {
        cases.push(seed[..cut].to_vec());
    }

    let mut rng = Rng::new(0xD0C5_16);
    for _ in 0..160 {
        cases.push(mutate(&mut rng, &seed));
    }

    let path = dir.join("case.docx");
    let (mut opened, mut refused) = (0usize, 0usize);
    for (i, bytes) in cases.iter().enumerate() {
        std::fs::write(&path, bytes).unwrap();
        match DocumentView::open_path(&path) {
            Ok(mut v) => {
                opened += 1;
                exercise_opened(&mut v, &format!("docx fuzz case {i}"));
            }
            Err(e) => {
                refused += 1;
                assert!(!e.is_empty(), "docx fuzz case {i}: empty error");
            }
        }
    }
    // The corpus must actually exercise both outcomes, or
    // the test proves nothing about either path.
    assert!(opened > 0, "no mutated docx opened: corpus too hostile");
    assert!(refused > 0, "no mutated docx refused: corpus too tame");
    assert_eq!(opened + refused, cases.len(), "every case accounted for");
    std::fs::remove_dir_all(&dir).ok();
}

#[test]
fn fuzz_markdown_malformed_never_panics() {
    let dir = temp_dir("fuzz-md");
    let seed = "# Title\n\nHello **bold** and *italic* and [a link](https://example.invalid).\n\n\
                - one\n- two\n\n| Item | Qty |\n| --- | --- |\n| Paper | 12 |\n\n\
                ```rust\nfn main() {}\n```\n\n> quoted\n";
    // Hand-picked pathological Markdown: unclosed fences and
    // emphasis, deep nesting, giant markers, NULs, BOM,
    // invalid UTF-8, CRLF/CR mixes, table pipe storms, and
    // a single very long line.
    let mut cases: Vec<Vec<u8>> = vec![
        Vec::new(),
        b"\xEF\xBB\xBF# BOM title\n".to_vec(),
        b"#\r\n\r\nmixed\rline\nendings\r\n".to_vec(),
        b"```unclosed fence\ncode without end".to_vec(),
        b"**unclosed *emphasis [link]( and ![img](".to_vec(),
        b"[[[[[[[[deep]]]]]]]] brackets".to_vec(),
        format!("{} heading markers", "#".repeat(500)).into_bytes(),
        format!("{}deep quote", "> ".repeat(200)).into_bytes(),
        format!("{}deep list", "  ".repeat(200)).into_bytes(),
        b"|".repeat(2000),
        b"a\0b\0c\0\n\0".to_vec(),
        vec![0x80, 0x81, 0xFE, 0xFF, b'\n', 0xC3, 0x28],
        "word ".repeat(20_000).into_bytes(),
        format!("[x]({})", "(".repeat(1000)).into_bytes(),
        b"<div><span>unclosed html &amp; entities &#xZZ;</span>".to_vec(),
    ];
    let mut rng = Rng::new(0x9D16);
    for _ in 0..160 {
        cases.push(mutate(&mut rng, seed.as_bytes()));
    }

    let path = dir.join("case.md");
    let (mut opened, mut refused) = (0usize, 0usize);
    for (i, bytes) in cases.iter().enumerate() {
        std::fs::write(&path, bytes).unwrap();
        match DocumentView::open_path(&path) {
            Ok(mut v) => {
                opened += 1;
                exercise_opened(&mut v, &format!("markdown fuzz case {i}"));
            }
            Err(e) => {
                refused += 1;
                assert!(!e.is_empty(), "markdown fuzz case {i}: empty error");
            }
        }
    }
    assert!(opened > 0, "no mutated markdown opened: corpus too hostile");
    assert_eq!(opened + refused, cases.len(), "every case accounted for");
    std::fs::remove_dir_all(&dir).ok();
}

/// One random edit/navigation operation. Errors are fine
/// (an operation may legitimately refuse at some caret
/// states); the invariant checks run after every step.
fn random_op(rng: &mut Rng, v: &mut DocumentView) {
    const TEXTS: &[&str] = &[
        "x",
        "hello ",
        "two words ",
        "éclair ",
        "emoji \u{1F600} ",
        "combining e\u{301} ",
        "123 ",
        "a-b_c. ",
        "Ünïcödé ",
    ];
    const NAVS: &[&str] = &[
        "caret.docStart",
        "caret.docEnd",
        "caret.left",
        "caret.right",
        "caret.wordLeft",
        "caret.wordRight",
        "caret.home",
        "caret.end",
        "caret.paraDown",
        "caret.paraUp",
        "caret.down",
        "caret.up",
    ];
    match rng.below(16) {
        0..=3 => {
            let _ = v.insert_text(TEXTS[rng.below(TEXTS.len())]);
        }
        4 => {
            let _ = v.backspace();
        }
        5 => {
            let _ = v.delete_forward();
        }
        6 => {
            let _ = v.new_paragraph();
        }
        7 => {
            let _ = v.nav(NAVS[rng.below(NAVS.len())], rng.below(4) == 0);
        }
        8 => match rng.below(4) {
            0 => {
                let _ = v.select_word();
            }
            1 => {
                let _ = v.select_paragraph();
            }
            2 => {
                let _ = v.select_all();
            }
            _ => {
                let _ = v.select_sentence();
            }
        },
        9 => match rng.below(3) {
            0 => {
                let _ = v.toggle_bold();
            }
            1 => {
                let _ = v.toggle_italic();
            }
            _ => {
                let _ = v.toggle_underline();
            }
        },
        10 => {
            let style = [
                ParaStyle::Normal,
                ParaStyle::Heading1,
                ParaStyle::Heading2,
                ParaStyle::Heading3,
            ][rng.below(4)];
            let _ = v.set_para_style(style);
        }
        11 => {
            let kind = if rng.below(2) == 0 {
                ListKind::Bullet
            } else {
                ListKind::Numbered
            };
            let _ = v.toggle_list(kind);
        }
        12 => {
            if rng.below(2) == 0 {
                let _ = v.indent();
            } else {
                let _ = v.outdent();
            }
        }
        13 => {
            let _ = v.paste_plain("pasted line\nsecond pasted line ");
        }
        14 => {
            let align = [
                Alignment::Left,
                Alignment::Center,
                Alignment::Right,
                Alignment::Justify,
            ][rng.below(4)];
            let _ = v.set_alignment(align);
        }
        _ => {
            // Cut then paste back elsewhere: clipboard path
            // inside a random sequence.
            if let Ok(cut) = v.cut_plain() {
                let _ = v.nav(NAVS[rng.below(NAVS.len())], false);
                let _ = v.paste_plain(&cut);
            }
        }
    }
}

/// Undo every step (bounded, so a stuck history fails
/// instead of hanging CI), then redo every step.
fn undo_all(v: &mut DocumentView, label: &str) -> usize {
    let mut steps = 0;
    while v.can_undo() {
        v.undo().unwrap_or_else(|e| panic!("{label}: undo: {e}"));
        steps += 1;
        assert!(steps <= 10_000, "{label}: undo history never ends");
    }
    steps
}

fn redo_all(v: &mut DocumentView, label: &str) -> usize {
    let mut steps = 0;
    while v.can_redo() {
        v.redo().unwrap_or_else(|e| panic!("{label}: redo: {e}"));
        steps += 1;
        assert!(steps <= 10_000, "{label}: redo history never ends");
    }
    steps
}

#[test]
fn property_random_edit_sequences_undo_redo_invariant() {
    for seed in [1u64, 7, 42, 1_000, 65_535, 0xC0FFEE, 0xB16B_00B5, 9_876_543] {
        let mut v = DocumentView::from_session(
            Session::new(Document::from_text(
                "Alpha beta gamma delta.\nSecond paragraph here.\nThird one follows.",
            )),
            "property".into(),
        );
        let initial = snapshot(&v);
        let initial_words = v.word_count();
        let mut rng = Rng::new(seed);
        let mut last_revision = v.revision();
        for step in 0..120 {
            random_op(&mut rng, &mut v);
            // Per-step invariants: revision never goes
            // backwards, layout always exists, geometry and
            // counts always answer.
            assert!(
                v.revision() >= last_revision,
                "seed {seed} step {step}: revision went backwards"
            );
            last_revision = v.revision();
            assert!(v.page_count() >= 1, "seed {seed} step {step}: no pages");
            let _ = v.word_count();
            let _ = v.paragraph_text();
            let _ = v.caret_rect();
        }
        let edited = snapshot(&v);
        let edited_words = v.word_count();

        let undone = undo_all(&mut v, &format!("seed {seed}"));
        assert_eq!(
            snapshot(&v),
            initial,
            "seed {seed}: undo-all ({undone} steps) must restore the start"
        );
        assert_eq!(
            v.word_count(),
            initial_words,
            "seed {seed}: word count after undo-all"
        );
        assert!(!v.can_undo(), "seed {seed}: undo exhausted");

        let redone = redo_all(&mut v, &format!("seed {seed}"));
        assert_eq!(
            snapshot(&v),
            edited,
            "seed {seed}: redo-all ({redone} steps) must restore the edit"
        );
        assert_eq!(
            v.word_count(),
            edited_words,
            "seed {seed}: word count after redo-all"
        );
        assert!(!v.can_redo(), "seed {seed}: redo exhausted");
    }
}

#[test]
fn property_interleaved_undo_redo_edit_stays_consistent() {
    // Undo/redo interleaved with fresh edits (which must
    // clear the redo stack): whatever state the sequence
    // lands in, undo-all still reaches the start and
    // redo-all still returns to that landing state.
    for seed in [3u64, 99, 12_345, 0xFEED] {
        let mut v = DocumentView::from_session(
            Session::new(Document::from_text("Interleave start text.\nMore text.")),
            "interleave".into(),
        );
        let initial = snapshot(&v);
        let mut rng = Rng::new(seed);
        for step in 0..160 {
            match rng.below(6) {
                0 => {
                    let _ = v.undo();
                }
                1 => {
                    let _ = v.redo();
                }
                _ => random_op(&mut rng, &mut v),
            }
            assert!(v.page_count() >= 1, "seed {seed} step {step}: no pages");
            let _ = v.caret_rect();
        }
        // A fresh edit after undo must clear redo: the
        // abandoned future is never resurrectable.
        if v.can_undo() {
            v.undo().unwrap();
            v.nav("caret.docEnd", false).unwrap();
            v.insert_text(" fresh").unwrap();
            assert!(
                !v.can_redo(),
                "seed {seed}: fresh edit must clear the redo stack"
            );
        }
        let landed = snapshot(&v);
        undo_all(&mut v, &format!("seed {seed} interleave"));
        assert_eq!(
            snapshot(&v),
            initial,
            "seed {seed}: undo-all after interleaving"
        );
        redo_all(&mut v, &format!("seed {seed} interleave"));
        assert_eq!(
            snapshot(&v),
            landed,
            "seed {seed}: redo-all after interleaving"
        );
    }
}

#[test]
fn soak_autosave_recovery_cycles() {
    let dir = temp_dir("soak-autosave");
    let target = dir.join("soak.docx");
    let mut v = DocumentView::from_session(
        Session::new(Document::from_text("Soak base.")),
        "soak".into(),
    );
    v.save_to(&target).unwrap();
    assert!(!v.dirty(), "saved soak doc starts clean");

    for cycle in 0..40 {
        v.nav("caret.docStart", false).unwrap();
        v.insert_text(&format!("cycle{cycle} ")).unwrap();
        assert!(v.dirty(), "cycle {cycle}: edit dirties");
        assert!(
            v.edits_since_autosave() >= 1,
            "cycle {cycle}: autosave counter tracks the edit"
        );
        let recovery = v.autosave_recovery().unwrap();
        assert!(recovery.exists(), "cycle {cycle}: recovery written");
        assert_eq!(
            v.last_autosaved_revision(),
            Some(v.revision()),
            "cycle {cycle}: autosaved revision recorded"
        );
        assert_eq!(v.edits_since_autosave(), 0, "cycle {cycle}: counter reset");
        // Autosave is not a save: still dirty, file on disk
        // still holds the last explicit save.
        assert!(v.dirty(), "cycle {cycle}: autosave does not clear dirty");
        // Same-revision autosave is a no-op rewrite: the
        // copy is byte-identical afterwards.
        let before = std::fs::read(&recovery).unwrap();
        v.autosave_recovery().unwrap();
        assert_eq!(
            std::fs::read(&recovery).unwrap(),
            before,
            "cycle {cycle}: same-revision autosave rewrites nothing"
        );
        // Crash simulation: a fresh view recovers exactly
        // this cycle's state, dirty, bound to the original.
        let mut recovered = DocumentView::open_recovery(&recovery, Some(&target)).unwrap();
        assert!(recovered.dirty(), "cycle {cycle}: recovered doc is dirty");
        assert_eq!(recovered.path(), Some(target.as_path()));
        assert!(
            snapshot(&recovered).contains(&format!("cycle{cycle}")),
            "cycle {cycle}: recovery holds the latest edit"
        );
        // No torn temp files survive any cycle.
        for entry in std::fs::read_dir(&dir).unwrap() {
            let name = entry.unwrap().file_name().to_string_lossy().into_owned();
            assert!(
                !name.starts_with(".wc-tmp-"),
                "cycle {cycle}: temp file leaked: {name}"
            );
        }
    }

    // Explicit save ends the soak clean and clears the
    // session's own recovery copy.
    let recovery = v.recovery_path();
    v.save().unwrap();
    assert!(!v.dirty(), "explicit save clears dirty");
    assert!(!recovery.exists(), "explicit save clears own recovery");
    let mut reopened = DocumentView::open_path(&target).unwrap();
    assert!(snapshot(&reopened).contains("cycle39"), "last cycle saved");
    assert!(snapshot(&reopened).contains("cycle0"), "first cycle saved");
    let _ = reopened.word_count();
    std::fs::remove_dir_all(&dir).ok();
}

#[test]
fn soak_corrupt_recovery_refused_original_untouched() {
    let dir = temp_dir("soak-corrupt-recovery");
    let target = dir.join("doc.docx");
    let mut v = DocumentView::from_session(
        Session::new(Document::from_text("Original safe text.")),
        "doc".into(),
    );
    v.save_to(&target).unwrap();
    let original_bytes = std::fs::read(&target).unwrap();
    v.nav("caret.docStart", false).unwrap();
    v.insert_text("Unsaved ").unwrap();
    let recovery = v.autosave_recovery().unwrap();
    let good = std::fs::read(&recovery).unwrap();

    // Torn / corrupt recovery copies are refused, never
    // panicked on, and the original file is untouched.
    let mut rng = Rng::new(0x12EC0);
    for i in 0..40 {
        let bytes = mutate(&mut rng, &good);
        std::fs::write(&recovery, &bytes).unwrap();
        if let Ok(mut recovered) = DocumentView::open_recovery(&recovery, Some(&target)) {
            exercise_opened(&mut recovered, &format!("corrupt recovery {i}"));
        }
        assert_eq!(
            std::fs::read(&target).unwrap(),
            original_bytes,
            "corrupt recovery {i}: original file untouched"
        );
    }
    std::fs::remove_dir_all(&dir).ok();
}

#[test]
fn soak_large_document_edit_save_reopen() {
    let dir = temp_dir("soak-large");
    let para = "The quick brown fox jumps over the lazy dog near the river bank. ";
    let text = (0..1200)
        .map(|i| format!("Paragraph {i}. {}", para.repeat(3)))
        .collect::<Vec<_>>()
        .join("\n");
    let mut v = DocumentView::from_document(Document::from_text(&text), "large".into());
    let pages = v.page_count();
    assert!(pages >= 20, "large fixture spans pages: {pages}");
    let words = v.word_count();
    assert!(words > 20_000, "large fixture words: {words}");
    assert!(v.scene(0).is_some(), "first page extracts");
    assert!(v.scene(pages - 1).is_some(), "last page extracts");

    // Edits at both ends and the middle (via find), then
    // undo/redo across the whole document.
    v.nav("caret.docStart", false).unwrap();
    v.insert_text("HEADMARKER ").unwrap();
    v.nav("caret.docEnd", false).unwrap();
    v.insert_text(" TAILMARKER").unwrap();
    let status = v.find("Paragraph 600.", false).unwrap();
    assert_eq!(status.count, 1, "middle paragraph found once");
    let replaced = v.replace_one("Paragraph 600. MIDMARKER").unwrap();
    assert_eq!(replaced.replaced, 1, "middle paragraph replaced once");
    assert_eq!(v.word_count(), words + 3, "three markers counted");

    // Autosave + recovery of the large document.
    let target = dir.join("large.docx");
    v.save_to(&target).unwrap();
    v.nav("caret.docStart", false).unwrap();
    v.insert_text("RECOVERYMARKER ").unwrap();
    let recovery = v.autosave_recovery().unwrap();
    let mut recovered = DocumentView::open_recovery(&recovery, Some(&target)).unwrap();
    assert_eq!(recovered.word_count(), words + 4, "recovery word count");
    assert!(snapshot(&recovered).contains("RECOVERYMARKER"));
    drop(recovered);

    // Explicit save, reopen, exact word count and markers.
    v.save().unwrap();
    let mut reopened = DocumentView::open_path(&target).unwrap();
    assert_eq!(reopened.word_count(), words + 4, "reopened word count");
    let snap = snapshot(&reopened);
    for marker in ["HEADMARKER", "MIDMARKER", "TAILMARKER", "RECOVERYMARKER"] {
        assert!(snap.contains(marker), "reopened doc holds {marker}");
    }
    assert!(reopened.page_count() >= 20, "reopened still large");

    // Markdown round-trip of the large document keeps the
    // word count (plain paragraphs are representable).
    let md = dir.join("large.md");
    reopened.save_to(&md).unwrap();
    let mut md_view = DocumentView::open_path(&md).unwrap();
    assert_eq!(md_view.word_count(), words + 4, "markdown word count");

    // Unsupported-element scan completes over the large
    // document in bounded calls and reports plain text.
    let mut scan = reopened.unsupported_elements();
    let mut calls = 1;
    while !scan.complete {
        scan = reopened.unsupported_elements();
        calls += 1;
        assert!(calls <= scan.total_pages + 1, "scan terminates");
    }
    assert!(scan.counts.is_empty(), "plain large doc: {:?}", scan.counts);
    std::fs::remove_dir_all(&dir).ok();
}

#[test]
fn soak_long_paragraph_and_many_edits_undo() {
    // One very long paragraph (layout + caret geometry at
    // scale) and a burst of small edits undone as a whole.
    let long = "lorem ipsum dolor sit amet ".repeat(4_000);
    let mut v = DocumentView::from_document(Document::from_text(&long), "long".into());
    assert!(
        v.page_count() >= 5,
        "long paragraph pages: {}",
        v.page_count()
    );
    let words = v.word_count();
    v.nav("caret.docEnd", false).unwrap();
    assert!(v.caret_rect().is_some(), "caret at end of long paragraph");
    v.insert_text("ENDMARKER").unwrap();
    assert_eq!(v.word_count(), words + 1);
    v.undo().unwrap();
    assert_eq!(v.word_count(), words, "undo removes the marker");
    v.redo().unwrap();
    assert_eq!(v.word_count(), words + 1, "redo restores the marker");

    // 200 one-word edits, then undo-all returns the exact
    // starting snapshot (history depth soak).
    let mut burst = DocumentView::from_session(
        Session::new(Document::from_text("Burst base.")),
        "burst".into(),
    );
    let initial = snapshot(&burst);
    burst.nav("caret.docEnd", false).unwrap();
    for i in 0..200 {
        burst.insert_text(&format!(" w{i}")).unwrap();
    }
    assert_eq!(burst.word_count(), 2 + 200, "burst words counted");
    let edited = snapshot(&burst);
    undo_all(&mut burst, "burst");
    assert_eq!(snapshot(&burst), initial, "burst undo-all");
    redo_all(&mut burst, "burst");
    assert_eq!(snapshot(&burst), edited, "burst redo-all");
}
