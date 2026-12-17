# Print (batch 30)

A print panel in the GPUI frontend, on the engine's
own print plan (the bytes behind `file.printPdf`)
and `file.printMarkup`. No page-range parsing,
parity filtering, collation, imposition, paper
scaling, or PDF writing is reimplemented in the
bridge or shell: those are the engine's. The bridge
writes the engine's bytes with the same atomic write
and first-overwrite `.bak` as a PDF export, which
the engine command's own file write does not do.

This frontend prints to a PDF file. No printer,
duplex, tray, or system print dialog is wired, and
the panel says so instead of dressing a PDF up as a
printout.

## What shipped

- **Print panel** (toolbar Print, Ctrl+P), a twelfth
  mode of the batch-23 links panel with the same pin
  honesty (document + content revision + selection
  at open, re-pinned after each apply; a stale click
  refuses with the reason and changes nothing; typing
  edits the custom-pages field, never the document
  behind it; Esc closes; Save and undo/redo still
  act). The heading names the page count and caret
  page in the job's print layout, where the
  selection stands (or that none does), whether
  Print Markup is on, and that unsaved changes
  print as they stand and stay unsaved. The print
  layout, not the screen (Dot PR #62): hidden text
  shown on screen by its formatting mark, field
  codes, and tracked deletions the job leaves out
  move the screen pagination, while Current,
  Selection, and a typed custom range all resolve
  against print pages — the indication stands
  there too, read under the same Print Markup
  choice the job carries, and re-read under the
  new choice when the toggle flips.
- **Pages**: All, Current page, Selection pages
  (every page the selection touches; at a collapsed
  caret the button says "caret page" instead of
  claiming a selection), or Custom pages typed like
  `1-3, 5` (open ends `8-` / `-3` allowed). The
  engine parses the range, sorts it into document
  order, and drops repeats. The field is read only
  for Custom; clicking it chooses Custom so typed
  text is never ignored behind another range. Enter
  prints to PDF. Current page is the caret (focus)
  page — the heading's caret page — even when a
  selection spans pages away from it: a forward
  selection over pages 2–3 prints page 3 as
  Current and 2–3 as Selection, a reverse one
  prints page 2 as Current and the same 2–3 span.
  The engine's own `current` resolves to the
  ordered span's first page, so the bridge reads
  the caret page in the job's print layout (markup
  as chosen, so repagination cannot move the
  page's identity) and sends that page explicitly;
  everything else about the job stays the
  engine's.
- **Odd/even filter** after the range; a filter
  that leaves no page refuses and writes nothing.
- **Copies** 1–999 by stepper, collated
  (`1,2,3 1,2,3`) or not (`1,1,2,2,3,3`). Copies
  outside 1–999 refuse in the bridge — the engine
  would clamp silently, and a clamped job dressed
  as the one asked for would be a false claim. The
  engine's 5000-page job cap still refuses whole.
- **Pages per sheet**: 1/2/4/6/9/16-up, Booklet, or
  Booklet (reverse), imposed by the engine on the
  PDF only; the document's page setup never moves.
- **Paper**: document size, or scale every page to
  one of the engine's twelve standard papers
  (Letter, Legal, Executive, A3, A4, A5, B4 (JIS),
  B5 (JIS), Tabloid, Statement, Envelope #10,
  Envelope DL), cycled by one button that always
  names what stands. Scaling is the PDF's; the
  document keeps its size. A paper outside the list
  refuses in the bridge before the engine runs.
- **Print Markup**: comments and tracked changes
  print (balloons beside each page). The toggle is
  the session preference (`file.printMarkup`), so
  later PDF exports and print jobs start from it, as
  in Word; it is not part of the document — no undo
  step, no dirty, no content revision. Markup can
  repaginate the job, so the heading counts the
  print layout under the choice as it stands and
  the status reports the distinct pages and copies
  the engine actually chose, never the panel's
  guess.
- **Print to PDF…**: a save picker pinned like the
  merge finish picker, with the settings captured at
  the click (a change while the picker is open does
  not silently become the job; a document or
  selection that moved refuses the landing). Like an
  export, printing is not a save: path, name, dirty
  flag, edit counters, and recovery copies stand, a
  protected document prints (protection guards
  editing, not reading), and the document's own file
  and recovery copies are refused as targets. A
  custom range that is empty, over 500 characters,
  or carries control characters refuses before the
  engine runs; a page that does not exist or a
  backwards range refuses in it — either way nothing
  is written.
- **Screenshot fixture**: `WC_SHOT=1
  WC_DEMO_BATCH30=1` scripts three pages with a
  comment on the first and Print Markup on, with the
  print panel open, a custom range typed, and two
  collated copies chosen (fixture-only harness, same
  guards as every demo flag). Nothing prints.

## Known gaps

- No physical printing: no printer choice, duplex,
  tray, orientation override, or system print
  dialog. The PDF is the honest surface until a host
  print flow is wired.
- No strict export check (`file.strictReport`) and
  no page-image (PNG) export; a character that
  cannot be drawn or a missing picture is the
  engine PDF writer's behavior, not preflighted
  here. No print preview beyond the document view
  itself, and no copies field to type into (stepper
  only, 1–999).
- Screenshot is Xvfb/lavapipe, not real-display
  proof. Alpha HOLD #6 (real display/GPU) and #11
  (IME) unchanged.
