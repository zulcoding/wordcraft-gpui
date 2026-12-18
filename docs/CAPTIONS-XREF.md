# Captions and cross-references (batch 24)

Captions and cross-references in the GPUI frontend, on
the engine's own commands (`references.caption` /
`insert.crossReference` / `references.updateFields`),
with target and label lists read through the engine's
own `ref_targets` / `caption_labels` — the list form
of `insert.crossReference` is a mutating command spec,
so listing through the bridge's `run` would bump the
revision for a read. No caption or cross-reference
logic is reimplemented in the bridge or shell: the
Caption style, `SEQ` numbering and renumbering,
chapter `STYLEREF`, hidden `_Ref` bookmarks, `REF` /
`PAGEREF` fields, undo grouping, the protected guard,
and `.docx` round-trip are the engine's.

## What shipped

- **Caption panel** (toolbar Caption), a fourth mode
  of the batch-23 links panel with the same pin
  honesty (document + content revision + selection,
  stale applies refuse, typing edits the fields never
  the document, Tab cycles caption text / new label,
  Enter inserts — a held Enter's key-repeat never
  counts as a second submit, in this or any other
  links-panel mode (batch 99) — Esc closes): label
  choice (Figure / Table / Equation, labels already
  in use, or a New label typed in its field), caption
  text, Insert caption, position Below/Above the caret
  paragraph,
  table, or selected object, Exclude label, number
  format (1, 2, 3 / a, b, c / A, B, C / i, ii, iii /
  I, II, III), and chapter number (none, or heading
  level 1–3 with separator - . : — –). The status is
  the inserted caption read back with its number; the
  caret lands at the caption's end and following
  captions of the label renumber, as Word. The
  selection's text is kept. A caret outside the body
  is refused — `SEQ` numbering and cross-reference
  targets are body-anchored, so a header/footer/note
  caption would stand unnumbered and unlistable. A
  label or text the engine would silently rewrite
  (empty label replaced with Figure, over 40 label
  characters, quotes/backslashes/control characters
  stripped, multi-line text) is refused before any
  command runs, so what the panel showed is what
  lands.
- **Cross-reference panel** (toolbar Cross-ref), the
  fifth mode: reference type (Heading, Bookmark,
  Figure, Table, Equation, and caption labels already
  in use), what it shows (Entire text/caption, Page
  number, Only label and number — captions only, the
  choice is disabled for headings/bookmarks and never
  silently mapped, because the engine would show the
  text before a heading's first colon), and one row
  per target (first 50, remainder counted) inserting
  the field at the caret, replacing the selection, as
  Word. Caption kinds use the engine's exact-label
  `label:<Name>` match, not its prefix-matching
  `figure`/`table`/`equation` kinds, so an
  exclude-label caption is listed and a `Figurehead`
  caption is not claimed as a Figure. Hidden
  `_Toc`/`_Ref` bookmarks are never listed or
  offered. A target the engine would resolve
  ambiguously — duplicated heading/caption text, or
  an earlier entry the picked text is a prefix of
  (the engine finds by exact text or prefix, first
  match wins) — renders disabled as ambiguous and
  the bridge refuses it besides, instead of pointing
  at a different target than the row picked. A
  caret/selection inside the target itself refuses:
  the field would stand inside the bookmark it
  points at, and replacing a selection there would
  rewrite the target the result was read from. A
  selection whose deletion would change which entry
  the engine's second target lookup finds — deleting
  "Extra" from an earlier "ExtraAlpha beta" heading
  would leave it prefix-matching a picked "Alpha" —
  likewise refuses, mutating nothing: the bridge
  simulates the deletion on a clone with the picked
  paragraph probe-marked, so the bookmark can never
  land on a different target than the row picked.
  The simulation is the engine's own selection
  deletion under the real author, so Track Changes
  is exact: text this author inserted is physically
  removed (a tracked-inserted "Extra" shifts the
  lookup and refuses, with document, selection, and
  revision log unchanged), while other text is only
  marked deleted, stands, and still inserts.
  Only label and number refuses where the engine's
  first-colon cut would truncate or overrun the
  caption's label and number — a chapter separator
  of `:` ("Figure 2:3: Overview" would show
  "Figure 2"), a colon in the label, or no colon
  after the number — judged against the caption's
  `SEQ` field boundary; the entire caption and its
  page number still insert, and other separators
  keep label-and-number whole through renumbering
  and field update.
- **Update fields** (both new modes): the document's
  fields — caption `SEQ` numbers,
  cross-reference `REF`/`PAGEREF` results, TOC
  entries — wherever the caret is, as Word's Ctrl+A,
  F9. Generated lists (table of figures, index,
  batch 25) are not rebuilt by it; their panels have
  their own Update buttons. Because the engine's field update regenerates
  the table of contents exactly as Update Table
  does, it runs the same TOC preflight first: text
  sharing an imported TOC range's paragraph is
  split off and preserved, and a second inline
  table sharing the carrier paragraph (whose cache
  the regenerate would clear before computing page
  numbers) or a table inside the first one's
  entries refuses and mutates nothing, on this path
  exactly as on Update Table. The table is then
  regenerated before the fields update: the engine
  computes `PAGEREF` page numbers before its own
  closing table regenerate, so a table that grows
  (headings added since its entries were built)
  would otherwise push a target to a later page
  while its page cross-reference kept the old page
  until a second update. Regenerating the table
  first — only the table runs ahead, the fields
  themselves run once, all in one undo step — lands
  the `PAGEREF` on the final page in one click. A
  protected document refuses caption,
  cross-reference, and field update alike, mutating
  nothing. A protected caption or cross-reference
  asks for the guard's refusal at the standing
  selection before anything runs (batch 76), so it
  also leaves the AutoCorrect continuation at the
  caret standing — the lowercase-`i` reversal
  behind an auto-capitalised `I ` survives it,
  pinned by the Backspace after it restoring `i`;
  a refusal past the guard still fails in the run,
  and the engine clears the continuation there.
- **Screenshot fixture**: `WC_SHOT=1
  WC_DEMO_BATCH24=1` scripts two Figure captions in
  the sample and a label-and-number cross-reference
  to the first at the intro's end, with the
  cross-reference panel open listing both captions
  (fixture-only harness, same guards as every demo
  flag).

## Known gaps

- Word's above/below cross-reference is not offered:
  the engine writes it as a plain `REF` result with
  no `\p` switch, so the next field update would
  replace "above" with the target's whole text.
- Table of figures (`TOC \c`) insert/update and the
  index shipped in batch 25 (`docs/FIGURES-INDEX.md`);
  Update Fields does not rebuild them. No AutoCaption,
  no caption numbering restart
  options beyond chapter level, and chapter levels
  above 3 are bridge-only. Cross-reference targets
  list in the body only (the engine's lists);
  inserting a cross-reference from a header/footer
  works, captioning there does not (see above).
- Screenshot is Xvfb/lavapipe, not real-display proof.
