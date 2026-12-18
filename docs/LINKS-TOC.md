# Hyperlinks, bookmarks, table of contents (batch 23)

Hyperlinks, bookmarks, and a table of contents in the
GPUI frontend, on the engine's own commands
(`insert.link` / `insert.removeLink` / `link.targets` /
`insert.bookmark` / `insert.deleteBookmark` /
`edit.goto` / `references.toc` / `references.updateToc`
/ `references.removeToc`). No link, bookmark, or TOC
logic is reimplemented in the bridge or shell: link
formatting and the Hyperlink style, display-text
retyping, bookmark marks, heading `_Toc` bookmarks,
TOC entries with page numbers and PAGEREF fields, undo
grouping, the protected guard, and `.docx` round-trip
are the engine's.

## What shipped

- **Link panel** (toolbar Link, Ctrl+K — Word's
  shortcut): Text to display (prefilled from a one-line
  selection, as Word's dialog) and Address (prefilled
  with the selection's current link) fields, Apply link
  (Enter), Remove link (disabled with no link at the
  selection), and Place in this document targets — Top
  of the Document, headings (first 20, remainder
  counted), and visible bookmarks — each applying the
  link to that place with the display text riding
  along. A collapsed caret inserts the display text
  linked (the address itself when no text is given); a
  one-line selection with different display text is
  retyped, as Word does; a selection that cannot be
  retyped (several paragraphs, breaks, pictures, a
  field result) keeps its own text and the engine's
  warning becomes the status bar message instead of a
  success claim. The heading reports the selection's
  link honestly: one uniform address, mixed, or none —
  never the first run's address for a mixed selection.
  Re-applying the address the selection already
  uniformly carries, with its own text, is a no-op with
  no checkpoint; removing where no link stands is
  likewise a no-op. Display text is literal — its
  leading/trailing spaces are never trimmed, so an
  unedited prefill that includes the selection's
  spaces stays that no-op while spaces added around
  the text are an edit that retypes it (only an empty
  field means keep-the-selection / use-the-address; a
  spaces-only field is literal display text). Bad
  addresses (empty, spaces, over 4096 bytes) and
  multi-line display text refuse before any command
  runs. A protected link insert or removal asks for
  the guard's refusal at the standing selection
  before anything runs (batch 76), so it also leaves
  the AutoCorrect continuation at the caret standing
  — the lowercase-`i` reversal behind an
  auto-capitalised `I ` survives it, pinned by the
  Backspace after it restoring `i`.
- **Bookmark panel** (toolbar Bookmark, Ctrl+Shift+F5 —
  Word's shortcut): name field and Add bookmark
  (Enter) over the selection, one row per visible body
  bookmark (first 50, remainder counted) with Go
  (selects the bookmarked text, pure navigation) and
  Delete (marks only, text kept). Re-adding a name
  moves the bookmark, as Word does, and the status
  says moved vs added; re-adding it over the exact
  range it already covers is a no-op. The selection
  stays on the bookmarked text after an add (the marks
  land inside its offsets, so the bridge puts it back
  on the range, direction kept). Names starting with
  `_` are the engine's hidden bookmarks (`_Toc`,
  `_Ref`) and are refused for add and delete; a caret
  outside the body is refused because the engine's
  bookmark list and Go To are body-anchored — a header
  bookmark would be created where nothing could list
  or jump to it. Invalid names are the engine's
  refusal, unchanged. A protected bookmark add or
  delete asks for the guard's refusal at the
  standing selection before anything runs (batch
  76), so it also leaves the AutoCorrect
  continuation at the caret standing, as above; a
  refusal past the guard (an editable-region caret
  whose delete rewrites protected marks elsewhere)
  still fails in the run, and the engine clears the
  continuation there.
- **TOC panel** (toolbar TOC): heading-level choice
  (1–1 to 1–4, default 1–3), Insert TOC at the caret
  or Replace TOC where the existing table stands,
  Update TOC (rebuild entries and page numbers), and
  Remove TOC (title and entries; headings stay).
  Update/Remove are disabled with no table, and the
  bridge guards them as exact no-ops besides — the
  engine commands would otherwise count as mutations
  for doing nothing. Entries collect heading styles,
  hyperlinked, with page numbers and dot leaders,
  title "Contents"; the caret lands after the table,
  as Word leaves it. Inserting over a selection never
  deletes it: the selection collapses to its end
  first (forward or backward), the table lands after
  the selected text, and a refused insert restores the
  exact selection. A protected refusal is asked for
  at that collapsed caret before shared text is split
  or the insert runs (batch 70), so it splits nothing
  and also leaves the AutoCorrect continuation at the
  caret standing — the lowercase-`i` reversal behind
  an auto-capitalised `I ` survives it, pinned by the
  Backspace after it restoring `i`; the guard's
  wording therefore precedes a shared-text refusal.
  A table of figures (`TOC \c`) is
  not claimed as a table of contents, and neither is a
  TOC inside a table or header — the engine's table is
  body-anchored, so the heading and buttons never
  offer actions that would do nothing. An imported
  TOC range field counts: an update converts and
  rebuilds it, as the engine does, and Remove
  converts then removes it in one undo step (the
  engine's remove alone would leave the range
  standing) — one undo brings the imported range back
  exactly. Text sharing the table's paragraph is not
  part of the table: a range's first or last
  paragraph (a prefix before the field, a suffix
  after it), or the inline field's own paragraph (a
  prefix in a non-`TOCHeading` style — a
  `TOCHeading` prefix is the title — and any suffix
  after the field). Update, replace, and remove split
  it into its own paragraph first — restyling it
  Normal when its TOC style would still claim it as
  title or entry, and moving an inline suffix past
  the entry run so it cannot orphan the old entries —
  so neither the conversion nor the paragraph
  deletion can take it with the table, all inside the
  same undo step; an inline update deletes no
  paragraph, so it leaves shared text where it
  stands. Where a split would orphan the title above
  a shared prefix, or move a section break relative
  to the rebuilt entries (a suffix on the inline
  field's section-carrier paragraph on replace, a
  prefix on a range's carrier first paragraph on
  update/replace), the action refuses and the status
  says to move the text out of the paragraph first;
  a remove still preserves those carrier shapes, the
  break staying after the kept text. A protected
  refusal of update or remove is asked for at the
  standing selection before shared text is split or
  anything runs (batch 71) — of the remove command
  for the engine's own table, of the conversion an
  imported range runs first — so it splits nothing
  and the AutoCorrect continuation at the caret
  survives it as above, pinned by the same Backspace
  reversal; the guard's wording therefore precedes
  a shared-text refusal. A refusal past the guard
  restores text, selection, history, and redo, so
  the split never stands without the action it
  served.
  A locked range field is not claimed. Whether a
  `TOC` field is a table of contents at all is the
  engine's own `FieldCode` parse, never a bridge
  reimplementation, so a quoted argument holding
  `\c`/`\a` text (a `\t` style name, say) is not a
  table of figures and the bridge's target is always
  the table the engine acts on. Two separate tables
  are acted on in the engine's order (its inline
  field before any imported range), each action
  preserving that table's shared text in its undo
  step and leaving the other standing; a second
  inline table sharing the first one's carrier
  paragraph is split off with the shared text on
  remove/replace, and on update refuses and mutates
  nothing (the engine's regenerate clears every TOC
  cache in that paragraph before computing page
  numbers, so an in-place update would destroy the
  other caches and write numbers from the cleared
  state — a long cache pushing a heading over a page
  boundary would leave its entry reading the wrong
  page; section carrier included, move the other
  table out of the paragraph first); a second table
  inside the
  first one's entry run, or nested in an imported
  range's result, would be deleted whole with that
  span, so update, replace, and remove refuse there
  and mutate nothing.
