# Building blocks — Quick Parts and AutoText (batch 40)

A building blocks panel in the GPUI frontend:
Word's Quick Parts and AutoText galleries over
the engine's own `insert.quickParts` and
`insert.autoText`. No block store is
reimplemented in the bridge or shell — saves,
inserts, and deletes run the engine's commands
and their answers are parsed strictly, while
the lists read the engine's own stores (the
session map and the document glossary) directly,
because the engine's listing command is a
mutating command: running it to read would
checkpoint, and a protected document would
refuse the read. Every button captures the
whole row it shows and is re-verified against
the lists as they stand when it lands.

## What shipped

- **Blocks panel** (toolbar Blocks), a
  twenty-second mode of the batch-23 links
  panel with the same pin honesty (document +
  content revision + selection at open,
  re-pinned after each act; a stale click
  refuses with the reason and changes nothing;
  Esc closes). The block lists read only for
  this mode. The heading names the chosen
  gallery, how many blocks stand in this
  session and in this document's gallery, and
  whether a selection stands to save.
- **Galleries**: Quick Parts / AutoText switch
  re-reads the document list for that gallery.
  This session's blocks are one store the
  engine looks in first for either gallery, so
  the session list stands in both — stated,
  not dressed up as two stores. Document rows
  show the category and description the
  document itself carries; session rows carry
  neither and show none. Both lists page six
  to a page (PageUp / PageDown page the
  document list).
- **Save in document / Save in session**:
  the selection under the typed name (trimmed,
  1–255 characters, no control characters;
  Enter in the name field saves in the
  document). No selection or an unusable name
  refuses before any command runs. Save in
  document lands in this document's glossary
  in the chosen gallery, kept in its file —
  one undo step, the document marked changed.
  Save in session lands in this session only,
  in no file, gone when the session ends — no
  undo step, no dirty flag, no revision bump,
  and the status says so. Saving over a name
  already standing in that store replaces its
  content, and the status says it replaced.
  The selection does not move.
- **Insert** beside a row puts the block at
  the caret, replacing the selection when one
  stands, one undo step, the caret after it.
  The engine looks a name up in this session
  first, so a document row a session block of
  the same name shadows refuses — inserting it
  would silently insert the session block;
  delete the session block first, and the
  refusal says so.
- **Delete** beside a row removes it from its
  store: a session delete takes the session
  block only (no undo step, no dirty flag), a
  document delete takes this gallery's first
  entry of that name (one undo step; a
  duplicate stands, and the status counts what
  remains in the document). A row that no
  longer stands as shown refuses with nothing
  changed — the engine's delete of a missing
  name is a silent success, so the refusal
  stands in the bridge. The engine acts by
  name and takes the first entry of that name,
  so a later duplicate's row refuses Insert
  and Delete rather than landing on the first
  entry; deleting the first entry (the status
  counts what remains) leaves the next one
  actionable. Rows another entry matches
  exactly refuse too, with the identical-row
  ambiguity named as itself — the click cannot
  say which entry was meant, and even the
  first row's own click refuses, so no
  "delete the first entry first" advice is
  given for a gate that would refuse it.
- **Reload** re-reads the lists as they now
  stand, keeping the gallery and typed name.
  Like the other Reloads it is deliberately
  not pin-gated — it is how a stale panel
  recovers without closing — and it edits
  nothing.
- **Screenshot fixture**: `WC_SHOT=1
  WC_DEMO_BATCH40=1` scripts the intro
  paragraph saved as a Quick Part in this
  document and a closing in this session, the
  blocks panel open listing both stores
  (fixture-only harness, same guards as every
  demo flag).

## Honest limits

- No building-block organizer: no copying
  blocks between files or templates, and no
  category or description editing — a document
  save lands in the engine's "General"
  category, and imported categories and
  descriptions stand as read. Macros are
  likewise not in this panel; AutoCorrect
  options have their own panel (batch 41,
  `docs/AUTOCORRECT.md`).
- A name may stand twice in a document
  gallery (an imported glossary can carry
  duplicates, and unnamed entries): the rows
  list as the file carries them, but only the
  first entry of a duplicated name inserts or
  deletes — a later duplicate refuses instead
  of silently taking the first, and identical
  rows refuse outright, the refusal naming
  the identical rows that cannot be told
  apart. A list past 10,000
  rows refuses as a whole, named, rather than
  truncating silently; saving a new name into
  a store already at 10,000 refuses before
  anything changes (replacing a standing name
  adds no row and stands allowed), so a save
  can never land and then lock the lists.
- Protection follows the engine guard: a
  read-only document refuses every act here —
  the session save and delete included, since
  the guard is the engine's and this panel
  does not route around it — while the lists
  still read. Pinned by test.
- A session block is this session's: it is
  not written to the document, the template,
  or any preferences file, and reopening the
  document does not bring it back. Only
  Save in document persists, in the document's
  own glossary.
- Screenshot is Xvfb/lavapipe, not real-display
  proof. Alpha HOLD #6 (real display/GPU) and
  #11 (IME) unchanged.
