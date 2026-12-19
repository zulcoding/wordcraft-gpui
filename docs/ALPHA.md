# Wordcraft GPUI v0.1.0-alpha — notes

Native GPUI thin frontend for wordcraft-engine. Alpha: honest
limits, no daily-driver claim.

## Works
- Open .docx (primary) or Markdown (.md/.markdown),
  native-glyph rendering + hybrid raster slots
- Click/drag selection (double-click word, triple-click
  paragraph, unit-wise drag; Ctrl/Alt/Cmd click, drag, and
  scroll act nowhere, batch 142; Shift+wheel and
  trackpad horizontal delta scroll horizontally
  when zoomed past fit, clamped at both page
  edges, batch 159 (batch 154 acted nowhere),
  and caret reveal (navigation, Find Next,
  zoom step/fit by keyboard or toolbar, and
  editing — typing, Enter, Backspace/Delete,
  cut/paste, undo/redo by keyboard or toolbar —
  and formatting: B/I/U, alignment, style,
  list, indent, font by keyboard or toolbar,
  and panel applies that edit at the caret —
  applying a spelling suggestion, adding a
  comment; reply/edit/resolve/delete keep
  the reading position; links applies that
  edit or move nothing at the caret — already
  at a bookmark/heading/finding, no link or
  table of contents, bookmark delete, TOC
  update/remove, generated-list/field
  updates, document properties, citation
  style, mail-merge setup/preview/finish,
  print markup/export — keep it too,
  batch 169; page setup — margins,
  orientation, columns — is document-wide
  and keeps it too, batch 171; themes,
  templates, building-block save/delete,
  AutoCorrect, options, macro
  delete/define/record, version save, and
  source save/remove keep it too,
  batch 173; document-wide view toggles —
  Alt+F9 field codes, Design Mode — keep
  it too, batch 175; Find with no match —
  open, step, query change, Replace and
  Replace All with nothing to replace —
  keeps it too, batch 176; a replace error
  whose act may have landed reveals by
  explicit outcome state, never by matching
  the error text, batches 177-178; an
  empty-history undo/redo from a panel, the
  find bar, or the document keeps it too,
  batches 179-180; a zoom step at the
  50%/200% bound and Fit width while
  already fitted change no zoom and keep
  it too, batch 181; stepping out of Fit
  width at the 50%/200% bound still leaves
  fit mode and reveals, batch 182; an
  indent/outdent at a list level boundary
  (floor and ceiling) and Shift+Tab outside
  a list or table land nowhere and keep it
  too, batches 183-184; re-applying the
  alignment, font family/size/color, or
  paragraph style already standing changes
  nothing and keeps it too,
  batches 185-186/191-192 (Normal over a
  numbered list item clears its numbering
  and still reveals); re-applying
  the picture width or alt text already
  standing, or restoring an already-original
  picture size, changes nothing rendered and
  keeps it too, batches 187-188; re-selecting
  the table cell, row, column, or table
  already selected changes neither content
  nor selection and keeps it too,
  batches 189-190; shrinking the font at
  the 1pt floor or growing it at the
  1638pt ceiling lands nowhere and keeps
  it too, batches 193-194; re-applying
  the link address a selection already
  carries, with its own display text,
  changes neither content nor selection
  and keeps it too, batches 195-197; walking to the next/previous field when it wraps onto the one field already selected moves nothing and keeps it too, batches 198-199; re-applying standing form properties or list entries changes no control state and keeps it too, batches 200-201; choosing the list entry already chosen or setting the date already standing changes no control state and keeps it too, batch 202; replacing an equation with its standing linear text or setting a field's standing code changes nothing rendered and keeps it too, batches 203-204; index Mark All with no unmarked match marks nothing and keeps it too, batches 205-206; re-inserting the standing table of contents or index with the same settings changes nothing rendered and keeps it too, batches 207-208)
  follows the pan so the target reappears,
  batches 159-165/167-174 (an orientation
  change that shrinks the page clamps the
  offset to the new extent, batch 172);
  a refused edit, format,
  suggestion, or comment (e.g. in a protected
  document) keeps the reading position and
  reports its reason, batches 163/166/167;
  modified clicks on controls
  act nowhere, batch 143; right/middle/navigate clicks act
  nowhere and keep exact focus, batch 144 — no context menu
  or autoscroll yet; releasing such a button after a
  modifier-only key still restores that focus, batch 145;
  a plain drag released over the toolbar after a
  modifier-only key ends cleanly, batch 146; a
  plain or Shift click in the grey canvas area
  around the page — below, beside, or in the gap
  between pages — dismisses menus only and keeps
  an open panel draft — comments, picture, page
  setup, links, and changes — batch 147/148/151/153/155/156/157/158;
  a grey press also cancels a stale drag and a
  grey click keeps the find bar's saved
  selection, batch 149/150; dragging from the
  page past its edge still extends the selection),
  keyboard navigation, ordinary
  typing, plain clipboard, B/I/U, paragraph alignment,
  undo/redo
- Rich font formatting from the toolbar: separate Latin
  (also complex-script) and East Asian (`w:eastAsia`)
  family dropdowns — each lists that slot's document
  fonts first, then every available family (deduplicated
  per menu, so a family used only in the other slot is
  still offered in this one), and picking
  in one targets only that slot (except Word's rule that
  picking an installed East Asian face as the Latin
  family also sets the East Asian slot) — size dropdown
  (Word's size list) with A−/A+ stepper (Ctrl+Shift+, /
  Ctrl+Shift+.), and a named color palette with Auto;
  mixed selections show "Mixed" with no active entry
  (the East Asian button shows "Mixed/unset", since the
  engine does not distinguish a mixed East Asian slot
  from an unset one, and an unresolved East Asian theme
  slot is marked "(fallback)"), a caret inside a word
  formats that whole word while a caret between words
  (or in an empty paragraph) sets the pending format
  typed text inherits, and protected documents refuse
  outside editable regions with the reason in the status bar.
  A B/I/U, font family/size/stepper/colour, alignment, or
  paragraph-style act the guard refuses asks for that
  refusal before anything runs (batch 85), so it also
  leaves the AutoCorrect continuation at the caret
  standing — the lowercase-`i` reversal behind an
  auto-capitalised `I ` survives it, the Backspace after
  it still restores `i`, and a seeded redo stack stands
  through those refusals untouched, Redo still applying
  exactly the undone edit
- Table editing from the toolbar Table panel: a 6×8
  hover/click insert picker (label states the size a
  click inserts; larger tables grow by inserting rows /
  columns), Row Above/Below, Column Left/Right, Delete
  Row/Column, and Select Cell/Row/Column/Table — disabled
  honestly when the caret is not in a table, with the
  panel stating the caret table's size and cell by grid
  column (a merged cell shows its whole column range).
  Tab moves to the next cell selecting its content
  (adding a row after the last cell) and Shift+Tab to
  the previous cell, winning over the list rule inside
  a cell; pure cell navigation adds no undo step and
  does not clear redo, and Tab away and Shift+Tab back
  does not resurrect formatting Backspace carried in
  the cell left (batch 65, pinned by typed style).
  Tab/Shift+Tab and every table
  panel action scroll the caret into view, so a table
  pages away never leaves its result off-screen.
  Whole-cell selections shade the picked cells (empty
  cells included, never the cells between a
  column selection's corners). Protected documents refuse
  table inserts and structure edits outside editable
  regions with the reason in the status bar; navigation
  and cell selection still work there. A Tab /
  Shift+Tab the guard refuses (batch 75) asks for
  that refusal before anything runs, so it also
  leaves the AutoCorrect continuation in the cell
  standing — the lowercase-`i` reversal behind an
  auto-capitalised `I ` survives it, and the
  Backspace after it still restores `i`. The table
  insert and the Row/Column insert/delete acts the
  guard refuses do the same (batch 84), and a
  seeded redo stack stands through those refusals
  untouched, Redo still applying exactly the
  undone cell edit
- Heading styles (Normal, H1–H3) and bullet/numbered lists
  with indent/outdent levels from the toolbar and keyboard
  (Ctrl+Alt+1/2/3, Ctrl+Shift+N/L, Ctrl+M / Ctrl+Shift+M);
  Enter continues a list, Enter on an empty item exits it.
  A protected or formatting-limited toggle, indent, or
  outdent asks for the guard's refusal before anything
  runs (batch 75), so it also leaves the AutoCorrect
  continuation at the caret standing — the lowercase-`i`
  reversal behind an auto-capitalised `I ` survives it,
  and the Backspace after it still restores `i`
- Find & replace bar (Ctrl+F / Ctrl+H, toolbar Find):
  literal query with match count, next/previous (Enter /
  Shift+Enter, buttons), every match highlighted with the
  current match in orange, Match Case (Aa) toggle, Replace
  and Replace All (one undo step) through the engine
  commands; protected documents only change inside editable
  regions and the bar says how many actually changed. The
  answers' counts are held exact (batch 94): a missing or
  mistyped `replaced`/`remaining` count is never reported
  as zero changed — the bar says the act may have landed
  and to check the document, and the mutation is booked
  conservatively so a landed replace keeps its revision,
  dirty flag, and autosave; a real zero the engine sends
  stands. That branch is proven against an act that
  actually landed (batch 95, test-only fault injection:
  booking, Replace All collapse, and match refresh
  exact), and a replace error syncs the bar's match
  status beside the message instead of leaving the
  pre-act count standing until a repaint. Enter in the
  replacement field replaces one match per deliberate
  press — a held Enter's key-repeat never replaces a
  second match (batch 100, as in the comments and links
  panels; batch 101 pins it exact against three
  identical seeded matches — current-match index and
  selection range asserted before/after the held repeat,
  the fresh press's replaced occurrence read back in
  place); Enter in the query field only steps to the
  next match, so its repeat still steps. The picture
  and page-setup panels submit the same way (batch
  102): a held Enter there re-applies no width, alt
  text, margins, or column space — one deliberate
  press, one submit, in every panel field. Toggle
  chords flip the same way (batch 103): Ctrl+B/I/U,
  Ctrl+Shift+L bullets, Ctrl+Shift+E track changes
  (document and changes panel), the Insert overtype
  switch, and Alt/Shift+F9 field-code view (document
  and fields panel) flip once per deliberate press —
  a held chord's key-repeat never flips the state
  back, so the outcome never rests on repeat-rate
  parity; typing, paste, undo/redo, zoom, and indent
  still repeat while held, as in Word. Note chords
  insert the same way (batch 104): Ctrl+Alt+F/D insert
  one footnote/endnote per deliberate press — a held
  chord's key-repeat stacks no second note at the
  caret, in the note or back in the body (batch 105).
  Save chords are deliberate too (batch 106): held
  Ctrl+S rewrites nothing, held Ctrl+Shift+S stacks
  no Save As dialogs (prompt-count pinned, batch 107). Held alignment/style set chords apply once (batch 108, exact-value oracle batches 109-110). Panel-open and mode-switch chords are deliberate too (batch 111): a held Ctrl+K/P/F9, Shift+F7, Alt+Shift+X/I, Alt+=, Alt+F8, Ctrl+Shift+F5/G, Ctrl+Alt+M, or Ctrl+F/H opens nothing, switches no mode, re-captures no panel over typed fields, and resets no find field; F9 Update Fields likewise runs once per deliberate press, so a held repeat bumps no revision or autosave counter — pinned with the Links and Fields panels focused too (batch 112): held F9 leaves the stale field result, status, mode, and typed draft standing, fresh F9 refreshes the result with exactly one revision bump. Navigation repeats (F7 next issue, Alt+F1 field walk, F3, arrows) still repeat while held — pinned exact (batch 117): held Right/Shift+Right walk and extend per repeat, held F7 steps from the first misspelling to the second by exact range, held Alt+F1 walks AUTHOR to PAGE and wraps back, each step pinned by exact selection range and selected-field identity rather than a status substring (batch 118), and held F3/Shift+F3 step and wrap between matches, revision unmoved throughout. Copy/cut with a collapsed caret refuse without touching the system clipboard (batch 113): a held Ctrl+X repeat after a fresh cut, and held/fresh Ctrl+C at a caret, preserve the copied/cut text, revision, and undo state exact — with the exact caret/selection byte range pinned, not just the selected text, so a collapsed caret cannot secretly navigate and Undo must restore the exact cut range (batch 114). Repeat-by-design chords still act on every held repeat (batch 115): zoom steps, paste inserts, undo/redo walk history, font-size and indent step per repeat, and held select-all is idempotent — the deliberate-submit rule never swallows them. Held indent/outdent pin the effective paragraph-indent geometry, not just the revision: two held Ctrl+M steps move the paragraph start further each time and held Ctrl+Shift+M restores the first indent level exactly, so an outdent misrouted to indent cannot pass on a revision bump alone (batch 116). Collapsed copy/cut refuse in panel fields too (batch 119): fresh or held Ctrl+X/Ctrl+C at a collapsed caret in the find, comments, links, page-setup, or picture field leaves the field text, caret, and clipboard exact — a collapsed cut never eats the character before the caret — while a real selection still cuts exactly — and a real find-query cut clears the seeded results, current match, and highlight rects without editing the document or moving its selection (batch 120).
  Esc closes, restores the pre-open selection and scrolls it
  back into view, and returns focus to the document.
  Returning does not resurrect formatting Backspace had
  carried at the restored caret once the caret has been
  elsewhere — a move-only Accept/Reject onto a tracked
  change drops the carry the same way (batch 66, pinned
  by typed style). A search with no match moves nothing
  and keeps formatting carried at the caret, shown
  header or not: the all-story count runs on a scratch
  session, never by parking the live caret (batch 66,
  pinned by typed style).
  Highlights and next/previous cover the body text;
  Replace All follows the engine across headers, footers,
  footnotes, endnotes, and text boxes, and the bar states
  that exact all-story total before the click whenever it
  exceeds the body count. No
  whole-word/regex/wildcard options in the bar yet, and
  `^p`-style codes are literal text. A no-op query
  edit (backspace at its start, delete at its end,
  empty paste) re-runs nothing and moves no match
  (batch 121); the caller effects are pinned too
  (batch 122): an empty first-line paste in the
  Figures/Print field keeps the label choice / page
  range standing while a real paste flips it to the
  custom label / Custom pages, and a real query edit
  refreshes the results, current match, selection,
  and highlights. Panel paste line breaks are exact
  (batch 123): a CRLF paste into the comments field
  joins lines with one space (not two), a breaks-only
  paste there inserts nothing at a collapsed caret,
  and a lone CR ends the links field's first line;
  adjacent or mixed breaks each keep their own
  separator space, and literal spaces in a comments
  paste stand exact (batch 124). The same policy
  covers every panel (batch 125): a find paste joins
  lines with one space instead of fusing the words,
  and page-setup/picture-width fields keep the
  first line only, so a numeric paste never fuses
  into a different value. A real find paste re-runs
  the search too (batch 126): pasting into a matched
  query until it is absent clears the results,
  current match, and highlights without editing the
  document or moving its selection. Links-panel
  prose fields join pasted lines the same way
  (batch 127): link display text, caption text,
  index entries, authorities citations (batch
  128), source/property prose, and the AutoCorrect With
  phrase keep every line with one space per break,
  while single-value fields (address, name, print
  range, AutoCorrect Replace — a single token)
  keep the first line only — the reused Text field
  is classified by mode, so display text joins
  and the page range does not. Picture alt text
  joins the same way (batch 129); the picture
  width beside it keeps its first line only.
  Word chords work in every panel field (batch
  130): Ctrl+Left/Right move by word (Shift
  extends), Ctrl+Backspace/Delete delete a word
  or the selection, held repeats keep acting,
  and at the field boundary they change nothing.
  Only plain Ctrl is a word chord: Ctrl+Alt and
  platform-only chords change nothing.
  A boundary word-delete in Find does not re-run
  the search or reset the current match (batches
  131-132, sentinel-pinned refresh boundary).
  Word chords also route to the links field while
  the panel is open but the document holds focus
  (batches 133-134), never editing behind it.
  Ctrl+Right from a word start lands on the next
  word, never past the field end (batch 134).
  Typing and field chords likewise route to the
  comments draft while its panel is open but the
  document holds focus; Tab and the F9/Alt+F1
  field keys are swallowed by the panel instead
  of editing behind it, and other editing chords
  wait for Esc (batch 135). Only the exact
  Find (plain Ctrl+F), zoom, and comment
  (Ctrl+Alt+M) chords act past the open panel —
  Ctrl+Alt+F inserts no footnote behind it and
  the draft stands. The changes and links
  panels share that exact-modifier guard while
  the document holds focus (batch 136):
  Ctrl+Alt+F clears neither panel and inserts
  no footnote, the changes panel's Save,
  undo/redo, copy, and Track Changes extras
  take no Alt, and Alt variants of the field
  chords route nowhere — they wait for Esc.
  Ctrl+Alt+M likewise waits for Esc while the
  links panel holds unapplied field edits,
  instead of switching to comments and losing
  them; it still refocuses comments and
  switches from the draft-free changes panel.
  The picture and page-setup panels likewise
  route typing and field chords to their fields
  while open with the document focused, and
  share the exact-modifier guard (batch 137):
  Ctrl+Alt+F clears neither panel and inserts
  no footnote, Ctrl+Alt+M waits for Esc over
  their unapplied fields, and no edit lands
  behind either pin. Only plain Enter applies
  a field — Alt+Enter and Shift+Enter commit
  nothing (batch 138 pins the exact applied
  margin/alt values read back from the model).
  The same exact-modifier rule holds inside a
  focused panel (batch 139): Ctrl+Alt+X/V/A/Z/S
  cut, paste, select, undo, and save nothing,
  Alt+Backspace/Tab/Escape edit, cycle, and
  close nothing, Alt+Enter and Shift+Enter
  submit no comment, link, or replacement, and
  Ctrl+Alt/Shift+F/H never re-open Find over
  its own fields — while the plain chords and
  the links panel's own Alt chords still act.
  Shift variants are exact too (batch 140):
  Ctrl+Shift+A/C/X/V select, copy, cut, and
  paste nothing in a field panel or the
  document, Ctrl+Shift+B/I/U/Y and the
  Ctrl+Alt variants of the plain document
  chords (including Save, undo/redo, and
  alignment) act nowhere, and assigned Shift
  chords (Save As, redo, bullets, Track
  Changes) still act. Named keys are exact
  too (batch 141): Ctrl/Alt/Shift+Backspace,
  Delete, and Enter edit nothing in the
  document, Ctrl/Alt+Tab inserts nothing,
  Shift+Escape closes no panel, field, or
  find bar, Shift+Backspace/Delete edit no
  panel field, and document navigation takes
  exactly its assigned modifiers.
  Plain
  Ctrl+Z/Y in a panel is document undo/redo by
  design, not field undo, and can stale the pin.
  The non-command panel chords — F7 / Shift+F7,
  Shift+F10, Alt+Shift+X/I, Alt+=, Alt+F8 —
  likewise wait for Esc while any panel
  (comments, links, picture, page setup,
  changes) is open with the document focused,
  instead of opening the links panel over the
  draft, moving the selection, or raising
  suggestions (batch 152); with no panel open
  they still act, and inside the focused links
  panel only its own existing mode shortcuts
  (Shift+F7, Alt+Shift+X) still act.
- Atomic save (tmp + fsync + format-magic check + rename),
  first-overwrite `.bak`, Save As, unsaved guard on
  Open/close. `.docx` is the primary, lossless format and
  the Save As default; Markdown opens and saves as a
  working format but is lossy (fonts, colors, underline,
  page setup, headers/footers, protection do not survive)
  — every Markdown save (Save As and Ctrl+S alike, per
  revision) and every PDF export show a lossy warning row
  that must be confirmed explicitly, bound to the exact
  document state warned about; nothing is written and the
  recovery copy is not cleared before that consent. Export
  PDF (toolbar) writes a fixed-layout copy through the
  engine's PDF writer; it never becomes the document's
  path, never clears dirty, and PDFs cannot be opened
  back. Other formats are refused honestly; GPUI's path
  prompt has no extension filter, so the dialog filter is
  the suggested name + label + post-pick validation
- Autosave recovery copy (30s / 50 edits, 2s idle) beside the
  document; recovery is offered on open, never silently applied
  or written over the original
- Performance (batch 15): scene-cache hits skip draw
  extraction, the hybrid-element banner scan and the word
  recount are deferred to idle (banner shows scan progress,
  status bar stale-marks the count with `~`), pure
  navigation never relayouts — headless 46-page bench and
  audit in `docs/PERF-A11Y.md` (shared-VM CPU only, no
  real-display claim)
- Accessibility (batch 15): F6 focuses the toolbar, Tab
  moves, Enter/Space activates, Esc returns to the document,
  visible focus ring, every control has an accessible name
  + tooltip + shortcut, WCAG AA contrast-tested palette,
  Ctrl+= / Ctrl+- / Ctrl+0 zoom; accesskit tree populated
  (document text = caret-paragraph description only, real
  screen-reader verification still owed)

## Known limits
- IME composition deferred (#11): ordinary typing only; provenance
  is not provable at the pinned GPUI boundary — see
  `docs/IME-PROVENANCE.md` (incl. the X11/XIM typing-loss gap)
- Real-display GPU/VRAM + typing latency unverified (#6/#11)
- Unsupported elements render as hybrid raster and are reported
  in the alpha banner; editing them is not supported
- Interop is .docx (primary) + Markdown + PDF export only;
  no .txt/.html/.rtf/.odt open or save in this frontend,
  and no PDF import
