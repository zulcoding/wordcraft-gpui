# Equations (batch 28)

An equations panel in the GPUI frontend, on the
engine's own commands (`insert.equation` /
`equation.set` / `equation.display` /
`equation.number` / `equation.convert` /
`equation.inputFormat`). No linear or LaTeX parsing,
build-up, numbering, undo grouping, protected guard,
or `.docx` (OMML) round-trip logic is reimplemented
in the bridge or shell: those are the engine's.

Chosen over mail merge for this slice: the equation
surface needs no file picker, data source, or new
document, so it stands behind the existing panel
honesty pattern without inventing one. Mail merge
shipped as batch 29 (`docs/MAIL-MERGE.md`).

## What shipped

- **Equations panel** (toolbar Equation, Alt+= —
  Word's Equation shortcut), a tenth mode of the
  batch-23 links panel with the same pin honesty
  (document + content revision + selection at open,
  re-pinned after each apply; a stale apply refuses
  with the reason and changes nothing; typing edits
  the field, never the document behind it; Esc
  closes; Save and undo/redo still act). The heading
  counts the equations in the body (table cells
  included; headers, footers, and notes are not
  counted, and it says "in the body"), how many are
  display, and the equation at the caret — its
  linear text, inline/display, linear form, and
  numbering — or that none stands there.
- **Insert equation**: the field, prefilled from a
  one-line selection as Word converts selected text,
  read as **Linear** (UnicodeMath, e.g.
  `x=(−b±√(b^2−4ac))/2a`) or **LaTeX** (e.g.
  `\frac{-b}{2a}`), inserted **Auto** (display on an
  empty line, inline in text — the engine's rule),
  **Display**, or **Inline**. Insert replaces the
  selection, as Word does, and the panel note says
  so; the caret lands after the equation, where
  ordinary typing continues. The status is the
  inserted node's own linear text and form read back
  from the document — the exact node the insert put
  there, never a neighbouring equation the caret
  lands beside — so what the parser built, not what
  was typed, is what stands claimed. Empty, over 500
  characters, control characters, and input that
  parses to no equation at all (a stray LaTeX `}`,
  say) refuse before or without any change, the
  selection it would have replaced intact — including
  just before a standing equation, whose text must
  not pass the empty node. Inserting
  inside a generated list's entries (table of
  figures, index, bibliography, table of
  authorities) refuses too — the next update would
  delete the equation with the old entries — as does
  a selection crossing such a list.
- **Built-in equations**: six of the engine gallery's
  fourteen (Sides of a right triangle, Roots of
  ax²+bx+c, Binomial expansion, Euler's identity,
  Derivative as a limit, Integral of e^(−x²)),
  inserted at the caret with the panel's display
  choice. The panel note and this doc say six of
  fourteen; the rest are not offered, and an id the
  panel does not offer refuses in the bridge.
- **At the caret** (the equation being edited, else
  one the caret stands on or just after, else a
  selection holding exactly one — the engine's
  targeting): **Replace at caret** swaps it for the
  field's input in built-up form (Enter does this
  while one stands there, and inserts otherwise);
  opening the panel there prefills the field with
  its linear text. **Change to display/inline**,
  **Add/Remove number (#)** (adding forces display,
  as Word's does, and the status says when it did),
  and **Convert to linear/built-up** in the panel's
  input format. With no equation at the caret these
  disable and the bridge refuses besides, mutating
  nothing. Equations in headers, footers, notes, and
  table cells insert and edit the same way; only the
  heading count is body-only.
- **Protected document** refuses insert, built-in,
  replace, display, number, and convert alike,
  through the engine guard, mutating nothing. The
  guard's refusal is asked for before anything
  commits (batch 74; convert before its session
  input-format flip), so it also leaves the
  AutoCorrect continuation at the caret standing:
  the lowercase-`i` reversal behind an
  auto-capitalised `I ` survives all six, and the
  Backspace after them still restores `i`. A
  refusal past the guard still rolls back to the
  snapshot, and the engine clears the continuation
  there — but a convert refused that late (an
  editable exception elsewhere lets the preflight
  through and the protected post-check refuses the
  conversion) restores the session input format
  that stood before it (batch 77), so the refused
  convert's panel choice does not silently become
  the parser for the next linear read/write; a
  convert that lands keeps the panel's format
  standing.
- **Screenshot fixture**: `WC_SHOT=1
  WC_DEMO_BATCH28=1` scripts a sentence with an
  inline equation and a numbered display equation
  below it, with the equations panel open showing
  the count, the equation at the caret, and its
  linear text prefilled (fixture-only harness, same
  guards as every demo flag).

## Known gaps

- No typing inside an equation: the engine's
  in-place math editing (`equation.edit` /
  `equation.type` / structures / symbols / caret
  movement inside the equation) is not wired, so
  inserts leave the caret after the equation and an
  equation is edited by replacing it whole from the
  panel. No structure/symbol gallery beyond the six
  built-ins, no justification choice, no ink
  equation (the engine has none without a
  handwriting service), and no equation list or
  remove command (delete the object with Backspace,
  as any inline object).
- Screenshot is Xvfb/lavapipe, not real-display
  proof. Alpha HOLD #6 (real display/GPU) and #11
  (IME) unchanged.
