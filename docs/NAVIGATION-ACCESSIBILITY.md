# Navigation + accessibility checker (batch 33)

A navigation/accessibility panel in the GPUI
frontend. The outline is the engine's own heading
and bookmark targets (`link.targets`, batch 23)
and the findings are the engine's own checker
(`file.accessibility`, a pure command): alt text,
heading order, contrast (WCAG ratio), table
headers and alt text, merged/blank table parts,
floating objects, blank-paragraph runs,
non-descriptive link text, document title, and
default language. No heading rule, contrast
ratio, or alt-text judgement is reimplemented in
the bridge or shell. The bridge parses the
report, lands the caret where a finding stands,
and runs a one-click fix only from the exact
allowlist of actions the pinned engine offers —
no command string from a report is ever run
blind.

This is document accessibility (what a screen
reader meets in the file), distinct from the
shell's own accesskit model in
[PERF-A11Y.md](PERF-A11Y.md); neither is a
screen-reader session claim.

## What shipped

- **Navigate panel** (toolbar Navigate), a
  fifteenth mode of the batch-23 links panel with
  the same pin honesty (document + content
  revision + selection at open, re-pinned after
  each jump or fix; a stale click refuses with
  the reason and changes nothing; Esc closes;
  Save and undo/redo still act). The checker runs
  only for this mode — opening Link or Forms does
  not pay a whole-document scan. The heading
  counts the body headings and bookmarks and the
  findings by severity; at the engine's
  500-finding cap it says the first 500 are shown
  and more may stand, instead of claiming a
  complete count.
- **Outline**: body headings in document order,
  indented by level, the heading the caret stands
  under marked; an empty heading says so instead
  of showing a blank row. Clicking jumps the
  caret to the heading's start (pure navigation:
  no dirty flag, no revision bump, redo kept);
  a row whose block is no longer a heading
  refuses instead of landing on whatever moved
  there. Visible bookmarks list below and jump
  selecting their text, as the Bookmark panel's
  Go does. Both lists page 20 at a time with
  Previous / Next (the pager states the range,
  e.g. 21–25 of 25), so headings and bookmarks
  past the first page stay reachable; a heading
  row jumps only while that exact heading (block,
  level, and text) still stands. Headings inside
  tables are not in
  the outline — the engine's target list is
  body-block anchored — and the panel says so.
- **Findings**: errors first, as the engine
  orders them, each with its severity, the
  engine's issue wording, and its fix wording
  where the engine gives one (the one
  command-shaped fix, for a missing document
  title, is said in words). Findings page 30 at a
  time (Previous / Next, or PageUp / PageDown), so
  finding 31 and past are reached directly instead
  of fixing the first page away; rows keep their
  absolute index, so a later-page jump or fix is
  verified against exactly the row shown and a
  stale one refuses. Paging a stale panel refuses
  too — Recheck first, then page the fresh list;
  a jump, fix, or recheck keeps the page, clamped
  to the refreshed list. Clicking a finding selects
  the object or link text it is about, or lands
  the caret at its paragraph. A document-wide
  finding (no title, no default language) has
  nowhere honest to land: its row is unavailable
  and says it is about the whole document.
- **One-click fixes**: where the engine offers
  an action this bridge allowlists — Mark as
  decorative, In Line with Text, Repeat Header
  Rows, parameters exact — a fix button stands
  beside the finding. The bridge re-runs the
  checker and acts only when the item at the
  clicked index is still exactly the one shown,
  lands on it first (the engine's action runs at
  the finding), then runs the command; a refusal
  (a protected document, through the engine
  guard) is asked for at the finding before
  the landing commits (batch 68) and changes
  nothing — the selection, formatting
  Backspace had carried at that caret
  (batch 67, pinned by typed style), and the
  AutoCorrect continuation waiting there
  (the lowercase-`i` reversal behind an
  auto-capitalised `I `, pinned by the
  Backspace after the refusal) all stand as
  the refusal found them; landing on the
  finding to run the fix must not eat the
  waiting style or the reversal behind a
  refusal. A fix that runs keeps the landing. The status reports the fix and how
  many findings the recheck still reports —
  never a clean claim the recheck did not make.
  An engine action outside the allowlist, or
  with changed parameters, is not offered as a
  button; its fix wording still stands.
- **Recheck** (button or Enter): re-snapshots
  the outline and findings as they now stand.
  It is deliberately not pin-gated — it is how a
  stale panel recovers without closing — and it
  edits nothing. Typing in the panel never
  reaches the document (there is no field to
  type in; keys are swallowed like the TOC
  mode's).
- **Screenshot fixture**: `WC_SHOT=1
  WC_DEMO_BATCH33=1` scripts a skipped heading
  level, a "click here" link, a picture whose
  alt text is its file name, and a table with no
  header row, with the navigate panel open over
  the outline and findings (fixture-only harness,
  same guards as every demo flag).

## Known gaps

- No page thumbnails and no heading
  promote/demote/move (Word's Navigation Pane
  pages and Outline view) — the outline jumps,
  it does not restructure. No search box over
  headings or findings; long lists page a screen
  at a time rather than scrolling or filtering.
- Findings without an engine action are fixed
  where they stand (the Picture panel's alt
  text, the heading style buttons, the link
  panel), not from this panel; the document title
  is set in the Properties panel (batch 34), and
  there is no default-language editor yet, so that
  finding only reports.
- The checker is the engine's rule set, not a
  WCAG conformance audit: "no findings" means
  this checker reports nothing, not that the
  document is accessible. No screen-reader
  session has been run against the shell or the
  documents it writes.
- Screenshot is Xvfb/lavapipe, not real-display
  proof. Alpha HOLD #6 (real display/GPU) and
  #11 (IME) unchanged.
