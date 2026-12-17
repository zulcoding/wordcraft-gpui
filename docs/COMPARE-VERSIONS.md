# Compare / versions (batch 36)

A compare & versions panel in the GPUI frontend:
session version snapshots and document comparison,
from the engine's own `file.versions` and
`review.compare`. No diff or snapshot logic is
reimplemented in the bridge or shell — the bridge
runs the commands, parses their answers strictly
(a missing or mistyped field is an error the panel
shows, never a quiet zero or an invented row), and
states exactly where each result stands.

## What shipped

- **Compare panel** (toolbar Compare), an
  eighteenth mode of the batch-23 links panel with
  the same pin honesty (document + content revision
  + selection at open, re-pinned after each act; a
  stale act refuses with the reason and changes
  nothing; Esc closes). The version list reads only
  for this mode. Reload re-snapshots the list
  without closing, keeping the typed label, path,
  and author and the settings — like Recount, it is
  deliberately not pin-gated, because it is how a
  stale panel recovers, and it edits nothing.
- **Version snapshots**: label the document as it
  stands and Save version (Enter in the label
  field). Snapshots live in the session only —
  they are not written into the document file, and
  opening another document starts with none. The
  engine keeps at most fifty; past that the oldest
  drops and the save status says so. Saving is not
  an edit: no undo step, no dirty flag, no revision
  bump — pinned by test. The list pages eight at a
  time (Previous / Next, PageUp / PageDown) with
  absolute indices, so every snapshot stays
  reachable.
- **Restore** beside each version replaces the
  whole document with that snapshot as one
  unsaved, undoable edit — Undo returns to the
  document as it stood, and the snapshot list
  itself stands unchanged. Each Restore button
  captures the whole row it was painted beside —
  the handler never re-resolves an index against
  the panel's current list, which would hand the
  check whatever snapshot now stands there. The
  captured row is verified against the list as
  it now stands before anything runs — by a
  stable snapshot id and list generation the
  bridge stamps on each row, not by index,
  label, and date alone: the
  engine stamps whole seconds, so two snapshots
  under one label in one second are twins on
  those fields, and the fifty-cap eviction shifts
  every index. A stale row therefore refuses
  (Reload shows the list as it is) instead of
  restoring the twin that slid into its place,
  and a list changed outside the panel — cleared
  by a new-document compare, say — stales every
  row shown before it.
  A protected document refuses through the engine
  (restoring must not go around its protection);
  saving a snapshot only reads, so protection does
  not refuse that.
- **Compare** takes this document, unsaved changes
  included, as the original and a revised `.docx`
  or `.md` file on disk (typed path or Browse…,
  which only fills the path) as the revised
  document. Differences stand as tracked
  insertions, deletions, and formatting changes,
  labelled with the author field (prefilled from
  the session author; blank means the session
  author), ready for the Changes panel to accept
  or reject. A PDF or any other format is refused
  before the engine sees it, like Open; a missing
  or unreadable file refuses with the document,
  its versions, and its path untouched.
- **Only honoured settings stand as toggles**:
  Formatting, Case changes, White space, Footnotes
  and endnotes, and Character level (word level by
  default). Tables are always compared. Moves,
  comments, headers and footers, text boxes, and
  fields are not compared by the engine yet, so
  the panel names them in its note instead of
  offering checkboxes that change nothing. The
  footnotes toggle governs the note text; a note
  marker present on one side only still differs in
  the body. Character level falls back to word level in
  paragraphs over 2000 characters; when it does —
  or when a table cannot be compared cell by
  cell — the status states what was not compared.
- **Show changes in**: a New document (the
  default, as in Word) or the Original document.
  New is untitled — Save As names it, Ctrl+S can
  never overwrite the original file with the
  comparison, and the saved versions clear with
  the original they belonged to. Original stands
  in this document unsaved, Undo returns, and the
  versions stand. The choice's status states the
  consequence before Compare runs. Undo after a
  new-document compare restores the pre-compare
  content but stays untitled.
- **Screenshot fixture**: `WC_SHOT=1
  WC_DEMO_BATCH36=1` scripts a closing paragraph
  saved as a version, edited, and saved again,
  with the compare panel open listing both
  snapshots (fixture-only harness, same guards as
  every demo flag).

## Known gaps

- No Combine: the engine's `review.combine` runs
  the same comparison, so a Combine button would
  claim a distinction this frontend cannot show.
- No "show changes in the revised document": in
  this frontend that result also lands untitled,
  indistinguishable from New, so it is not offered
  as a separate outcome. No comparing two other
  files against each other — the original is
  always this document.
- Versions are manual and session-only: no
  automatic version history, no snapshots in the
  file or beside it, no rename or delete for a
  snapshot, and no compare-against-a-version —
  restore (then Undo) is the way back.
- Moves, comments, headers and footers, text
  boxes, and fields are not compared (above);
  accepting or rejecting compare results is the
  Changes panel's body list, with its own stated
  limits (`docs/TRACK-CHANGES.md`).
- Screenshot is Xvfb/lavapipe, not real-display
  proof. Alpha HOLD #6 (real display/GPU) and
  #11 (IME) unchanged.
