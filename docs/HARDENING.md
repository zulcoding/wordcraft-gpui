# Hardening (batch 16)

Deterministic hardening tests — no new dependencies, no
`proptest`/`cargo-fuzz` harness: a seeded xorshift PRNG in
the test module makes every failure reproducible from the
seed and iteration in the assertion message, and the whole
suite runs in ordinary CI (`cargo test --workspace`).

## What is covered

- **Malformed open fuzz** (`fuzz_docx_malformed_never_panics`,
  `fuzz_markdown_malformed_never_panics`): hand-picked
  pathological shapes (empty, magic-only, text/XML/HTML/RTF
  renamed `.docx`, unclosed fences/emphasis, deep nesting,
  NULs, BOM, invalid UTF-8, pipe storms, very long lines)
  plus 160 seeded mutations per format (truncation, byte
  flips, zeroed spans, appended garbage, chunk swaps, span
  deletion, pure random). Contract: open succeeds with a
  usable document (layout, scene, word count, navigation,
  export all answer) or fails with a non-empty error —
  never a panic. Both outcomes must occur in the docx
  corpus, so the test cannot pass vacuously.
- **Property edit sequences**
  (`property_random_edit_sequences_undo_redo_invariant`,
  `property_interleaved_undo_redo_edit_stays_consistent`):
  8 seeds × 120 random operations (insert incl. unicode/
  emoji/combining marks, backspace/delete, new paragraph,
  navigation with/without extension, word/sentence/
  paragraph/all selection, B/I/U, heading styles, lists,
  indent/outdent, alignment, paste, cut+paste) with
  per-step invariants (revision monotonic, pages ≥ 1,
  geometry/counts answer), then the undo invariant:
  undo-all restores the exact starting document (Markdown
  snapshot + word count), redo-all restores the exact
  edited document. Interleaved undo/redo/edit sequences
  additionally pin that a fresh edit clears the redo stack.
- **Autosave/recovery soak** (`soak_autosave_recovery_cycles`,
  `soak_corrupt_recovery_refused_original_untouched`):
  40 edit → autosave → crash-recover cycles asserting
  dirty/counter/revision bookkeeping, same-revision
  autosave byte-identity, recovered content per cycle, no
  leaked `.wc-tmp-*` files, and explicit save clearing the
  session recovery. Corrupt recovery copies (40 seeded
  mutations) are refused or open usable, with the original
  file byte-identical throughout.
- **Large document soak** (`soak_large_document_edit_save_reopen`,
  `soak_long_paragraph_and_many_edits_undo`): 1,200
  paragraphs (>20k words, ≥20 pages) edited at head/middle
  (find+replace)/tail, autosave-recovered, saved and
  reopened as `.docx` and `.md` with exact word counts and
  markers, unsupported-element scan completing in bounded
  calls; one 20k-word paragraph; 200-edit burst undone and
  redone as a whole.
- **Dot PR #32 P3** (`gpui_dispatch_markdown_toolbar_save_lossy_warning`):
  the Markdown lossy warning arms from the toolbar Save
  button click and from Ctrl+S while a toolbar control
  holds focus — not only Ctrl+S with the document focused —
  writing nothing (file, dirty, recovery intact) until the
  explicit confirm click.

## Honest limits

- This is seeded mutation fuzzing in CI, not coverage-guided
  fuzzing: it proves these corpora never panic, not that no
  malformed file can. A future `cargo-fuzz` target over
  `DocumentView::open_path` would deepen this; it is not
  claimed here.
- The undo snapshot is the Markdown export: it captures
  text, structure, headings, lists, and bold/italic, but
  not alignment/font/color/underline (Markdown drops them),
  so undo of those is exercised for panics, not verified
  for exact restoration.
- Soaks are cycle counts on small/large fixtures in CI,
  not wall-clock endurance or real-crash (power loss)
  testing; atomic-write fsync behaviour is asserted only
  through file contents and temp-file absence.
