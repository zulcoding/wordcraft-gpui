# Word count / document statistics (batch 35)

A statistics panel in the GPUI frontend: Word's
Word Count dialog numbers, from the engine's own
`review.wordCount`. No counting rule is
reimplemented in the bridge or shell — the bridge
runs the pure command, parses its answer strictly
(a missing or mistyped field is an error the panel
shows, never a quiet zero), and labels the scope
the engine counted.

## What shipped

- **Statistics panel** (toolbar Statistics, or
  Ctrl+Shift+G as in Word), a seventeenth mode of
  the batch-23 links panel with the same pin
  honesty (document + content revision + selection
  at open, re-pinned after each act; a stale toggle
  refuses with the reason and changes nothing; Esc
  closes). The count runs only for this mode —
  opening another panel does not pay a
  whole-document count. The heading states the word
  count and whether it describes the selection or
  the document.
- **The six numbers**: pages, words, characters
  (no spaces), characters (with spaces),
  paragraphs, and lines — and every row labels its
  own scope, because they do not all describe the
  same text. Pages always count the whole
  document. Words, characters, and paragraphs
  count the selection itself when a text selection
  stands (wherever it stands, a header included)
  and the counted scope otherwise. Lines never
  count a selection — the engine lays out whole
  stories and there is no honest selection line
  count to show — and follow the checkbox: body
  plus text boxes, footnotes, and endnotes when
  included, body alone when not. The scope note
  states exactly what the checkbox moves in the
  state shown: only the lines row (and the
  status-bar count) under a selection, every row
  but pages without one.
- **Selection honesty**: a selected picture, shape,
  or text box is not a text selection and counts
  the document, like Word. The bridge mirrors the
  engine's object-selection condition (same story
  and paragraph, exactly the object marker, a
  drawing there) so the label and the numbers
  cannot disagree about what was counted.
- **Include text boxes, footnotes and endnotes**
  (on by default, as in Word): on, the count
  covers the body plus its text boxes, footnotes,
  and endnotes; off, the body alone. Headers,
  footers, and comments are in no document scope
  (selected header text still counts itself as a
  selection). The checkbox
  is the engine's standing preference, so the
  status-bar word count follows the same choice —
  the toggle's status says so, and the bridge drops
  its cached status-bar count rather than serving
  the old scope's number under the new one. It is
  a preference, not an edit: no undo step, no dirty
  flag.
- **Counting rules stay the engine's**: numbered
  list labels count as words but not as characters;
  each CJK character counts as a word; blank
  paragraphs do not count as paragraphs. Reading
  the statistics mutates nothing — no revision
  bump, no dirty flag, no undo step — pinned by
  test.
- **Recount** (Enter) re-counts as the document
  and selection now stand. Like Recheck / Reload
  it is deliberately not pin-gated — it is how a
  stale panel recovers without closing — and it
  edits nothing.
- **Screenshot fixture**: `WC_SHOT=1
  WC_DEMO_BATCH35=1` scripts a closing paragraph
  and a four-word text box over the sample, with
  the statistics panel open; the checkbox visibly
  moves the count by the box's words
  (fixture-only harness, same guards as every demo
  flag).

## Known gaps

- No live recount while typing: the panel counts
  at open and on Recount, and says when it is
  stale rather than quietly describing an older
  document. The status bar keeps its own
  deferred-recount honesty (`~` while stale).
- No sections / tables / figures counts and no
  reading-time estimate — the engine's
  `review.wordCount` does not offer them, and the
  panel does not invent them.
- No version history or compare in this panel —
  those are their own surfaces (`file.versions`,
  `review.compare` in the engine), not claimed
  here.
- Screenshot is Xvfb/lavapipe, not real-display
  proof. Alpha HOLD #6 (real display/GPU) and
  #11 (IME) unchanged.
