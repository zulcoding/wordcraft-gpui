# Macros (batch 43)

A macros panel in the GPUI frontend: Word's
View › Macros over the engine's own
`tools.macros` and `tools.recordMacro`. No
macro store, recorder, or runner is
reimplemented in the bridge or shell — the
session's macro map, the recording capture,
and the step replay are the engine's; the
bridge reads the store directly (reading
mutates nothing and a protected document
still lists), runs exactly one intent per
command (the engine would run a define, a
delete, and a run from one call in that
order), parses every answer strictly, and
holds each act to the store as it then
stands, recording included.

## What shipped

- **Macros panel** (toolbar Macros,
  Alt+F8 — Word's shortcut), a
  twenty-fourth mode of the batch-23 links
  panel with the same pin honesty (document
  + content revision + selection at open,
  re-pinned after each act; a stale click
  refuses with the reason and changes
  nothing; Esc closes; Reload re-snapshots
  without the pin, keeping the typed name,
  preset draft, page, and section). The
  macro list reads only for this mode. Two
  sections paint one at a time — Macros
  (the list) and Record & create — so every
  control stays inside the window, and the
  name field paints only in the section
  that uses it: Enter, Tab, typing, and
  Backspace in the list section submit and
  edit nothing, pinned by dispatch test.
- **Session-only, stated everywhere.**
  Macros live in this session only — in no
  document, in no preferences file, gone
  when the session ends. The heading, the
  panel note, and every status say so; a
  new session over the same document
  carries none, and the preferences record
  holds no macro, both pinned by test. A
  macro in a document file (VBA in a
  `.docm`) never runs here — the engine
  keeps such a project as opaque bytes on
  save, and this panel neither lists nor
  executes it.
- **The list** pages six to a page
  (PageUp / PageDown in the list section),
  name order, each row the name as stored,
  its step count, and the first steps'
  command ids. Step parameters never
  paint — a recorded step can carry typed
  text — and a refusal never prints one. A
  macro the panel will not run states why
  in its row, its Run button stands
  disabled, and it still deletes. Every
  Run / Delete button captures the whole
  row — name and steps — and the bridge
  re-verifies it as it stands when the
  click lands; a stale row refuses and
  nothing runs or deletes.
- **Record**: name the macro, Record,
  close the panel (Esc), edit, reopen
  Macros (Alt+F8), Stop recording from the
  banner. The engine captures the mutating,
  caret, and selection commands run in
  between — never the macro commands
  themselves, undo / redo / repeat, or
  template defaults, and never a password
  parameter (recording strips one). A
  command that fails after dispatch is
  captured too, as the engine records it,
  and fails again on Run — stated in the
  panel note, pinned by test. The engine
  command is a toggle, so the bridge gates
  it by intent both ways: Record while a
  recording stands refuses and leaves it
  whole (the toggle would stop and save
  it), and Stop with nothing recording
  refuses (the toggle would start a
  default-named macro). Stopping saves
  under the name, replacing a macro
  standing there — both reports say when
  one stands — and an empty recording saves
  an empty macro, which runs as a no-op.
  Running a macro while recording refuses:
  the engine would capture its steps into
  the recording.
- **Create from preset steps**: Bold,
  Italic, Underline, Align left, Center,
  Align right, Justify — each an engine
  command with no parameters, added to a
  draft in order, duplicates standing.
  Enter in the name field creates. There
  is no arbitrary command and no JSON to
  paste a file command or a password into;
  recording is the only way a macro gains
  other steps, from commands the person
  actually ran. The preset steps are the
  toggle button commands themselves, as
  recording those clicks would capture, so
  running a macro twice toggles back —
  stated in the panel note, pinned by
  test.
- **Run** replays the steps in order at
  the selection. Each step is its own
  engine command: an edit a step lands
  undoes as that command normally undoes
  — a macro is not one undo step — and a
  navigation or no-op step books no undo
  entry at all, as it would run by hand.
  The status says so, pinned by test. The
  audit stands before any step runs, so a
  refused macro lands nothing: an unknown
  command, a dangerous command family —
  `tools.*` (the macro and recording
  commands themselves: the engine skips a
  nested `tools.macros` step, but a
  `tools.recordMacro` step would toggle
  recording mid-run), `file.*`,
  `defaults.*` and `*.setDefault`,
  undo / redo / repeat, and
  `review.restrict` — a password parameter
  anywhere inside a step, a path-backed
  step (below), more than 10,000
  steps (the engine's own run cap), or
  more than 1,000,000 parameter bytes.
  A step that fails for a reason the audit
  cannot see — a table command with the
  caret outside a table, say — stops the
  macro there with the earlier steps
  standing. The error and the status the
  run leaves report a safe structured
  failure — the error category (bad
  parameters, not available, unknown
  command, clipboard empty, or command
  failed) and the macro's step commands —
  and never interpolate the engine's
  message, which can quote a recorded
  parameter whole, in part (a
  two-character bookmark name), or
  transformed (quoted, escaped,
  prefixed), in a form no substring
  redaction can promise to catch; the
  engine runner does not say which step
  stopped, so none is claimed. Every
  macro act — run, record, stop, define,
  delete — leaves a safe status written
  by the bridge on refusal, failure, and
  success alike, never the engine's own
  status quoting a recorded value. The
  mutation the landed
  steps made is booked (layout, revision,
  dirty) even on that error, because the
  engine classifies `tools.macros` pure
  and the bridge books what the steps
  actually did from the undo mark they
  moved, as the header/footer commands
  book theirs.
- **Path-backed steps never run** (Dot
  PR #60 P2). Recording captures the
  commands run, and some carry a file by
  path — inserting a picture or text
  from a file above all. Replaying one
  would reread whatever the file holds
  then, and a failure could print the
  path, so the audit refuses the macro
  whole, before any step lands, and the
  refusal names the step and the
  parameter key, never the path; the
  macro still lists and deletes. Judged
  by effect and parameters, not command
  prefix, the audit enumerates every
  registered command whose spec or
  handler takes a path:
  `insert.picture` and `picture.change`
  (a `data` step beside the path still
  refuses — the path stands recorded),
  `insert.textFromFile`, `insert.object`,
  `styles.copyFrom`, `styles.organizer`,
  `mailings.recipients`,
  `mailings.finish` (it saves the merged
  document to the path),
  `review.compare` / `review.combine`
  (`path` and `original`),
  `references.sources` (`import`),
  `font.add`, `tools.attachTemplate`,
  `tools.updateStyles`,
  `file.listTemplates` (`dir`), and the
  `file.*` path commands — plus the
  whole-effect commands whose file or
  preference effect needs no path
  parameter (`review.addToDictionary`
  writes the custom dictionary,
  `proof.installPack` / `proof.removePack`
  download and install or remove a
  language pack, `proof.packs` with
  `refresh`, `font.remove` /
  `font.loadSystem`, and
  `review.language.preferred` saving a
  default), and a generic rule for a
  command added later: a string
  parameter at any depth under a `path`,
  `file`, `folder`, `directory`,
  `filename`, `dictionary`,
  `customDictionary`, `templatePath`, or
  `templatesFolder` key. The value's
  shape keeps structural parameters
  standing — a shape or equation `path`
  is an array of node indices, and `dir`
  / `template` enums are not folders. A
  hyperlink is document content, not a
  file read, and its form is validated
  explicitly. Exactly four forms stand,
  each stored as document content and
  read by no replay: a web address
  (`http://` or `https://` with an
  authority), a `mailto:` address, an
  in-document anchor (`#` and a name),
  and a plain relative document target —
  one filename segment such as
  `quarterly-notes.docx`, optionally
  carrying a `?query` or `#fragment`,
  with no directory. Everything else
  refuses: a `file:` address, an
  absolute, home-relative, `./` or `../`
  path, a directory-relative path
  (`folder/notes.docx`), a drive or UNC
  path, a protocol-relative address, and
  every other scheme (`tel:`, `data:`,
  `javascript:`, …); no form carries a
  space, a control character, a
  backslash, or a quote. The relative
  target is judged decoded as well as
  spelled (batch 44): every percent escape
  must be well-formed hex — a bare `%`,
  `%2`, or `%zz` refuses — and a decoded
  separator (`%2F`, `%5C`), drive colon
  (`%3A`), control, or dot segment
  (`a%2e%2e`, `notes%2e`) refuses like the
  spelled-out path, while a valid encoded
  filename (`quarterly%20notes.docx`)
  stands stored as recorded. Embedded
  content stands too:
  a picture carried as `data` with no
  path beside it replays its own bytes.
- **Delete** takes the whole row as shown
  and re-verifies it; there is no undo for
  it — the macro lived in this session
  only — and the status says so.

## Limits, stated

- **Names** trim to 1–255 characters with
  no control characters, checked before
  any command runs (the engine stores a
  name exactly as typed, an empty one
  included). A macro already standing
  under an unusable name still lists, runs,
  and deletes by its whole row; only
  naming a new one is checked. Saving over
  a name replaces the macro standing
  there, reported.
- **Capacity**: 1,000 macros list; a
  session carrying more refuses the list
  whole, named, never truncated.
  Defining or recording a new name at the
  limit refuses before anything runs, so
  an act can never land and then lock the
  list it overflowed; replacing a standing
  name adds no row and stands allowed.
  While a recording stands under a name
  not yet saved, its slot is reserved — a
  define that would fill the list past it
  refuses, so stopping can never overflow
  the list it saves into. One macro past
  the step or parameter caps lists and
  deletes; only running refuses, named in
  its row.
- **Protection**: a protected document
  still lists, and define / delete /
  record / stop stand — the macros are the
  session's, not the document's, and the
  engine commands are pure. Running a
  macro with a mutating step on a
  protected document refuses whole, before
  any step — even a caret step the engine
  would have landed before its guard
  refused the edit partway — so no partial
  macro stands there; a caret- and
  selection-only macro still runs and books
  no edit. Editing an exception range by
  macro is not offered; the refusal is
  whole, pinned by test.
- No macro organizer, no copying macros
  between files or sessions, no editing a
  macro's steps after the fact — record or
  define it again under the name to
  replace it. No assigning a macro to a
  key or button.
- Screenshot fixture: `WC_SHOT=1
  WC_DEMO_BATCH43=1` scripts a preset
  macro and a recorded greeting standing
  beside it, the macros panel open over
  them in the list section. Screenshot is
  Xvfb/lavapipe, not real-display proof.
  Alpha HOLD #6 (real display/GPU) and #11
  (IME) unchanged.
