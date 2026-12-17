# Document properties / inspector (batch 34)

A document properties panel in the GPUI frontend.
The editable six and the custom properties are the
engine's own (`file.properties`): title, subject,
author, keywords, comments, and category, plus the
custom property list. No property rule is
reimplemented in the bridge or shell. Reading goes
to the document the session holds, never through
the command — `file.properties` is a mutating spec,
so even an empty call would checkpoint undo and
bump revisions behind a read-only panel. Every
write runs the command, so undo, the dirty flag,
and the protected-document refusal stay the
engine's.

This also closes the batch-33 gap: the accessibility
checker's "Document has no title" finding now has
its editor — setting a title here clears that tip
on recheck.

## What shipped

- **Properties panel** (toolbar Properties), a
  sixteenth mode of the batch-23 links panel with
  the same pin honesty (document + content revision
  + selection at open, re-pinned after each apply;
  a stale click refuses with the reason and changes
  nothing; Esc closes; Save and undo/redo still
  act). The properties are read only for this mode —
  opening another panel does not clone every custom
  value. The heading states the title (or that none
  is recorded), the author, and the custom count.
- **The editable six**, prefilled from the document:
  title, subject, author, keywords, comments,
  category. Tab cycles the fields (then the custom
  name / value), Enter applies, Apply properties is
  the same act. Values stand literally — spaces are
  never trimmed — and an existing line break in
  comments is preserved exactly. Applying what
  already stands is a no-op (no undo step, no dirty
  flag, and the status says nothing changed), even
  on a protected document. A real change is one
  undo step; a protected document refuses through
  the engine guard with its reason. The bridge
  refuses characters the saved XML cannot carry
  (control characters, and U+FFFE / U+FFFF, which
  the serializer would drop silently) and text
  past the engine's stated 1 MiB before any
  command runs, so a refusal is whole and the
  other fields never land behind it. The same
  refusal covers a custom property's name and
  value.
- **Inspector record**, read-only beside Apply: last
  modified by, created, modified, and revision, as
  the file records them ("not recorded" when empty).
  The engine offers no command to set these, and
  the panel does not pretend otherwise.
- **Custom properties**, listed in file order and
  paged 10 at a time (Previous / Next, or PageUp /
  PageDown; the pager states the range, rows keep
  their absolute index). A text (`lpwstr`) property
  can be edited (Edit loads it into the name / value
  fields; Set custom, or Enter in either field,
  applies) and any property can be deleted by its
  shown name. Names match case-insensitively, as in
  Word: updating `project` when `Project` stands
  keeps the file spelling, and the status names it
  as the file does; the typed name is trimmed, the
  value stands literally. A linked property keeps
  its bookmark link when its value is set, and the
  row says what it is linked to. Typed fields
  survive a refresh — a custom set never erases an
  unapplied title edit — and the custom fields clear
  after a successful set.
- **Typed custom properties stand read-only.** A
  number, date, boolean, or raw-XML property is
  listed under its kind with Edit disabled: setting
  it through the engine's text command would
  silently convert it to text, so the bridge refuses
  that by name. Deleting one is the explicit act and
  works. Duplicate names differing only in case
  refuse both set and delete — the engine would
  update only the first or delete every match,
  either way acting on a property the row did not
  show. An ODF user field in the list says so.
- **Reload** re-reads the properties as they now
  stand and discards typed edits. Like Recheck it is
  deliberately not pin-gated — it is how a stale
  panel recovers without closing — and it edits
  nothing.
- **Screenshot fixture**: `WC_SHOT=1
  WC_DEMO_BATCH34=1` scripts a titled, authored
  document with two custom text properties, with
  the properties panel open over the prefilled six
  and the custom list (fixture-only harness, same
  guards as every demo flag).

## Known gaps

- No rename for a custom property: Set with a new
  name adds it beside the old one (delete the old
  one explicitly). No typed custom property editor
  (number / date / boolean values), no link-target
  editor, and no custom property type picker for new
  properties — new ones are text, as Word's default.
- The fields are one line: an existing multi-line
  comments value is preserved on Apply, but line
  breaks cannot be typed or seen whole in the field.
- No document statistics, version history, or
  compare in this panel — statistics shipped as
  their own panel in batch 35
  (`docs/STATISTICS.md`); version history and
  compare are their own surfaces
  (`file.versions`, `review.compare` in the
  engine), not claimed here.
- Properties are not tracked changes: applying them
  with Track Changes on records no revision, as in
  Word.
- Screenshot is Xvfb/lavapipe, not real-display
  proof. Alpha HOLD #6 (real display/GPU) and
  #11 (IME) unchanged.
