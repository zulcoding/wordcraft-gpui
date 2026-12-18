# Fields (batch 31)

A fields panel in the GPUI frontend, on the engine's
own field commands (`insert.field`, `fields.selected`
/ `next` / `previous` / `toggleCode` / `setCode` /
`lock` / `unlock` / `unlink`, `view.fieldCodes`).
No field result, update rule, or selection rule is
reimplemented in the bridge or shell: those are the
engine's. The bridge validates the typed code and
refuses the generated lists their own panels own.

Form content controls — check boxes, drop-downs,
date pickers (the engine's `developer.*`) — have
their own panel since batch 32 (see
[FORMS.md](FORMS.md)); this panel does not dress a
field up as a form.

## What shipped

- **Fields panel** (toolbar Fields, Ctrl+F9), a
  thirteenth mode of the batch-23 links panel with
  the same pin honesty (document + content revision
  + selection at open, re-pinned after each apply; a
  stale click refuses with the reason and changes
  nothing; typing edits the code field, never the
  document behind it; Esc closes; Save and undo/redo
  still act). The heading counts the fields in the
  body — generated lists, captions, and
  cross-references included, because they are fields
  too — how many of those are locked, what the
  selection holds (one field named with its
  instruction, range/locked marked, or a count), and
  whether field codes are shown. Fields in headers,
  footers, notes, and text boxes are not in the body
  count; a selected one there is still named.
- **Insert**: page number, page count, date, time,
  author, title, file name, or section pages with
  one click, or a typed code (for example
  `DOCPROPERTY "ProjectName"`). Insert replaces the
  selection, and the engine updates the caret
  story's fields as it inserts, so the result stands
  computed, not as a placeholder (page fields are
  computed in the layout itself; their cached result
  may stand empty, as in Word). A typed code that
  is empty, over 4096 bytes, carries control
  characters, or would make a generated list
  refuses before anything runs. Inserting inside a
  generated list's entries, or with a selection
  crossing one, refuses — the next rebuild would
  delete the field with the old entries.
- **Set code** (Enter when a field is selected): the
  code field is prefilled with the selected field's
  instruction, and setting it re-codes that one
  field and updates its result in the same step, as
  the engine has it. Enter with none selected
  inserts the typed code instead. A generated
  list's field refuses re-coding here; its own panel
  (TOC, Figures, Index, Sources, Authorities) owns
  it. So does a field standing inside a generated
  list's entries — an entry's `PAGEREF` page number
  is ordinary by instruction but the list's by
  location, and its next update owns it. An ordinary
  `PAGEREF` in the main text re-codes freely.
- **Update fields** (F9, in the panel or the
  document): the batch-24 whole-document update —
  caption numbers, cross-references, table of
  contents, dates, properties — with its TOC
  preflight. Generated lists keep their own Update
  buttons; this never claims them.
- **Previous / Next field** (Alt+Shift+F1 / Alt+F1):
  select the neighbouring field in the caret story,
  wrapping around. Pure navigation: no dirty flag,
  no content revision, no undo step. A story with no
  fields refuses and the selection stands.
- **Toggle code** (Shift+F9) flips the selected
  simple fields between code and result; range
  fields keep showing their content, and a selection
  holding only range fields refuses instead of
  claiming a flip that cannot show. The flip is an
  undo step (the engine records it so), though the
  code flag itself never reaches the file.
  **Field codes** (Alt+F9) shows every simple
  field's code: a view preference — no undo, no
  dirty, no content revision — with the scenes
  refreshed, like the spellcheck toggle.
- **Lock / Unlock**: a locked field keeps its result
  when fields update. The button names the direction
  (Unlock when every selected field already stands
  locked) and the status reports the count the
  engine acted on. Locking a generated list is
  allowed, as in Word; its panel then says to unlock
  it before updating.
- **Unlink**: the selected fields become plain text
  — a simple field the text it shows, a range field
  its content without markers. Undo restores the
  field. A generated list in the selection refuses
  whole and nothing changes; remove it from its own
  panel. A field inside a generated list's entries
  (an entry's `PAGEREF`) in the selection refuses
  whole too, atomically — ordinary fields beside it
  in the same selection are not unlinked on the way
  to the refusal.
- **Protected documents** refuse insert, set code,
  toggle code, lock, unlock, and unlink outside
  editable regions through the engine guard, with
  the reason in the status bar; walking the fields
  and the code view still work there. Each act's
  guard refusal is asked for at the standing
  selection before anything runs (batch 78), so it
  also leaves the AutoCorrect continuation at the
  caret standing: the lowercase-`i` reversal
  behind an auto-capitalised `I ` survives it, and
  the Backspace after it still restores `i`.
  Update Fields refuses the same way, its guard
  refusal asked for before shared TOC text is
  split or anything runs (batch 75). A refusal
  past the guard still fails in the run (or rolls
  back to the snapshot, for Update Fields), and
  the engine clears the continuation there.
- **Screenshot fixture**: `WC_SHOT=1
  WC_DEMO_BATCH31=1` scripts a line with author,
  page, and page-count fields, the author field
  selected, with the fields panel open and its code
  prefilled (fixture-only harness, same guards as
  every demo flag).

## Known gaps

- No legacy form fields; form content controls
  are the batch-32 forms panel (see
  [FORMS.md](FORMS.md)).
- No field picker dialog with categories, formats,
  or switches beyond the typed code; no
  Ctrl+Shift+F9 unlink shortcut (the button is the
  surface), and no update-on-open/print setting.
- Screenshot is Xvfb/lavapipe, not real-display
  proof. Alpha HOLD #6 (real display/GPU) and #11
  (IME) unchanged.