- **Panel honesty** (all three modes, one panel): the
  snapshot is pinned to document + content revision +
  selection at open and re-pinned after each apply; a
  stale apply refuses with the reason in the status
  bar and changes nothing. Typing edits the panel
  fields, never the document behind it (Tab cycles
  fields, Esc closes, Ctrl+K / Ctrl+Shift+F5 switch
  modes, Save and undo/redo still act — an undo makes
  the pin stale, which the heading then says). Typed
  field text a click did not consume survives the
  refresh; reopening the same mode with a current pin
  only refocuses, never erases it.
- **P3 (Dot PR #39)**: accept-all with revisions only
  in a header and a footnote and a clean body — the
  body-anchored change list is empty, yet Accept All
  resolves both stories and reports Resolved, never a
  NoChange that leaves header/note markup pending
  while claiming nothing was there; a second Accept
  All is the exact no-op, and undo + Reject All
  restores the original header and note text
  (`accept_all_header_and_note_revisions_with_clean_body`).
- **Screenshot fixture**: `WC_SHOT=1
  WC_DEMO_BATCH23=1` scripts a bookmark and hyperlink
  in the sample intro plus a table of contents at the
  top, with the link panel open over the linked word
  (fixture-only harness, same guards as every demo
  flag).

## Known gaps

- Links are run hyperlinks: a `HYPERLINK` field's
  result reads as no link in the heading, and Remove
  link does not unwrap fields. Ctrl+click to follow a
  link, link tooltips, and ScreenTip are not wired.
- Bookmarks list and jump in the body only (the
  engine's list); header/footer/note bookmarks in a
  file are neither listed nor deletable here, and
  hidden bookmarks stay hidden. No Sort by name /
  location or Hidden-bookmarks toggle.
- TOC options are levels only: no custom title, tab
  leader, page-number, or style-level choices yet
  (the engine parameters exist), and no Add Text
  outline-level control. Cross-references and captions
  shipped in batch 24 (`docs/CAPTIONS-XREF.md`).
- Screenshot is Xvfb/lavapipe, not real-display proof.
