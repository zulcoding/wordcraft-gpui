# Options (batch 44)

An Options panel in the GPUI frontend: the
proofing and editing preferences of Word's
File › Options over the engine's own
`file.options`. No preference logic is
reimplemented in the bridge or shell — the
toggles are the engine's session
preferences, the bridge reads them directly
(reading mutates nothing and a protected
document still lists), runs exactly one
intent per command, parses the answer
strictly, and holds each act to the options
and the whole preferences record as they
then stand. The host persists the record
between runs (batch 42,
`docs/PREFERENCES.md`).

## What shipped

- **Options panel** (toolbar Options), a
  twenty-fifth mode of the batch-23 links
  panel with the same pin honesty (document
  + content revision + selection at open,
  re-pinned after each act; a stale click
  refuses with the reason and changes
  nothing; Esc closes; Reload re-snapshots
  without the pin, keeping the section, and
  stays available on a stale panel like the
  other Reloads).
  Two sections, one at a time like
  AutoCorrect: **Proofing** and **Editing**.
  Neither paints a text field, so typing,
  Tab, and Backspace submit nothing; Enter
  reloads, like Themes.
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
- **Persistence, stated where it stands.**
  The heading, the line above the sections,
  the panel note (which names the file when
  saving stands active), the toggle labels,
  and every status state the same standing
  as the AutoCorrect panel, held against the
  last verified saved snapshot: saved to
  preferences, will-save with nothing saved
  yet, unsaved changes, or session-only with
  the reason. A change saves the whole
  record after the act; a failed save is
  named and never dressed as saved.
- **The save trigger now covers every
  preference act this frontend offers**
  (batch 44): Options toggles, the Insert
  key switch, the toolbar Spellcheck toggle,
  Print Markup in the Print panel, and the
  word-count scope (Include text boxes,
  footnotes and endnotes) in Statistics each
  save the record after their act and state
  whether it persisted, beside the
  AutoCorrect acts that already did. A
  change no act saved — an exception the
  engine auto-adds while typing — still
  stands as unsaved changes until the next
  preference or panel change saves the
  whole record.

## Honest limits

- **Only toggles with a live consumer
  stand here.** The engine record carries
  more preferences this frontend does not
  honour yet, and none stands as a dead
  toggle: detect language automatically
  (nothing here consumes it), measurement
  units and region (no ruler or dialog here
  reads them; a saved choice still rides
  the record whole and restores), paper
  colour, text smoothing, Read Mode page
  colour, formatting marks, and the
  dictionaries / custom-dictionary /
  user-templates / default-file-location
  folders. There are no language or
  dictionary-folder pickers in this panel:
  the proofing language itself is the
  toolbar Language menu, AutoCorrect has
  its own panel, Print Markup stands in the
  Print panel, and the word-count scope in
  Statistics.
- There is no user name / initials editing
  here (the engine command takes them; no
  panel field paints them yet), no
  per-document preferences, and no sync
  between machines or running instances —
  see `docs/PREFERENCES.md` for the file,
  its preservation rules, and its limits.
- Alpha HOLD #6 (real display/GPU) and #11
  (IME) unchanged. The screenshot fixture
  (`WC_DEMO_BATCH44`) opens the panel on
  Proofing over a scripted misspelling with
  the Internet-address skip off, session-only:
  it reads and writes no real preferences.
