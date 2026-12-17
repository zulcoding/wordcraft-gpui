# Options (batches 44–49)

An Options panel in the GPUI frontend: the
proofing, editing, view, regional,
tracking, and save preferences of
Word's File › Options over the
engine's own `file.options`,
`view.paperColor`,
`view.textSmoothing`, and
`review.trackingOptions`. No preference logic
is reimplemented in the bridge or shell —
the settings are the engine's session
preferences, the bridge reads them directly
(reading mutates nothing and a protected
document still lists), runs exactly one
intent per command, parses the answer
strictly (every toggle, mark, the units
and region in effect), and holds each act
to the options and the whole preferences
record as they then stand. The host
persists the record between runs (batch
42, `docs/PREFERENCES.md`).

## What shipped

- **Options panel** (toolbar Options), a
  twenty-fifth mode of the batch-23 links
  panel with the same pin honesty (document
  + content revision + selection at open,
  re-pinned after each act; a stale click
  refuses with the reason and changes
  nothing — no preference state and no file
  bytes move — even after the toolbar
  Spellcheck toggle refreshes the open
  panel's snapshot without re-pinning it;
  Esc closes; Reload re-snapshots without
  the pin, keeping the section, and stays
  available on a stale panel like the other
  Reloads).
  Six sections, one at a time like
  AutoCorrect: **Proofing**, **Editing**,
  **View**, **Regional** (batch 45),
  **Tracking** (batch 46; colours and
  moves pages batch 47 — Marks, Colours,
  and Moves one at a time inside the
  section), and **Save** (batch 48).
  Proofing paints the custom-dictionary
  word field (batch 49) and Save the
  folder field: typing, Tab, and
  Backspace submit nothing in every
  other section and Enter reloads
  there, like Themes; in Proofing,
  Enter adds the word, in Save it sets
  the folder, and Tab stays in the
  field the section shown paints.
- **Proofing toggles**, each with a live
  consumer verified in the engine/layout:
  *Check spelling as you type* (the live
  view flag the layout proofs from; the
  saved copy follows it, and the toolbar
  Spellcheck toggle is the same preference —
  turning it on the toolbar refreshes an
  open Options panel's snapshot at once, so
  the panel never stands stale against the
  live flag and its next click reverses the
  act instead of repeating it),
  *Mark grammar errors as you type*, and
  the three spelling skips — *Ignore words
  in UPPERCASE*, *Ignore words that contain
  numbers*, *Ignore Internet and file
  addresses* — which feed the layout's
  proofing options. Toggling one paints or
  clears squiggles at once; the content
  revision does not move, no document is
  edited, no undo step is booked, and a
  protected document is no bar (the engine
  classifies the command pure: the options
  are the user's, not the document's).
