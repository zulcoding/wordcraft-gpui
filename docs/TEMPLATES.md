# Templates and styles organizer (batch 39)

A templates panel in the GPUI frontend: Word's
Templates and Add-ins and the styles Organizer
over the engine's own `tools.templates`,
`tools.attachTemplate`, `tools.detachTemplate`,
`tools.linkStyles`, `tools.updateStyles`,
`styles.organizer`, `styles.copyFrom`,
`styles.rename`, and `styles.delete`. No
template or style table is reimplemented in the
bridge or shell — the bridge runs the engine's
commands, parses their answers strictly (a style
list that is not records with a non-empty id and
name, a known kind, and a built-in flag, no id
twice, is an error the panel shows), and every
button captures the whole row it shows and is
re-verified against the list it was shown in —
for a file listing, against the snapshot bytes
that listing stands on.

## What shipped

- **Templates panel** (toolbar Templates), a
  twenty-first mode of the batch-23 links panel
  with the same pin honesty (document + content
  revision + selection at open, re-pinned after
  each act; a stale click refuses with the
  reason and changes nothing; Esc closes). The
  template state reads only for this mode. The
  heading names the attached template reference
  exactly as the document stores it (or honestly
  none), the auto-update flag as stored, and
  the document style count. The path field
  prefills the attached reference; Browse fills
  it from the file picker and runs nothing.
- **Attach / Detach / Auto-update styles**:
  Attach records the typed reference only — the
  file is not read, no style moves, and a path
  that does not exist yet attaches exactly as
  typed; the status says so. Attaching the
  reference that already stands, detaching with
  nothing attached, and setting the flag to the
  value it already holds are honest no-ops (no
  dirty flag, no undo step). Detach takes the
  reference and the flag; the document's styles
  stand. The auto-update flag is stored with
  the document (`w:linkStyles`): neither
  setting it nor opening the document reads the
  template. Each real act is one undo step and
  does not move the selection.
- **Update styles** is the explicit read of the
  attached template: every template style
  copies in — same-name styles replaced, new
  ones added, kind mismatches skipped — and
  the document defaults follow the template's.
  The status names the added, replaced, and
  skipped styles. Nothing attached refuses
  before any read; an unreadable template is
  the engine's refusal with nothing changed.
  One undo step.
- **Organizer — file styles**: List styles
  (Enter in the path field) reads the typed
  `.dotx` / `.docx` — a relative path against
  this document's folder, a `file:` URL as the
  local file it names, through the engine's
  capped document read (a regular file of at
  most 2 GB, never a pipe or device) — and
  lists its styles paged six to a page,
  name · kind · built-in/custom;
  listing changes nothing in this document, and
  a missing, unreadable, oversize, non-local,
  or style-less file stands as its refusal
  where the list would be. Copy beside a row brings
  that style in with the bases it needs and its
  linked half, replacing a same-name style of
  the same kind and skipping a kind mismatch;
  the report names all of them. Listing
  snapshots the file's exact bytes and the
  copy runs from that snapshot, so what
  copies is exactly what was listed — a file
  changed or deleted since listing cannot
  slip a different definition under a shown
  row, and List styles again is how a changed
  file is picked up. A row that does not stand
  in its listing refuses with nothing changed.
  One undo step; the listed file and typed
  path survive the copy, ready for the next.
- **Organizer — document styles**: this
  document's styles paged the same way
  (PageUp / PageDown). Select beside a custom
  style loads it into the rename field; Rename
  (Enter in the name field) moves the name
  only — the style id and the paragraphs using
  it stand — and Delete removes it (a linked
  partner goes with it), restyling its
  paragraphs to its base style, with the count
  in the status. Built-in styles offer no
  Select and refuse rename/delete in the
  bridge; an empty, overlong, or duplicate
  name (any casing) refuses with nothing
  changed, and renaming to the standing name
  is a no-op. The selection survives a refresh
  only as the style now stands — a delete
  clears it. One undo step each.
- **Reload** re-reads the template state and
  document styles as they now stand, keeping
  the typed path, listed file, and selection.
  Like the other Reloads it is deliberately
  not pin-gated — it is how a stale panel
  recovers without closing — and it edits
  nothing and reads no template file.
- **Screenshot fixture**: `WC_SHOT=1
  WC_DEMO_BATCH39=1` scripts a `Report.dotx`
  reference attached with auto-update on
  (recorded only; the named file is not read),
  templates panel open listing the document's
  styles (fixture-only harness, same guards as
  every demo flag).

## Honest limits

- No add-ins: the panel is templates and the
  styles Organizer only — there is no add-in
  loading, no macro or building-block copy
  (batch 40 shipped Quick Parts / AutoText as
  their own panel — see
  `docs/BUILDING-BLOCKS.md`; copying blocks
  between files is still not offered), and
  no copying styles out to another file; the
  Organizer here copies in, renames, and
  deletes. Creating or modifying a style's
  formatting is likewise not in this panel.
- The attached reference is a path as stored:
  a relative reference resolves against the
  document's folder when Update styles reads
  it, and a reference to another machine
  (network share, non-local URL) is refused by
  the engine rather than followed. Attach
  itself validates nothing about the file —
  that is stated, not hidden: a typo'd path
  attaches and only fails when read.
- Protection follows the engine guard: a
  read-only document refuses every edit here
  while reads still read; a
  formatting-limited document refuses copying
  styles in, updating from the template, and
  deleting a style, while the template
  reference, the flag, and a rename still
  stand as the engine allows. Both are pinned
  by test. A refused copy or update asks for
  the guard's refusal — and a
  formatting-limited document's, in the
  engine's own order and wording — before
  anything runs (batch 75), so it also leaves
  the AutoCorrect continuation at the caret
  standing: the lowercase-`i` reversal behind
  an auto-capitalised `I ` survives it, and
  the Backspace after it still restores `i`.
  A refusal past the guard still rolls back to
  the snapshot, and the engine clears the
  continuation there.
- Copy and update replace style definitions
  wholesale, locked flags included, as the
  engine copies them; direct run formatting
  in the document stands. An Organizer copy
  copies from the listing's snapshot bytes,
  never a re-read of the file. A copied style
  whose base's name this document already
  carries as another kind (a paragraph style
  based on "Box" where this document's "Box"
  is a character style) refuses the whole
  copy or update with nothing changed —
  rename or delete the conflicting style
  first — rather than standing based on the
  wrong-kind style with its real base never
  brought along.
- Screenshot is Xvfb/lavapipe, not real-display
  proof. Alpha HOLD #6 (real display/GPU) and
  #11 (IME) unchanged.
