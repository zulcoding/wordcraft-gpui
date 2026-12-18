# Table of authorities (batch 27)

A table of authorities in the GPUI frontend, on the
engine's own commands (`references.markCitation` /
`references.tableOfAuthorities` /
`references.updateAuthorities`). No entry sorting,
page-number, undo grouping, protected guard, or
`.docx` round-trip logic is reimplemented in the
bridge or shell: those are the engine's.

This is the generated list batches 25–26 deferred
(the bibliography shipped in batch 26,
`docs/BIBLIOGRAPHY.md`). It follows the same panel
and honesty pattern, so no new surface was invented
for it.

## What shipped

- **Authorities panel** (toolbar Authorities,
  Alt+Shift+I — Word's Mark Citation shortcut), a
  ninth mode of the batch-23 links panel with the
  same pin honesty (document + content revision +
  selection at open, re-pinned after each apply; a
  stale apply refuses with the reason and changes
  nothing; typing edits the field, never the
  document behind it; Enter marks, Esc closes; Save
  and undo/redo still act). The heading counts the
  marked citations and distinct entries and says
  whether a table stands, or why insert/update would
  refuse (below).
- **Mark citation**: the Citation (long form) field,
  prefilled from a one-line selection as Word's
  dialog. Marking keeps the selection; the hidden
  `TA` mark stands at its end. Marking the same
  authority again is how its page list grows, so the
  status reports the entry's mark count instead of
  refusing a duplicate. A caret outside the body
  refuses (the table collects body marks only, so a
  header/footer/note mark would never be listed;
  marking in a table cell works and is collected),
  as does marking inside a generated list's entries
  (the next rebuild deletes them, new mark
  included). Entry text the engine would silently
  rewrite — quotes it strips, a backslash its field
  parse would read as a switch, control characters,
  over 200 characters — refuses before any command
  runs. Marking rebuilds nothing, so it still works
  beside a locked or unreachable generated list; a
  standing table lists the new mark only after
  Update table, and the mark status says so.
- **Marked entries** (first 10, remainder counted):
  distinct entries in first-marked order with their
  mark counts, parsed exactly as the engine's
  rebuild parses them (the first quoted string of a
  `TA…` field). An imported mark's category (`\c`)
  does not group and its short form (`\s`) does not
  rename — the engine does neither, and the panel
  note says categories are not grouped. A mark with
  no quoted entry counts as the empty entry the
  rebuild lists, shown as `(empty entry)`, never
  hidden.
- **Insert table** at the caret: the engine writes
  its fixed "Table of Authorities" heading, so no
  title is offered. A selection is never deleted —
  it collapses to its end first, the table lands
  after the selected text, the caret lands after
  the table at the text the insert split from, and
  a refused insert restores the exact selection. A caret outside the
  main text (table, header, footer, note) or inside
  a generated list's entries refuses. Inserting
  again adds another table and the heading/status
  count them; with no marked citations the status
  says the table is empty, never dressed as a
  populated one.
- **Update table** rebuilds entries and page numbers
  wherever the caret is, disabled with no table (the
  bridge guards it as an exact no-op besides). An
  imported table held as a range field counts as
  present: an update converts and rebuilds it,
  keeping the text after its field end. The selection
  stands on the same text after the rebuild however
  the entries above it grew or shrank, backward
  selections included; a caret inside the entries
  moves to the first paragraph after them — the text
  following the table, or the following table's first
  cell when a table follows — so typing cannot land
  in an entry the next update deletes. When the
  entries end the document there is no text after
  them for the caret to move to, and the update
  refuses, changing nothing, until the caret stands
  in the main text.
- **Page numbers after repagination**: the engine
  reads a list's page numbers from a layout without
  that list's entries, so a table inserted or grown
  above a mark would list the page the mark stood
  on before the entries pushed it on. Correcting
  only this table is not enough: a corrected entry
  that wraps to another line can push a figure
  caption or an index mark across a page boundary,
  and a table of figures or index held still during
  the correction would keep listing the page from
  before the wrap. Insert and update therefore
  rebuild *every* generated list — authorities,
  figures, index, and the bibliography beside them —
  one list at a time with its entries held in place
  as placeholders of the same height and the other
  lists held at their current height, repeating the
  whole sequence until no list's entry texts change.
  The placeholders wear a temporary clone of the
  entry style — and so does every other main-text
  paragraph in that style while the sequences run,
  carriers and bounding paragraphs included, under
  the one clone identity: layout drops a
  contextual-spacing gap only between paragraphs of
  the same style, so placeholders or held-still
  carriers wearing clone ids of their own would
  invent the entry style's gap at same-style bounds,
  lay the marks out below height the restored
  document does not have, and list a later page
  than the one they stand on, stably. Renaming the
  whole style at once keeps each pass layout's
  bounds exactly the restored document's; everything
  is renamed back before the action returns.
  That final unchanged sequence is the verification:
  every label in it was computed on the layout the
  document finally stands at, so the listed pages
  are the pages the marks and captions stand on in
  the rebuilt document, and a chosen tab leader
  survives each list's pass. If the labels do not
  stabilize within the bounded sequences, the
  insert/update refuses and changes nothing rather
  than leaving a stale label standing. An insert
  into an empty paragraph first takes out the
  empty head the selection probe split off above
  the heading and
  rebuilds every list on that final structure, so
  no label counts a paragraph the document no
  longer has. An imported table of figures or
  index whose carrier paragraph is styled as an
  entry and stands immediately after this table's
  entries is a boundary, not another entry: while
  it stands held still during this table's pass it
  is neither taken for an entry here nor deleted
  as one by the engine rebuild — even where the
  entry style carries a contextual-spacing gap, so
  the bounds either side of it keep the height the
  restored document gives them — and it survives
  with its style, field, and recomputed labels.
  Placeholders, probes, and held-still markers are
  gone before the action returns, and the whole
  insert or update is one undo step.
- **Generated-list honesty**: insert and update
  rebuild *every* generated list in the main text —
  table of figures, index, bibliography, table of
  authorities — because that is the engine's
  rebuild, and the panel does not claim otherwise.
  So a locked list in the main text, or one the
  rebuild cannot reach (in a table, text box,
  header, footer, or note, nested in another list,
  sharing a paragraph with one, a range field
  following text in its paragraph, an unbalanced
  range start, or a range closed beyond the
  engine's 10,000-block search), blocks
  insert/update with the reason in the heading and
  the buttons disabled; the bridge refuses besides,
  mutating nothing. Marking is not a rebuild and
  still works beside them. A protected document
  refuses marking, insert, and update alike,
  mutating nothing — the guard's refusal is asked
  for before anything commits (batch 72), so it
  also leaves the AutoCorrect continuation at the
  caret standing: the lowercase-`i` reversal
  behind an auto-capitalised `I ` survives all
  three refusals, and the Backspace after them
  still restores `i`. A refusal past the guard
  still rolls back to the snapshot, and the
  engine clears that continuation there. Update
  Fields (batch 24) does not rebuild this table —
  the engine's field update regenerates the table
  of contents only — and the panel says to use
  Update table instead.
- **Screenshot fixture**: `WC_SHOT=1
  WC_DEMO_BATCH27=1` scripts two marked legal
  citations in the sample and a table of authorities
  above them, with the authorities panel open showing
  the marked count, both entries, and the first
  citation prefilled (fixture-only harness, same
  guards as every demo flag).

## Known gaps

- No category (`\c`) or short-form (`\s`) marking,
  no passim / page-range / formatting options, and
  no category headings in the table — the engine
  marks and lists the long form only, and the panel
  does not claim more. No Mark All (the engine has
  none for citations), and no remove for a table of
  authorities or a mark (the engine has no remove
  command; delete the field paragraph and its
  entries, or the hidden mark, by hand).
- A generated list sharing a paragraph with another
  generated list, or nested in one, must be moved
  into its own paragraph before insert/update (see
  above); the panel heading says so instead of
  updating only the first list it finds.
- Screenshot is Xvfb/lavapipe, not real-display
  proof. Alpha HOLD #6 (real display/GPU) and #11
  (IME) unchanged.
