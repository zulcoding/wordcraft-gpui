# Bibliography and citations (batch 26)

A source manager, insert citation, citation styles,
and a bibliography in the GPUI frontend, on the
engine's own commands (`references.sources` /
`references.citation` / `references.citationStyle` /
`references.bibliography`). No source storage,
auto-tag, citation or entry rendering, bibliography
order, undo grouping, protected guard, or `.docx`
round-trip logic is reimplemented in the bridge or
shell: those are the engine's. This is the slice
batch 25 deferred — the bibliography now stands
behind its source manager instead of as an empty
list.

## What shipped

- **Sources panel** (toolbar Sources), an eighth mode
  of the batch-23 links panel with the same pin
  honesty (document + content revision + selection,
  stale applies refuse, typing edits the fields never
  the document, Tab cycles the form fields, Enter
  saves the source, Esc closes). The heading counts
  the sources, how many are cited, the style in
  effect, and whether a bibliography stands.
- **Style** choice: the engine's twelve styles (APA,
  Chicago, GB/T 7714, GOST name/title sort, Harvard
  (Anglia), IEEE, ISO 690 author-date/numerical, MLA,
  SIST02, Turabian). Switching refreshes every
  citation and rebuilds every generated list, as the
  engine does, and records the style in the document;
  the style already in effect and recorded is an
  exact no-op.
- **Source rows** (first 10, remainder counted): tag,
  author (or corporate author, or title), year, and
  cited count or "not cited", with Cite, Edit, and
  Remove. A cited source's Remove is disabled — its
  citations would keep a stale result pointing at a
  source that no longer stands, so they are deleted
  first. Imported duplicate tags stand as separate
  rows marked "duplicate tag"; citing or editing the
  tag refuses (the engine would act on the first
  behind the picked row's claim), removing takes
  both and the status says how many went. An imported
  tag with leading or trailing spaces (` Smith `) is
  a different source from `Smith`, and editing it
  refuses before anything mutates — trimming the tag
  would overwrite the other source.
- **Add/edit form**: type (Book, Book section, Journal
  article, Periodical, Conference, Report, Website,
  Film, Other), author ("Last, First; Last, First"),
  title, year, publisher, journal, URL, and Add/Save
  source. A new source's tag is made by the engine
  from author and year and the status names it.
  Editing loads the row into the form; fields the form
  does not show (corporate author, city, volume,
  pages, editor, edition, issue, month, day, date
  accessed, DOI) survive an edit exactly, and an
  imported type the panel does not offer stands until
  a type is picked: a field the edit leaves exactly
  as it stands is saved back verbatim, never trimmed
  or revalidated behind the field that changed.
  Saving a source exactly as it stands is an exact
  no-op. A source with no author, corporate author,
  or title refuses instead of standing as an empty
  entry, as do changed fields with control
  characters or over 2,000 characters and a tag — or
  a type the user picked — with spaces, quotes, or
  backslashes a citation field could not carry back.
- **Insert citation** (Cite on a row, with the
  Citation pages field): as in Word it replaces the
  selection, and the status is the citation text as
  it stands. A caret in a header, footer, or note
  refuses — the engine collects and refreshes body
  citations only, so one there would never be listed
  or renumbered; a citation in a table cell works and
  is collected. A selection crossing into, out of, or
  over a generated list's entries (a wrapped
  bibliography's field end included) refuses, forward
  or reverse: replacing it would delete part of the
  list with the selected text. Pages with quotes, backslashes,
  control characters, or over 40 characters refuse
  before any command runs. The caret lands right
  after the new citation even when the chained
  refresh grows or shrinks a bibliography above it
  (or converts a wrapped one there) and shifts its
  block: the bridge tracks the new field uniquely
  through the rebuild instead of trusting the stale
  block, identical citations elsewhere included, so
  typing next continues after the citation.
- **Bibliography**: a title field (empty takes the
  style's default heading — References, Works Cited
  for MLA, Bibliography for Turabian), Insert
  bibliography at the caret, and Update bibliography
  wherever the caret is (disabled with none standing;
  the bridge guards it as an exact no-op besides).
  Inserting again adds another, as Word does, and the
  heading and status count them. A selection is never
  deleted by the insert: it collapses to its end
  first, and a refused insert restores it exactly. A
  caret outside the main text (table, header, footer,
  note) or inside a generated list's entries refuses.
  The status says when the bibliography stands empty
  (no sources yet) or lists every source because none
  is cited yet, instead of dressing either as a
  cited list.
- **Refresh honesty**: the engine refreshes unevenly,
  so the bridge chains the refresh a success claim
  needs, in the same undo step. Editing a source and
  changing style refresh in the engine itself. Adding
  or removing a source beside a bibliography that
  lists every source (nothing cited yet) chains the
  rebuild that lists or drops its entry; beside a
  cited bibliography an uncited add/remove changes no
  list and chains nothing. Citing beside a standing
  bibliography chains the rebuild that lists and
  renumbers it; inserting a bibliography chains the
  citation refresh its numbers need. Update
  bibliography refreshes entries and citations
  together, so their numbers cannot drift apart.
  Every refresh rebuilds *every* generated list in
  the main text (table of figures, index,
  bibliography, table of authorities), and the panel
  does not claim otherwise; Update Fields (batch 24)
  does not rebuild them, and the panel says to use
  Update bibliography instead.
- **Locked and unreachable honesty**: a locked
  generated list in the main text, an unlocked one
  where the rebuild cannot reach it (table, text box,
  header, footer, note, nested, shared paragraph,
  wrapped range after text — batch 25's scan), or a
  locked `CITATION` field in the body blocks every
  action that would refresh, with the reason in the
  heading and those buttons disabled, instead of
  rewriting a locked result or leaving a list stale
  behind a success claim; the bridge refuses besides,
  mutating nothing. Actions that refresh nothing —
  adding a source beside a cited bibliography, citing
  in an author-date style with no bibliography —
  still work beside them. An imported bibliography
  held as a range field counts as present: an update
  converts and rebuilds it, keeping the text after
  its field end. A protected document refuses source,
  citation, style, and bibliography changes alike,
  mutating nothing — the guard's refusal is asked for
  before anything commits (batch 73), so it also
  leaves the AutoCorrect continuation at the caret
  standing: the lowercase-`i` reversal behind an
  auto-capitalised `I ` survives a refused source
  add or edit, source removal, citation insert,
  style change, bibliography insert, and bibliography
  update, and the Backspace after them still restores
  `i`. A refusal past the guard still rolls back to
  the snapshot, and the engine clears that
  continuation there.
- **Screenshot fixture**: `WC_SHOT=1
  WC_DEMO_BATCH26=1` scripts two sources in the
  sample, both cited in the intro, and a bibliography
  at the end, with the sources panel open listing
  both as cited (fixture-only harness, same guards as
  every demo flag).

## Known gaps

- No source import from a Word
  bibliography file (`Sources.xml`) or export, and no
  remove for a bibliography (the engine has no remove
  command; delete the field paragraph and its entries
  by hand). The table of authorities panel shipped
  in batch 27 (`docs/AUTHORITIES.md`).
- The form shows the common fields; the rest (see
  above) are preserved on edit but not editable here
  yet. There is no placeholder citation and no
  suppress-author/year/pages citation options — the
  engine's citation command takes tag and pages only.
- A generated list sharing a paragraph with another
  generated list, or nested in one, must be moved into
  its own paragraph before insert/update (batch 25);
  the panel heading says so instead of updating only
  the first list it finds.
- Screenshot is Xvfb/lavapipe, not real-display proof.
