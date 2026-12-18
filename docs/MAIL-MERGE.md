# Mail merge (batch 29)

A mail merge panel in the GPUI frontend, on the
engine's own commands (`mailings.start` /
`mailings.recipients` / `mailings.insertField` /
`mailings.addressBlock` / `mailings.greetingLine` /
`mailings.rules` / `mailings.preview` /
`mailings.goToRecord` / `mailings.findRecipient` /
`mailings.finish`). No recipient parsing, field
placeholder or preview results, address/greeting
composition, rule evaluation, or merged-document
building is reimplemented in the bridge or shell:
those are the engine's.

The kind, recipient list, and preview record live
in the engine session, not the document. Reopening
the template starts with none of them; the panel
note and heading say so instead of implying the
list travels with the file.

## What shipped

- **Mail merge panel** (toolbar Merge), an eleventh
  mode of the batch-23 links panel with the same pin
  honesty (document + content revision + selection
  at open, re-pinned after each apply; a stale apply
  refuses with the reason and changes nothing; typing
  edits the field, never the document behind it; Esc
  closes; Save and undo/redo still act). The heading
  names the kind (or that none is started), how many
  records merge of how many the list holds, the
  previewed record, the distinct recipient columns
  the document reads (body, headers, and footers:
  direct merge fields plus the column each `IF` /
  `NEXTIF` / `SKIPIF` rule tests), and which of
  those the recipient list cannot fill. Column
  matching is the engine's: case-insensitive,
  underscores for spaces only when unambiguous, so
  an ambiguous name stands unknown instead of
  guessed.
- **Start**: Letters, Directory, or Normal. The
  engine's other kinds (e-mail messages, envelopes,
  labels) are reported as they stand if another host
  set them, but finishing them here refuses — this
  frontend does not wire those surfaces, and
  finishing them as letters would be a false claim.
- **Select recipients**: a file picker pinned like
  the picture picker (a document or selection that
  moved while it was open refuses the landing).
  CSV/TSV/text and spreadsheet workbooks
  (`.xlsx`/`.xlsm`/`.xls`/`.ods`) parse in the
  engine, with its limits. A workbook with several
  sheets loads nothing and offers its sheets in the
  panel (first twelve shown, the rest counted, not
  hidden); picking one loads that sheet and the
  status names it. A loaded list rewrites the merge
  fields' shown results, so the content revision
  moves with it. In a protected document the list
  still loads — session state — and the shown
  results stay as they were, as the engine leaves
  them; preview then refuses there. A non-UTF-8
  recipients path refuses before any command runs:
  the engine command takes a JSON string, and a
  lossy conversion could load a different list
  than the one picked.
- **Insert fields**: the named field (Enter does
  this), a recipient-field row (first twelve shown,
  the rest counted; type the name for those), the
  address block, the greeting line, the next-record
  rule, and the record-number field. Insert replaces
  the selection, as Word does, and the panel note
  says so; the status is what the inserted field
  shows, read back from the exact field object the
  insert put there, never a neighbour. Empty, over
  200 characters, and control characters refuse
  before any command runs, selection intact. A name
  the list cannot fill still inserts — check-errors
  and the heading name it — and inserting inside a
  generated list's entries, or a selection crossing
  one, refuses (the next update would delete it). A
  protected insert's guard refusal is asked for
  before anything commits (batch 74), so it also
  leaves the AutoCorrect continuation at the caret
  standing: the lowercase-`i` reversal behind an
  auto-capitalised `I ` survives a refused field,
  address-block, greeting-line, and rule insert, and
  the Backspace after them still restores `i`. A
  refusal past the guard still rolls back to the
  snapshot, and the engine clears the continuation
  there.
- **Preview Results**: toggle, First / Previous /
  Next / Last, and Find recipient by record text.
  Preview rewrites field results in the document, so
  it is an edit the engine checkpoints — undo steps
  back through it and restores the preview record
  standing then (the engine's snapshots hold the
  document only, so the bridge mirrors the record
  per history position; redo restores it again, an
  ordinary edit's undo keeps the record it was made
  under, and undoing across a recipients reload
  re-shows the restored record from the list that
  stands), so the body, the heading, and a
  current-record Finish always name one recipient.
  A protected document refuses it, navigation,
  find, insert, and finish alike.
  Navigation clamps at the ends and reports the
  record that stands; a find with no match changes
  nothing.
- **Check for errors**: every column the document
  reads, rule columns included, against the
  recipient list, said plainly, with the record
  count — or that no list is selected yet.
- **Finish & Merge to file**: all records, or only
  the current one, into a new `.docx` the user picks
  (letters separated by page breaks, a directory
  without; header/footer merge fields merge per
  letter). This shell holds one document, so
  finishing into a new open document would hide the
  template — the file is the honest surface, the
  template and its path stand exactly as they were,
  and the template's own file is refused as the
  target. Finish refuses before writing anything
  when no kind is started, the kind is one not
  finished here, there are no recipients, the
  document holds no merge field, a column the list
  cannot fill — a direct field or the column an
  `IF` / `NEXTIF` / `SKIPIF` rule tests — would
  blank or compare against empty silently (named
  in the refusal), or the target path is not
  UTF-8 (a lossy conversion could write a
  different file than the one picked). A `SKIPIF`
  that drops every record finishes with zero
  merged and the status says so; the file holds
  the empty merged document.
- **Screenshot fixture**: `WC_SHOT=1
  WC_DEMO_BATCH29=1` scripts a letter with greeting,
  city, and first-name fields, letters started, a
  two-record list from the fixture's own CSV text,
  and Preview Results on record 1, with the mail
  merge panel open (fixture-only harness, same
  guards as every demo flag).

## Known gaps

- No e-mail merge, envelopes, or labels (the engine
  has the commands; this frontend does not wire
  them, and Finish refuses those kinds rather than
  dressing them as letters). No `IF` / `SKIPIF` /
  `NEXTIF` rule insert — they need a field, a
  comparison, and texts this panel does not collect;
  such fields already in a document still preview
  and finish by the engine's rules, with a rule
  column the list cannot fill refusing Finish.
  No recipient filtering, sorting, editing, or
  match-fields UI, and no highlight-merge-fields
  painting. Finish
  writes a file only; it does not open the merged
  document, print it, or send it.
- Screenshot is Xvfb/lavapipe, not real-display
  proof. Alpha HOLD #6 (real display/GPU) and #11
  (IME) unchanged.
