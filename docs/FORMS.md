# Forms (batch 32)

A forms panel in the GPUI frontend, on the engine's
own content-control commands (`developer.richText` /
`plainText` / `picture` / `buildingBlock` /
`checkBox` / `comboBox` / `dropDown` / `datePicker` /
`repeatingSection`, `developer.properties` /
`control` / `toggleCheckBox` / `chooseItem` /
`setDate` / `removeControl` / `designMode`). No
placeholder, lock, typing, or protection rule is
reimplemented in the bridge or shell: those are the
engine's. The bridge validates what the engine would
silently trim, strip, or drop, and every action
targets the control at the caret — never a tag,
which can name several controls while the engine's
by-tag rule would pick the first.

Legacy form fields (the old FORMTEXT / FORMCHECKBOX
fields) are not wired, and the panel says so instead
of dressing a content control up as one.

## What shipped

- **Forms panel** (toolbar Forms), a fourteenth mode
  of the batch-23 links panel with the same pin
  honesty (document + content revision + selection at
  open, re-pinned after each apply; a stale click
  refuses with the reason and changes nothing; typing
  edits the panel fields, never the document behind
  it; Tab cycles the six fields; Esc closes; Save and
  undo/redo still act). The heading counts the
  content controls in the body — nested ones and
  repeating-section items included, because they are
  controls too — names the control at the caret by
  the engine's own rule (the innermost around it, or
  the one whose marker it stands beside) with its
  title or tag, tick / entry count / date /
  placeholder state, and locks, and says whether
  Design Mode stands. Controls in headers, footers,
  notes, and text boxes are not in the body count; a
  caret inside one there is still named.
- **Insert**: rich text, plain text, picture,
  building block, check box, combo box, drop-down,
  date picker, or repeating section with one click,
  carrying the Title and Tag fields. Rich text, plain
  text, and picture wrap a one-paragraph selection,
  as in Word; the other kinds replace it, and a
  whole-paragraph selection becomes a block control
  where the engine has it so. The entries field
  (`|`-separated) rides only with a combo box or
  drop-down and the date field only with a date
  picker — the fields are labelled so, and a field
  another kind does not hold is never claimed as
  stored. A title, tag, or entry over 1024 characters
  or carrying control characters, an empty entry,
  more than 1000 entries, or a date that does not
  stand on the calendar refuses before anything runs
  — the engine would silently trim, strip, or drop
  them, and its insert deletes the selection before
  it parses the date, so an impossible date refused
  there would already have cost the selected text.
  Inserting inside a generated list's entries — a
  table of contents' entries included — or with a
  selection crossing one, refuses: the next rebuild
  would delete the control with the old entries. A
  selection holding part of an existing control but
  not all of it refuses too, rather than splitting
  that control across its boundary; wholly inside,
  wholly around, and adjacent selections insert as
  before. A repeating-section item is never inserted
  on its own; its section makes it.
- **Apply properties** (Enter when a control stands
  at the caret): title, tag, lock-deletion,
  lock-editing, and temporary choices, a new
  placeholder (the field starts empty and empty
  keeps the one that stands — a shown default is not
  claimed as set, and an empty placeholder cannot be
  stored), plain text's multi-line flag, and a date
  picker's display format (the shown date follows
  it). The lock / temporary / multi-line buttons are
  choices until Apply runs them; the heading, not
  the button, states the document. Fields and
  choices are prefilled from the control at the
  caret when the panel opens and survive an apply,
  so what was typed for the next control is never
  silently reset. A multi-line flag or display
  format for a kind that does not have one refuses
  in the bridge instead of being ignored behind a
  success claim.
- **Set entries**: replaces the combo box /
  drop-down entries at the caret whole. It is its
  own button because the one entries field can only
  say display text, so each entry's value becomes
  its display — an imported control that kept the
  two apart loses that split here, and the status
  says so. Apply properties never rewrites entries
  on the way to retitling a list.
- **Tick / Untick, Choose, Set date**: the check box
  at the caret flips; the list at the caret offers
  its first twenty entries as choose buttons (the
  rest are named as not shown, never silently cut),
  chosen by position so entries sharing a display
  choose the one clicked; the date picker takes the
  date field's `YYYY-MM-DD`, shown in its own
  format. A control locked against editing refuses
  all three with the engine's reason.
- **Remove control**: the control at the caret goes,
  its real content stays as ordinary text and its
  placeholder goes with it; the status says which,
  and Undo restores the control. A control locked
  against deletion refuses.
- **Design Mode**: frames the body's content
  controls (first 400, the upstream frontend's cap)
  with an outline per content rect, from the
  engine's own selection geometry — a control
  wrapping lines frames per line, and one with no
  content geometry frames its caret instead of
  vanishing. A view preference: no undo, no dirty,
  no content revision. The frames carry no title
  tab; the panel heading names the control at the
  caret.
- **Protected documents**: filling a form still
  works — ticking, choosing, and setting a date in
  a forms-protected document run, as in Word —
  while inserting, applying properties, setting
  entries, and removing refuse through the engine
  guard, with the reason in the status bar. Each
  act is pinned at its own caret by
  `protected_forms_fill_but_do_not_rebuild`
  (batch 81), a refused form act leaves the
  AutoCorrect continuation at the caret standing
  (`refused_form_acts_keep_autocap_pronoun_continuation`),
  and a refused form act — setting entries at
  its list caret included — keeps a seeded redo
  stack standing, so Redo afterwards still
  applies exactly the undone edit, checked
  against the full body and the whole control
  captured right after the original edit
  (`refused_form_acts_keep_seeded_redo`,
  batches 82–83).
- **Screenshot fixture**: `WC_SHOT=1
  WC_DEMO_BATCH32=1` scripts a small form (name
  filled, agree ticked, size chosen), Design Mode
  on, the caret in the drop-down, with the forms
  panel open (fixture-only harness, same guards as
  every demo flag).

## Known gaps

- No legacy form fields, no check box symbol or
  font choices, and no calendar or list popup on
  the page itself — choosing and date-setting live
  in the panel. Clicking a check box on the page
  does not tick it yet.
- No XML mapping, no building-block gallery picker
  (the inserted gallery is the engine's Quick Parts
  / General), no repeating-section item insert or
  delete buttons, and no placeholder clearing (the
  engine keeps the old one on an empty value, so
  the panel refuses instead of claiming).
- Design Mode frames the body only, without title
  tabs; controls in headers, footers, notes, and
  text boxes do not frame.
- Screenshot is Xvfb/lavapipe, not real-display
  proof. Alpha HOLD #6 (real display/GPU) and #11
  (IME) unchanged.
