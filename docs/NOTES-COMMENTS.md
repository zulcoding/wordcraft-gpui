# Notes and comments (batch 21)

Footnotes, endnotes, and comments in the GPUI frontend,
on the engine's own commands (`references.footnote` /
`references.endnote` / `references.notes` /
`references.nextFootnote`, `review.newComment` /
`review.reply` / `review.editComment` /
`review.deleteComment` / `review.resolveComment` /
`review.comments` / `review.nextComment` /
`review.previousComment`). No note or comment logic is
reimplemented in the bridge or shell: numbering, note
placement, comment threading, the protected-document
guard, undo grouping, and `.docx` round-trip are the
engine's.

## What shipped

- **Footnote / Endnote toolbar buttons** (Ctrl+Alt+F /
  Ctrl+Alt+D, Word's shortcuts): the reference mark
  lands at the caret and, like Word, the caret moves
  into the new note so typing writes it — footnotes at
  the page bottom, endnotes at the document end, as
  the engine lays them out. A selection is never
  deleted by the insert: the bridge collapses it to
  its end first, so the mark lands after the selected
  text, which stays. Inserting from a header, footer,
  note, comment, or text box refuses before any
  command runs (the engine's note numbering and
  navigation are body-anchored) with the reason in the
  status bar. A protected refusal also changes
  nothing: the selection collapsed for the insert is
  restored exactly, backward selections included
  (Dot PR #38 P2), and the AutoCorrect continuation
  at the caret stands — the guard's refusal is asked
  for at the collapsed caret before the insert runs
  (batch 69), so the lowercase-`i` reversal behind
  an auto-capitalised `I ` survives a refused
  footnote/endnote and the Backspace after it still
  restores `i` (pinned by
  `refused_note_keeps_autocap_pronoun_continuation`).
- **Back to body** (toolbar, enabled in a note; Esc
  does the same): the caret lands just after this
  note's reference mark in the body, found by scanning
  for the mark itself — right for a note clicked into
  as well as one just inserted. An orphaned note part
  whose mark is gone returns to the document start
  instead of stranding the caret. Pure navigation: no
  dirty flag, no undo step.
- **Comments panel** (toolbar Comments, Ctrl+Alt+M):
  the engine editor layout carries no comment balloons
  (comments live in a pane there), so comments list in
  a panel under the toolbar — heading with thread /
  reply / resolved counts, one row per comment or
  reply (first 50, the remainder counted honestly),
  each with Reply / Edit / Resolve-or-Reopen /
  Delete, Previous/Next anchor navigation (wrapping,
  pure navigation), and one field whose mode the row
  buttons arm (Add on the pinned selection, Reply,
  Edit with the current text loaded). The panel is
  pinned to document + content revision + selection at
  open (same pin as the picture panel) and re-pinned
  after each successful apply or anchor navigation; a
  stale apply refuses with the reason in the status
  bar and changes nothing. Unapplied field text
  survives resolve/delete/navigation refreshes. The
  field has its own focus: typing never leaks into
  the document; Enter applies, Esc closes.
- **Comment honesty**: empty text refuses before any
  command (an accidental Enter never anchors a blank
  thread); the `review.comments` reply is held exact
  (batch 96) — the engine always sends `id`, `author`,
  `date`, `resolved`, `parent`, `text`, and `anchor`
  on every row, so a missing or mistyped one (or a
  dropped row, which would break the ancestor walk
  the thread status is judged on) is an unavailable
  list, never a defaulted `resolved` flipping the
  Resolve/Reopen toggle, a reply dressed as a root,
  or a non-position anchor claiming Previous/Next
  can land; empty author/date/text, a root's null
  parent, and an unanchored row's null anchor stand
  as sent. Unavailable and genuinely empty stand
  apart (batch 97, Dot PR #114 P3): a malformed or
  refused `review.comments` read heads the panel
  "comment list unavailable" with its reason and
  every act refuses as unavailable before any
  command runs, while only a list actually read and
  empty heads it "none yet" — and only a read list
  that does not carry an id reports that comment
  may have been deleted. An unsent Reply/Edit draft
  whose refresh cannot read the list stands blocked
  in its mode, draft and intent kept — it never
  resets to Add on an unread list, so Enter cannot
  anchor a new root at the re-pinned selection; the
  next Enter re-reads first and applies only with
  its target standing, and only a read proving the
  target gone resets it to Add (that Enter stops;
  a second explicit Enter adds it as new, and a held
  Enter's key-repeat never counts as that second
  submit — batch 98, Dot PR #115 P3); unknown
  ids refuse before
  any command (the engine would checkpoint a no-op
  delete); editing to
  the same text is a no-op with no checkpoint;
  resolve/reopen toggles the whole thread judged on
  the effective thread status (the row or any
  ancestor resolved); a resolved thread refuses
  replies and edits until it is reopened — judged on
  the same status, nested replies included — because
  the engine would otherwise add an unresolved reply
  under a resolved root, a mixed thread that
  save/reopen preserves (Dot PR #38 P2; reopen first,
  then reply, the typed field survives). A legacy
  file that already carries that mix (resolved root,
  unresolved nested reply) reads resolved on every
  row — heading count, row label, and dimming alike —
  and its nested row offers Reopen: one click
  reopens the whole thread, then reply/edit work
  (Dot PR #38 r2 P2, fixture-docx tested); delete
  removes the comment with its replies and anchor
  marks, the anchored
  text stays. A comment whose anchor sits in a story
  nothing shows is labelled "anchor not shown" —
  Previous/Next cannot land on it, but it can still be
  replied to, resolved, or deleted. At a collapsed
  caret a new comment anchors the word at the caret,
  as Word does. A document protected for comments
  accepts the comment acts — add, reply, edit,
  resolve/reopen, and delete — and still refuses
  footnotes (batch 80, Dot PR #96 P3, pinned by
  `notes_and_comments_protected_honesty`: each act
  lands through the panel's bridge calls while the
  anchored body text, the selection, and the
  protection itself stand); a read-only document
  refuses both —
  the engine guard, surfaced in the status bar. A
  protected comment add, reply, edit, resolve, or
  delete also changes nothing and leaves the
  AutoCorrect continuation at the caret standing:
  the guard's refusal is asked for at the standing
  selection before the act runs (batch 79), so the
  lowercase-`i` reversal behind an auto-capitalised
  `I ` survives it and the Backspace after it still
  restores `i` (pinned by
  `refused_comment_acts_keep_autocap_pronoun_continuation`).
  A refusal past the guard still fails in the run,
  and the engine clears the continuation there.
- **P3 (Dot PR #37, PR #38)**: orientation tests with
  asymmetric margins and a gutter
  (`orientation_asymmetric_margins_and_gutter`,
  `orientation_preflight_uses_rotated_margin_sum_at_boundary`)
  — margins rotate with the paper and round-trip
  exactly, the gutter is preserved, a turn that only
  strands the columns because the gutter counts in
  the turned text width refuses and changes nothing,
  and with top+bottom ≠ left+right in both directions
  the preflight judges the rotated (top+bottom) sum
  at the exact fit boundary: 2 pt over refuses,
  exact fit turns.
- **P3 (Dot PR #38, batch 22)**: that mixed fixture
  rendered in the real comments panel — the nested
  row offers Reopen and clicking that same row's
  button reopens the whole thread in one click,
  through GPUI dispatch
  (`gpui_dispatch_mixed_thread_reopen_same_row`).
- **Screenshot fixture**: `WC_SHOT=1 WC_DEMO_BATCH21=1`
  scripts a sentence with a typed footnote and a
  comment thread on the sample with the comments
  panel open (fixture-only harness, same guards as
  every demo flag).

## Known gaps

- No footnote/endnote options (placement, number
  format, restart), custom marks, convert
  footnotes↔endnotes, or note separator editing yet;
  the engine commands exist, the panel does not.
- Next-footnote navigation is bridge-only
  (`next_footnote`); there is no toolbar button for it
  yet, and endnotes have no engine next command.
- Comment text is edited plainly (the engine's
  `review.editComment` replaces the text); formatting
  inside an existing comment from a file survives
  until that comment is edited here. No comment
  balloons beside the page, no author/initials
  settings, no delete-all-resolved.
- Screenshot is Xvfb/lavapipe, not real-display proof.
