# AutoCorrect options (batches 41–42)

An AutoCorrect options panel in the GPUI
frontend: Word's AutoCorrect and AutoFormat
As You Type options over the engine's own
`tools.autocorrect`. No option store is
reimplemented in the bridge or shell — acts
run the engine's command and its answer is
parsed strictly and held against the
preferences as they then stand, while the
state reads the session's own preferences
directly, because reading must mutate
nothing and a protected document must still
list. Every button captures the whole row it
shows and is re-verified against the lists
as they stand when it lands. Since batch 42
the options persist: the whole preferences
record loads once at startup and saves
atomically after each act that changes it
(`docs/PREFERENCES.md`), so toggles, entries,
and exceptions survive a restart.

## What shipped

- **AutoCorrect panel** (toolbar
  AutoCorrect), a twenty-third mode of the
  batch-23 links panel with the same pin
  honesty (document + selection at open,
  re-pinned after each act; a stale click
  refuses with the reason and changes
  nothing; Esc closes). The options read
  only for this mode. The heading names the
  master switch, how many replacement
  entries stand and how many are the user's
  own, and both exception counts — with
  persistence stated in the heading itself:
  saved only when the session record equals
  the last verified saved snapshot,
  will-save with nothing saved yet before
  the first save, unsaved changes when the
  session has moved past the snapshot, and
  session-only when there is nowhere to
  save or saving stands blocked.
- **Sections**: Options, Entries, or
  Exceptions paint one at a time (Show
  switch), so every control stays inside
  the window instead of below its bottom
  edge. Keyboard input follows the section
  shown: switching parks the active field
  on the new section (Options paints no
  field), Tab cycles only that section's
  fields, typing edits only a painted
  field, and Enter submits only in Entries
  or Exceptions — a draft typed in one
  section never submits from another, and
  stands untouched until its section
  returns.
- **Every option the engine takes** stands
  as a toggle, grouped as Word groups them:
  correcting (master switch, replace text,
  TWo INitial CApitals, sentence / cell /
  day capitals, cAPS LOCK), AutoFormat as
  you type (smart quotes, fractions,
  ordinals, *bold* and _italic_ formatting,
  dashes, hyperlinks, bulleted and numbered
  lists, border lines, tab indents, Heading
  styles, double-space period), and
  auto-adding exceptions when an automatic
  capital is undone. Toggling flips exactly
  that option — verified whole against the
  state before — edits no document, books
  no undo step, and does not mark the
  document changed.
- **Replacement entries** list in the
  engine's sorted order, built-in and the
  user's own flagged, six to a page
  (PageUp / PageDown page the entries),
  Delete beside each row. Replace / With
  fields and Add entry (Enter in either
  field) add or replace: the fields trim,
  `from` is one word of 1–255 characters
  with no whitespace or control
  characters, `to` at most 2,000 — checked
  before any command runs. A phrase
  `from` refuses: typing looks up only the
  token after the last whitespace, so it
  could never match as typed. Spaces in
  `to` stand allowed and fire whole; an
  empty `to` stands allowed and deletes
  the word as typed.
  Adding over a built-in shadows it with
  the user's entry and the status says so;
  adding over the user's own replaces it.
- **Delete** beside an entry removes it: a
  built-in marks removed, the user's entry
  removes — and a user entry that shadowed
  a built-in takes the built-in with it
  (the engine marks it removed too) until
  it is re-added; the status names each
  case and how a deleted built-in comes
  back. A row that no longer stands exactly
  as shown refuses with nothing changed.
- **Exceptions**: first-letter exceptions
  (abbreviations after which a sentence
  does not end) and INitial CAps exceptions
  (words that keep two initial capitals),
  each listed built-in and the user's own,
  six to a page, Delete beside each row the
  engine can delete. One field adds to
  either list (Enter adds a first-letter
  exception); the word is one word of
  1–255 characters, a first-letter
  exception stored lowercased as the engine
  stores it. Adding a word that already
  stands changes nothing and says so;
  re-adding a deleted built-in first-letter
  exception restores it as the built-in it
  was. Built-in INitial CAps exceptions
  cannot be deleted — the engine keeps no
  removed list for them — so they stand
  without a Delete button, stated, and the
  bridge refuses besides.
