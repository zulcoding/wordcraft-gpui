# Proofing / spellcheck (batch 17)

Check-spelling-as-you-type in the GPUI frontend, on the
engine's own proofing: embedded SCOWL English
dictionaries, layout squiggles as `Draw::Line` strokes
(red `Wave` for spelling, blue `Double` for grammar),
`review.proofing` / `review.language` commands. No
proofing logic is reimplemented in the bridge or shell.

## What shipped

- **Stroke-preserving scenes**: `page_scene` extraction
  used to drop `Draw::Line`'s stroke, so squiggles
  painted as straight red underlines. `LineSeg` now
  carries `LineStroke` (solid/dotted/dashed/double/
  triple/wave/border patterns) and the painter draws
  each style with the engine rasterizer's geometry
  (wave amplitude `max(width*1.2, 0.8)`, alternating
  quadratic humps; double offset `±width*0.9`; dash
  patterns in line widths), capped and degenerate-safe.
- **Toolbar Spellcheck toggle**: engine
  `review.proofing`. A view preference, not an edit —
  no undo step, no dirty flag, no autosave counter —
  but scenes refresh (layout + paint-generation bump).
  The content revision does not move, so an armed discard
  confirmation, recorded lossy-save consent, autosave
  identity, and find matches stay valid across the toggle
  (paint generation vs content revision are separate,
  Dot PR #34 P3). Setting the current value is a true
  no-op.
- **Toolbar Language panel**: proofing language for the
  selection (whole word at a caret inside one, pending
  format between words — same targeting as font
  controls), plus "Do not check" (`w:noProof`).
  Picking a language clears do-not-check, so the
  toolbar never claims a language is checked while its
  flag suppresses proofing. The button label is honest:
  uniform tag, `no proof`, or `Mixed/unset` (the engine
  does not distinguish mixed from unset; unset proofs
  as the document default).
- **Offered languages are exactly the built-in
  dictionaries**: en-US, en-GB, en-AU, en-CA. Every
  offered tag is test-pinned to actually flag a nonsense
  word. Other languages need a Hunspell dictionary or
  language pack, which this frontend does not install
  yet — they are not offered as if they would proof. A
  document already carrying another language still
  reports it in the label; the bridge accepts any valid
  BCP 47 tag, the menu just has no entry to re-apply it.
- **Screenshot fixture**: `WC_SHOT=1 WC_DEMO_BATCH17=1`
  scripts a misspelled en-US sentence, selected, with
  the language panel open (fixture-only harness, same
  guards as every demo flag).

## Honest limits

- No suggestions/ignore/add-to-dictionary UI yet
  (engine commands `review.suggestions`,
  `review.ignoreAll`, `review.addToDictionary` exist;
  wiring them is a later batch).
- No language-pack/dictionary installation, and no
  document-scope language apply in the panel (selection
  scope only, like Word's default).
- Grammar marks paint (blue double) wherever the engine
  layout emits them; grammar rules themselves are the
  engine's, not separately verified here beyond stroke
  geometry.
