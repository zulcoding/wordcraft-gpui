# Track changes (batch 22)

Track Changes and accept/reject in the GPUI frontend,
on the engine's own commands (`review.trackChanges` /
`review.changes` / `review.nextChange` /
`review.previousChange` / `review.accept` /
`review.reject` / `review.acceptAll` /
`review.rejectAll`). No revision logic is
reimplemented in the bridge or shell: recording
insertions, deletions, moves, and formatting while
tracking is on, the markup layout, the
protected-document guard, undo grouping, and `.docx`
round-trip are the engine's.

## What shipped

- **Track changes toolbar toggle** (Ctrl+Shift+E,
  Word's shortcut; plain Ctrl+E stays Align Center):
  edits are recorded as tracked insertions, deletions,
  and formatting changes while it is on. The setting
  is the document's own — it saves with the file,
  toggling is a dirty, undoable edit, and re-applying
  the current state is a no-op with no checkpoint.
- **Changes panel** (toolbar Changes): heading with
  the body change count and tracking state, one row
  per tracked change in the body (first 50, the
  remainder counted honestly) labelled by kind,
  author, and changed text — or the engine's
  description for a formatting/move change —
  Previous/Next change navigation (wrapping, pure),
  Accept/Reject this change and move to the next
  (Word's default), and Accept all / Reject all. The
  panel is pinned to document + content revision +
  selection at open (same pin as the comments panel)
  and re-pinned after each apply or navigation; a
  stale apply refuses with the reason in the status
  bar and changes nothing. While the panel is open,
  typing and editing chords never edit behind it —
  Esc closes it, then edit; Save, undo/redo (the pin
  then reads stale), Track Changes itself, Find,
  copy, and zoom still act.
- **Accept/Reject honesty**: a ranged selection
  resolves every change inside it; a collapsed caret
  resolves the change around it. With no change at
  the selection, Accept only moves to the next change
  like Word — and the move is pure navigation: no
  dirty flag, no content-revision bump, no undo step,
  redo kept (the bridge rolls the mutating engine run
  back when it left the document content identical,
  keeping only the selection move and the navigated
  style/table target it armed). The status bar says
  it moved, names the targeted change, and says to
  Accept again. A run that resolved nothing and did
  not genuinely land on a change is not navigation:
  with no changes at all, or a ranged selection with
  no change inside it accepted without moving to the
  next (`next = false` — the engine merely collapses
  the range to its start), the outcome is no-change
  and the exact prior state stands, backward
  selection, dirty flag, and undo/redo stacks
  included, so the panel pin stays current for the
  next click (Dot PR #39 r2 P2). `next = false` only
  suppresses the move after a resolution; a caret
  with no change around it still moves onto the next
  change, as Word does.
- **Style revisions at the document start** (Dot
  PR #39 P2): every style-definition change anchors
  collapsed at the document start, so two revisions
  share the exact selection and selection equality
  cannot tell them apart. The bridge mirrors the
  engine's navigated-target identity (which list entry
  Next/Previous or a move-only Accept landed on,
  fenced to content revision + selection + entry; any
  other selection move or edit forgets it). Next
  advances revision to revision and wraps, the panel
  marks the targeted row (`▸`) and pins the identity,
  the status bar names it, and Accept from a plain
  caret at the document start reports a move onto the
  first revision — never a no-change that silently
  arms it. Accept then resolves that revision alone
  and targets the next.
- **Toggling with the panel open** (Dot PR #39 P2):
  the toolbar toggle and Ctrl+Shift+E both act while
  the changes panel is open, re-pinning it with the
  new tracking state and keeping panel focus so
  typing still cannot leak behind it.
  Resolving nothing at all — Accept/Reject/All with
  no changes — changes nothing, redo included.
  With no revision entry standing anywhere (header
  and note markup references the same table, so a
  clean body alone never proves it) that no-change
  outcome returns before anything runs (batch 77),
  so it also leaves the AutoCorrect continuation at
  the caret standing: the lowercase-`i` reversal
  behind an auto-capitalised `I ` survives it, and
  the Backspace after it still restores `i`. A
  ranged selection with no change inside it and
  `next = false`, while a change stands elsewhere,
  still rolls back to the snapshot, and the
  rollback clears the continuation there.
  Accept all keeps tracking on; stopping tracking is
  the separate toggle, never a silent side effect.
- **Protection**: a document protected for tracked
  changes refuses Accept/Reject and turning tracking
  off through the engine guard — its changes stay
  tracked — while typing is still recorded as tracked
  insertions. A read-only document refuses the toggle
  and Accept all. Refusals change nothing and surface
  in the status bar. A refused Accept/Reject/All
  asks for the guard's refusal before anything runs
  (batch 75), so it also leaves the AutoCorrect
  continuation at the caret standing: the
  lowercase-`i` reversal behind an auto-capitalised
  `I ` survives it, and the Backspace after it still
  restores `i`. A refusal past the guard still fails
  in the engine run, and the engine clears the
  continuation there.
- **P3 (Dot PR #38, rendered label Dot PR #39)**:
  the legacy mixed comment thread (resolved root,
  unresolved nested reply) rendered in the real
  comments panel — the nested row's rendered button
  says Reopen (its debug selector carries the painted
  label, `comment-resolve-{id}-reopen`, and the test
  asserts that selector paints and no `-resolve`
  button stands on the row) and clicking that same
  row's button reopens the whole thread in one click
  (`gpui_dispatch_mixed_thread_reopen_same_row`, a
  hand-written legacy `.docx` fixture like the bridge
  test, driven through GPUI dispatch).
- **Screenshot fixture**: `WC_SHOT=1
  WC_DEMO_BATCH22=1` scripts a sentence with a tracked
  insertion, deletion, and bold on the sample with
  the changes panel open (fixture-only harness, same
  guards as every demo flag).

## Known gaps

- The change list is the engine's body-anchored
  Reviewing Pane list: changes in headers, footers,
  notes, and comments are not listed, and the heading
  says "in the body" rather than claiming the
  document has none. Accept all / Reject all still
  resolve those stories too.
- Rows carry no per-row Accept/Reject: changes have
  no id, and a style-definition or table/cell change
  can only be resolved as the navigated target, so
  Previous/Next plus Accept is the honest path.
- No Display for Review (markup on/off) or author
  settings yet. Track Changes Options shipped in
  batches 46–47 as the Options panel's Tracking
  section (show-markup toggles, insert/delete
  marks, changed-lines bar, track formatting,
  revision and move colours, move marks,
  balloons choice with its hidden-deletions
  warning; see `docs/OPTIONS.md`); ink,
  comment display, and the document's
  track-moves toggle
  stand unexposed there, for the reasons that
  document states. Compare shipped as its own
  panel in batch 36 (`docs/COMPARE-VERSIONS.md`);
  Combine is not offered there, for the reason
  stated in that document.
- Screenshot is Xvfb/lavapipe, not real-display proof.