- **Reload** re-reads the options as they
  now stand, keeping typed fields and
  pages. Like the other Reloads it is
  deliberately not pin-gated — it is how a
  stale panel recovers without closing —
  and it edits nothing. Its status states
  the standing against the last verified
  saved snapshot: Reload itself saves
  nothing, so on first launch it states
  nothing saved yet and will-save, and
  with an auto-added exception standing it
  states unsaved changes.
- **Persistence** (batch 42): each act that
  changes the options saves the whole
  preferences record atomically, and the
  status states whether it actually
  persisted. A damaged, unrecognized, or
  non-regular preferences file — at startup
  or appearing after launch — is named and
  never overwritten, the save refusing at
  commit time with the standing bytes
  preserved; unknown or newer content in a
  recognized record (a preference this
  version does not know, a damaged field the
  act did not touch) is preserved by the
  save instead of being projected away, and
  a change that would replace an unreadable
  value refuses by field name. A failed save
  leaves the change standing in the session,
  stated as not saved, and fixing or
  removing the file and changing an option
  again recovers without a restart. See
  `docs/PREFERENCES.md`.
- **Screenshot fixture**: `WC_SHOT=1
  WC_DEMO_BATCH41=1` scripts a custom entry
  (`wc` → `WordCraft`) and exception
  (`dept.`) beside the built-ins with
  *Bold* and _italic_ formatting on, the
  AutoCorrect panel open in the Entries
  section on the entries' last page, where
  the custom entry stands
  (fixture-only harness, same guards as
  every demo flag; the fixture reads and
  writes no real preferences and its panel
  states session-only).

## Honest limits

- **Persistence has edges, stated where
  they stand.** With no config folder known,
  a damaged or non-regular preferences file,
  or a failed save, options live in that
  session only — the heading, the panel
  note, and every status say so with the
  reason rather than implying they are
  saved, and such a file is never
  overwritten. Before the first save the
  wording is will-save, not saved. An
  exception the engine auto-adds while
  typing persists only when a later
  preference or panel change saves, and stands
  stated as unsaved changes — in the
  heading, note, and Reload status — until
  then. The options stand in no document,
  either way. See `docs/PREFERENCES.md`.
- **Protection does not bar this panel**,
  pinned by test as the engine classifies
  it: `tools.autocorrect` is a pure command
  (`mutates: false`), the protection guard
  guards document edits, and the options
  are the user's, not the document's — so a
  read-only document still lists and its
  options still change, while the document
  itself stands untouched. This panel does
  not route around the guard; there is no
  guard on this command to route around.
- No per-language entry lists: the engine's
  built-in English words apply only to
  English text and its symbols and the
  user's entries apply in any language, but
  the panel shows the one list the engine
  keeps — there is no language picker and
  no separate list per language.
- The engine's limits stand: 10,000 user
  entries (and exceptions). A new entry at
  the limit — including one replacing a
  built-in, which still adds a user entry —
  refuses before anything changes;
  replacing the user's own entry adds no
  row and stands allowed. A preference list
  past the limit refuses to read as a
  whole, named, rather than truncating
  silently.
- Entry text trims and refuses control
  characters (the engine would keep a
  tab); a `from` holding whitespace —
  stray edge spaces trim away, internal
  spaces refuse — would never match a
  typed word, so it is not kept as a
  silent dead entry. There is no
  formatted-text replacement — entries are
  plain text, as the engine stores them.
- Screenshot is Xvfb/lavapipe, not
  real-display proof. Alpha HOLD #6 (real
  display/GPU) and #11 (IME) unchanged.