- **Custom dictionary** (batch 49), in
  Proofing under the toggles: the words
  proofing accepts in every language and
  never squiggles, listed sorted and
  paged six at a time, each row's
  *Remove* carrying the whole word it
  shows. The word field and *Add word*
  (or Enter) join a word to the list as
  the engine stores it — trimmed,
  lower-cased, composed, one word of at
  most 64 characters; anything else
  refuses before any command runs with
  the draft standing. An added word
  stops squiggling at once and a removed
  word flags again, wherever each
  stands; adding what already stands and
  removing what does not say so and
  change nothing. Each act runs exactly
  one intent, its answer is held to the
  whole options state and the dictionary
  as they then stand, and the preferences
  record beside the act stands as it
  stood — persistence here is the
  dictionary file's, not the record's:
  the engine saves the wired file inside
  the act and swallows a save failure, so
  the status verifies the file itself
  under the loader's exact rules and
  states saved-to-the-dictionary-file,
  session-only (no file configured), or
  not saved although a file is wired,
  never claiming a save that did not
  land. Each act is one coordinated
  write under an advisory lock beside
  the dictionary file, held from the
  sync read through the save: memory
  merges with the file as it now stands
  against the last verified baseline —
  an external removal or re-add is
  followed, a local word whose save
  could not land is kept for the
  session as its status said — so the
  latest file plus the explicit delta
  is what stands — pending removals
  ride every act's delta too, so a
  removal whose save could not land is
  never restored by an unrelated add.
  A lock held past the short wait
  refuses by name for a retry; a lock
  that cannot be taken at all makes
  the act strictly memory-only with no
  disk change (Dot PR #66 P2). A
  dictionary file deleted or moved
  aside while the editor is open is an
  external reset: the next act keeps
  only unsaved local deltas plus its
  own, never recreating the old words
  from stale memory; a file that
  stands but cannot be decoded is a
  different state: the act is strictly
  memory-only with no disk change
  until a reconciliation read
  succeeds, and reports not saved. The suggestions panel's *Add to
  Dictionary* shares the lock, the
  merge, and the three persistence
  states. An invalid draft refuses
  before wiring is retried, creating no
  dictionary file. The list is the
  process's user dictionary — the same
  one the suggestions panel's *Add to
  Dictionary* feeds — not a document's;
  the heading states its count. There is
  no picker for where the dictionary
  file lives: the host wires the
  config-folder file, as before.
- **Editing toggles**: *Typing replaces
  selected text* (off, typed text lands in
  front of the selection), *Overtype mode*
  (typed characters replace the ones after
  the caret), and *Use the Insert key to
  switch overtype on and off*. The Insert
  key itself is honoured by the shell: with
  the preference on and the document focused
  with no panel open, Insert switches
  overtype and the status states the mode;
  with it off, or behind a panel or toolbar
  control, the key does nothing, as in Word.
- **View choices** (batch 45), each with a
  live consumer in the painter/shell:
  *Paper colour* — Document background,
  Soft green, Warm cream, Soft gray — tints
  the page quad and the raster slots under
  pages without a document background of
  their own; a document background still
  paints over it, and prints/exports never
  see it. *Text smoothing* — Use system
  setting, Grayscale, Subpixel (LCD) — maps
  one-to-one onto GPUI's text rendering
  mode, applied every paint so a restored
  record and a panel act stand as chosen;
  GPUI applies that mode application-wide,
  so toolbar text follows the page text
  (stated in the panel, not dressed as
  page-only), and a platform that cannot do
  subpixel rendering still decides that for
  itself. *Always show these formatting
  marks* — Tab characters, Spaces,
  Paragraph marks, Hidden text — paints the
  chosen marks on the page through the
  engine's display options, hidden text
  joining the layout while it stands on;
  there is no Show/Hide ¶ toolbar control
  here yet, so these are the marks that
  show. The hybrid raster slots follow every
  such change at the same page and zoom: the
  slot cache key carries the document identity
  and the paint generation each display act
  bumps (paper, marks, spellcheck squiggles,
  proofing options, field codes, a restored
  record, content edits), so a slot warmed
  before the change is reproduced with the new
  paper/marks/pixels, never served stale (Dot
  PR #62). Text smoothing bumps the generation
  through its verified act too, so slots
  re-rasterize then as well, harmlessly — the
  engine raster is not GPUI-smoothed.
- **Regional choices** (batch 45):
  *Measurement units* — Follow region,
  Inches, Centimeters, Millimeters, Points,
  Picas — and *Region* — Follow system, a
  curated list (United States, United
  Kingdom, Indonesia, Germany, France,
  Spain, Brazil, Japan) paged six at a
  time, plus the standing tag as its own
  row when a saved record carries a region
  the list does not name, never silently
  replaced. The unit in effect (the choice,
  else the region's) and the region's
  decimal separator decide how the Page
  Setup and Picture panels show and read
  lengths — headings, field prefills and
  suffixes, preset labels, and statuses
  included — through the engine's own
  length formatting and parsing, so a typed
  `2,5 cm`, `72pt`, or `1"` means the same
  here as in the engine's dialogs, and a
  bare number means the unit in effect.
  Applying a field unedited keeps the exact
  length the document holds, never the
  two-decimal number the field shows. Font
  sizes stay in points, as in Word. There
  is no ruler here, and no new-blank-document
  flow for the region's paper or language to
  decide yet — documents already open keep
  their own page setup; the region decides
  how lengths are written, not what a
  document holds.
- **Tracking choices** (batch 46), each
  with a live consumer in the painter,
  layout, or recording path: *Show
  markup* — Comments (their background
  marks paint or clear; the comments
  themselves stand, and Print Markup
  balloons follow the same choice),
  Insertions and deletions (the marks
  paint or clear, deleted text leaving
  the layout while they stand hidden),
  Formatting (a formatting revision's
  changed line) — and, in its own
  Recording row, Record formatting
  changes (whether formatting edits
  enter the history while tracking;
  not a display choice, Dot PR #63) — *Insertions* and
  *Deletions* marks (every engine mark:
  underline, double underline, bold,
  italic, strikethrough, colour only,
  none, and for deletions also double
  strikethrough, hidden — which takes
  the deleted text out of the layout —
  caret, and hash), and *Changed lines*
  (outside, left, or right border, or
  none) — and (batch 47, on the Colours
  and Moves pages) the *colours* those
  marks paint in (insertions, deletions,
  the changed-lines bar, and each end of
  a move: by author — automatic for the
  bar — or a preset colour, with a
  standing colour outside the presets as
  its own `#RRGGBB` row, never silently
  replaced; there is no colour-picker
  field here yet) and the *move marks*
  (every engine mark at each end;
  moved-from Hidden takes the
  moved-away text out of the layout,
  and only that text — an ordinary
  deletion follows its own mark) and
  *Balloons* (revisions in balloons /
  comments and formatting in balloons /
  all inline: no balloons area paints
  here, so revisions takes tracked body
  deletions out of the screen layout
  and they stand hidden even while
  insertions and deletions stand shown
  — the panel warns where that choice
  stands, the status states it when
  chosen, and all inline or comments
  and formatting is the path back to
  deletions in the text; a restored
  value is never changed silently, Dot
  PR #64). The
  page scene and the raster
  slots paint through display options
  carrying the user's whole markup
  record — before batch 46 they painted
  the display defaults, so a restored
  record's marks never showed — and the
  screen layout leaves hidden deletions
  out under the same record, so scene
  and layout agree. The document's own
  track-moves setting is never sent:
  it is the document's, an undo step
  under protection, and this panel sets
  the user's options only, so a
  protected document is no bar. Every
  act's answer is held to the whole
  markup record as it then stands,
  unexposed fields included, so a side
  change refuses as a report instead of
  persisting unclaimed.
- **Save choice** (batch 48): *Default
  local file location* — the folder
  Save As, Export PDF, Print to PDF,
  and the merged document start in when
  the document has no folder of its own
  (beside the document wins, then the
  standing folder, then the working
  folder). The field prefills with the
  standing folder; *Use this folder*
  (or Enter) sets it, *Clear* forgets
  it, and *Browse…* only fills the
  field. The engine validates the
  folder — an existing local folder,
  never a network one — and expands a
  leading `~/`; a missing, relative, or
  network folder refuses with the
  standing choice and the typed draft
  both left standing, and so does the
  reserved `auto` sentinel in any case
  — *Clear* is the only act that
  forgets the folder (Dot PR #65 P2).
  A path with leading or trailing
  spaces refuses too, rather than
  persisting a trimmed sibling of a
  browsed folder whose name ends with
  a space. A saved folder that has
  since gone, and a restored relative
  or network value typing would
  refuse, still read as saved exactly
  as stored, the section warns, and
  the dialogs start beside the
  document, or in the working folder
  when it has no folder, while it does
  not stand eligible — never silently
  rewritten, and a rejected path class
  is never probed on the filesystem to
  learn it is one. A delayed
  *Browse…* result fills the field
  only for the panel instance, request,
  and draft edit generation that asked;
  a newer draft stands untouched, even
  one edited back to the same text.
  The
  Open picker takes no starting folder
  in this frontend (GPUI's
  `prompt_for_paths` has none), so it
  does not follow the setting; the
  panel states that rather than
  dressing the setting as Open's too.
  The heading and the Save section state
  one label for the folder (batch 49, Dot
  PR #65 P3): unset reads *default save
  folder not set* in both — never "the
  working folder" in the heading beside
  "none set" in Save — and a folder that
  cannot start Save As says so in both.
  While balloons stand on Revisions,
  the warning that tracked deletions
  stand hidden paints on every section
  — including the first render from a
  restored record, on Proofing where
  the panel opens (Dot PR #64 P3).
- **Persistence, stated where it stands.**
  The heading, the line above the sections,
  the panel note (which names the file when
  saving stands active), the choice labels,
  and every status state the same standing
  as the AutoCorrect panel, held against the
  last verified saved snapshot: saved to
  preferences, will-save with nothing saved
  yet, unsaved changes, or session-only with
  the reason. A change saves the whole
  record after the act; a failed save is
  named and never dressed as saved.
- **The save trigger covers every
  preference act this frontend offers**
  (batches 44–49): Options toggles,
  choices, and the save folder, the Insert key switch, the
  toolbar Spellcheck toggle, Print Markup
  in the Print panel, and the word-count
  scope (Include text boxes, footnotes and
  endnotes) in Statistics each save the
  record after their act and state whether
  it persisted, beside the AutoCorrect acts
  that already did. A change no act saved —
  an exception the engine auto-adds while
  typing — still stands as unsaved changes
  until the next preference or panel change
  saves the whole record.

## Honest limits

- **Only settings with a live consumer
  stand here.** The engine record carries
  more preferences this frontend does not
  honour yet, and none stands as a dead
  toggle: detect language automatically
  (nothing here or in the engine consumes
  it beyond storing it), Read Mode page
  colour (no Read Mode paints here; the
  saved value still rides the record whole,
  restores, and syncs the session's live
  value), the Track Changes ink and
  comment-display options (no ink or
  margin comments paint here yet, and
  nothing in the engine's layout or
  display consumes those values beyond
  storing them; a restored record's
  values still ride the record whole),
  and the
  dictionaries / custom-dictionary /
  user-templates folders (the custom
  dictionary's *words* stand in Proofing
  since batch 49; where its file lives is
  still the host's wiring, not a picker).
  There are no language or
  dictionary-folder pickers in this panel:
  the proofing language itself is the
  toolbar Language menu, AutoCorrect has
  its own panel, Print Markup stands in the
  Print panel, and the word-count scope in
  Statistics.
- Text smoothing is application-wide in
  this frontend (GPUI's mode), not page-only
  as in the engine's own frontend; subpixel
  rendering also stays subject to the
  platform and display GPUI reports.
- There is no user name / initials editing
  here (the engine command takes them; no
  panel field paints them yet), no
  per-document preferences, and no sync
  between machines or running instances —
  see `docs/PREFERENCES.md` for the file,
  its preservation rules, and its limits.
- Alpha HOLD #6 (real display/GPU) and #11
  (IME) unchanged. The screenshot fixtures
  (`WC_DEMO_BATCH44`, `WC_DEMO_BATCH45`,
  `WC_DEMO_BATCH46`, `WC_DEMO_BATCH47`,
  `WC_DEMO_BATCH48`, `WC_DEMO_BATCH49`)
  open the panel on Proofing over a
  scripted misspelling, on View over
  warm-cream paper with spaces and
  paragraph marks shown and lengths in
  centimetres for the Indonesian region,
  on Tracking over a tracked insertion
  and deletion under bold / caret marks
  with the changed-lines bar on the left,
  on Tracking's Colours page over a
  tracked insertion and deletion in
  chosen colours, on Save over the
  temp folder standing as the default
  file location, and on Proofing with a
  nonsense word typed in the dictionary
  field over that word squiggling in the
  text, session-only: they
  read and write no real preferences,
  and the batch-49 fixture adds no
  dictionary word.
