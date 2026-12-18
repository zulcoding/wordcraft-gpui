# Table of figures and index (batch 25)

A table of figures and an index in the GPUI frontend, on
the engine's own commands (`references.tableOfFigures` /
`references.updateFigures` / `references.markEntry` /
`references.index` / `references.updateIndex`). No
caption collection, entry sorting, page-number, letter
heading, column, undo grouping, protected guard, or
`.docx` round-trip logic is reimplemented in the bridge
or shell: those are the engine's.

Bibliography was not offered in this batch: an honest
bibliography panel needs the source manager (add/edit
sources, insert citations, citation styles) behind it,
which shipped as its own slice in batch 26
(`docs/BIBLIOGRAPHY.md`). The index is the generated
list that stands on its own, so it ships with the table
of figures here.

## What shipped

- **Figures panel** (toolbar Figures), a sixth mode of
  the batch-23 links panel with the same pin honesty
  (document + content revision + selection, stale
  applies refuse, typing edits the fields never the
  document, Tab to the custom-label field, Enter
  inserts, Esc closes): caption label choice (Figure /
  Table / Equation, labels already in use, or a New
  label typed in its field), Include label and number
  (`TOC \c`, or `\a` for the caption text alone), Show
  page numbers (`\n` without), Right align page numbers
  (off puts the page after the text, `\p " "`), and tab
  leader (dot / hyphen / underscore / none). Right-align
  and leader disable where they would not take effect
  (no page numbers, or page numbers not right-aligned)
  instead of being silently mapped. The engine writes
  no title paragraph for the table, so none is offered.
  Inserting adds another table — a second label's table
  is legitimate, and the heading lists the tables that
  stand by label — it never replaces one. The status
  names the label and says when no caption carries it
  yet, so an empty table is never dressed as a
  populated one. A selection is never deleted by the
  insert: it collapses to its end first, the table
  lands after the selected text, and a refused insert
  restores the exact selection. A protected refusal
  is asked for at that collapsed caret before the
  insert runs (batch 70), so it also leaves the
  AutoCorrect continuation at the caret standing —
  the lowercase-`i` reversal behind an
  auto-capitalised `I ` survives it, pinned by the
  Backspace after it restoring `i`. A caret outside the
  main text (table, header, footer, note) is refused —
  a list there cannot be updated — and a label the
  engine would silently rewrite (empty replaced with
  Figure, over 40 characters, quotes/backslashes/control
  characters stripped) is refused before any command
  runs, so what the panel showed is what lands.
  Update table of figures rebuilds entries and page
  numbers wherever the caret is, and is disabled with
  no table (the bridge guards it as an exact no-op
  besides). A protected refusal of the update is
  asked for at the standing selection before it runs
  (batch 71), so the AutoCorrect continuation at the
  caret survives it as above, pinned by the same
  Backspace reversal.
- **Index panel** (toolbar Index, Alt+Shift+X — Word's
  Mark Entry shortcut), the seventh mode: Main entry
  (prefilled from a one-line selection, as Word's
  dialog), Subentry, Cross-reference ("See …"),
  page-range bookmark choice (visible bookmarks, first
  10, remainder counted), Bold / Italic page number,
  Mark all, and Mark entry (Enter; a held Enter's
  key-repeat never marks a second entry — batch 99).
  Marking keeps the selection; the hidden `XE` mark
  stands at its end.
  Mark all marks the first whole-word, same-case match
  of the selection's text (or of the entry at a caret)
  in every body paragraph not already carrying the
  entry, and the status is the engine's mark count —
  zero is said, not dressed as a mark. A cross-reference
  and a bookmark together refuse (the engine would
  silently drop the bookmark), as do a colon in the
  entry/subentry (it would split into another level
  than the fields show), quotes/backslashes/control characters or
  over 200 characters the engine would silently strip,
  escape, or truncate, a hidden or missing bookmark, and a
  caret outside the body (the index collects body marks
  only, so a header/note mark would never be listed;
  marking in a table cell works and is collected).
  Below the mark controls: Type (Indented / Run-in),
  Columns 1–4 (more than one puts the entries in a
  continuous section of their own, as Word), Letter
  headings, Right align page numbers, and tab leader
  (disabled unless right-aligned). Insert index at the
  caret — a selection is never deleted, as with the
  table of figures, and the status says when no entry
  is marked yet — or Apply index settings where the
  standing index is, rebuilding it in place and leaving
  the selection where it is; never a second index.
  A protected refusal of either is asked for at the
  selection the insert would run from before anything
  commits (batch 70), so the AutoCorrect continuation
  at the caret survives it as above.
  Update index rebuilds entries and page numbers
  wherever the caret is, disabled with no index (exact
  no-op in the bridge besides). A protected refusal
  of the update, and of marking an entry, is asked
  for at the standing selection before either runs
  (batch 71), so the AutoCorrect continuation at the
  caret survives both as above, pinned by the same
  Backspace reversal. The heading counts the
  `XE` marks in the body.
- **Generated-list honesty** (both modes): every insert
  and update here rebuilds *every* generated list in
  the main text — table of figures, index,
  bibliography, table of authorities — because that is
  the engine's rebuild, and the panels do not claim
  otherwise. So a list the rebuild cannot reach (in a
  table, text box, header, footer, or note, nested in
  another generated list, sharing a paragraph with one,
  a range field following text in its paragraph, an
  unbalanced range start, or a range closed beyond
  the engine's 10,000-block search for its field end)
  blocks insert/update with
  the reason in the heading and the buttons disabled,
  instead of standing stale behind a success claim;
  the bridge refuses besides, mutating nothing. A
  locked list in the main text likewise blocks —
  however it stands there, shared paragraph and
  nested included — since the engine's rebuild does
  not check `w:fldLock` and clears or deletes its
  cached result despite the lock — a locked list
  inside a wrapped range's result included, table
  cell and all, since the conversion deletes every
  block between the range's ends. A locked list
  outside the main text and outside every range
  result is frozen exactly as its lock asks and
  blocks nothing. An imported table of
  figures or index held as a range field counts as
  present: an update converts and rebuilds it, keeping
  the text after its field end. Inserting a list, or
  marking an entry, inside a generated list's own
  entries refuses with the reason: the next rebuild
  deletes the old entries, new field included, and
  the insert would report success for a list that no
  longer stands; Mark All landing a match in an
  imported range's entries rolls back whole and
  publishes nothing — layout, revisions, and save
  counters stand, so a selection saved before the
  refusal still restores (batch 71).
  Marking an entry is not a rebuild and still works
  beside a blocked list.
  A protected document refuses insert, update, and
  marking alike, mutating nothing. Update Fields
  (batch 24) does not rebuild these lists — the
  engine's field update regenerates the table of
  contents only — and both panels say to use their own
  Update button instead of that button claiming every
  field.
- **Screenshot fixture**: `WC_SHOT=1
  WC_DEMO_BATCH25=1` scripts two Figure captions in
  the sample, a table of figures for them at the top,
  and two marked index entries, with the index panel
  open showing the marked count (fixture-only harness,
  same guards as every demo flag).

## Known gaps

- No AutoCaption (the table of authorities panel
  shipped in batch 27, `docs/AUTHORITIES.md`),
  and no remove for a
  table of figures or index (the engine has no remove
  command; delete the field paragraph and its entries
  by hand). Concordance-file marking and index
  language/sort options are not offered.
- A generated list sharing a paragraph with another
  generated list, or nested in one, must be moved into
  its own paragraph before insert/update (see above);
  the panel heading says so instead of updating only
  the first list it finds.
- Screenshot is Xvfb/lavapipe, not real-display proof.
