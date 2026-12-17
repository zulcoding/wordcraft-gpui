# Preferences persistence (batch 42)

The frontend now saves and restores the
engine's whole per-user preferences record
(`session.prefs`, the engine's own serde
record) between runs, as the engine expects
the frontend to. The AutoCorrect panel
(batch 41, `docs/AUTOCORRECT.md`) was the
first panel whose changes persist; since
batch 44 (`docs/OPTIONS.md`) the Options
panel's proofing and editing toggles —
and since batch 45 its view and regional
choices (paper colour, text smoothing,
formatting marks, measurement units,
region) — persist the same way, and every preference
act this frontend offers — AutoCorrect,
Options, the Insert key switch, the toolbar
Spellcheck toggle, Print Markup, and the
Statistics word-count scope — saves the
record after its act.

## Where the file stands

- `WC_PREFERENCES` when set (tests and
  screenshot isolation), else
  `$XDG_CONFIG_HOME/wordcraft-gpui/preferences.json`,
  else `~/.config/wordcraft-gpui/preferences.json`
  — beside the custom dictionary, which keeps
  its own file and its own wiring.
- When no home/config folder is known there
  is nowhere to save: options live in that
  session only, and the panel heading, note,
  and every status say so with the reason.
- The screenshot fixture reads and writes no
  real preferences; its panel states
  session-only (screenshot fixture).
- A symbolic link to a regular file is
  followed: loading reads the target and
  saving lands on the target, with the link
  itself standing — a linked config file is
  the user's own arrangement. A dangling
  link is not a first run: it is named as
  unusable and never replaced.

## Load, save, and honesty

- **Load once at startup**, before the
  fixture, any panel, or the first paint, into
  the first document's session. The standing
  record then carries into every document
  opened or recovered after, so opening a
  document never resets the user's options
  and a later save never overwrites them with
  a fresh session's defaults. Loading and
  restoring book no dirty flag, content
  revision, or undo step.
- **Whole-record round-trip.** The file is
  the engine's `Prefs` JSON whole, so a save
  after an AutoCorrect change drops no other
  preference standing in the session. The
  AutoCorrect lists pass the engine's own
  `cleaned()` validation on load and
  restore, so duplicate, overlong, or
  unbounded saved entries cannot enter the
  session; a list an act changes is written
  cleaned, while a list the session did not
  touch stands in the file as it was (next
  bullet) and cleans again on the next load.
- **Unknown, newer, and damaged content is
  preserved, never projected away.** The
  engine's reader is lenient — it defaults
  what it cannot represent — so the frontend
  keeps the raw JSON object beside the
  preferences it projects from it, and a
  save merges the session record over that
  raw object node by node. A preference a
  newer version added (top-level, or nested
  inside AutoCorrect, markup, or marks), a
  newer value of a known field, and a
  damaged sub-value all survive an
  AutoCorrect toggle untouched, as long as
  the session did not change that very node;
  the known preferences the session did
  change save. A damaged AutoCorrect field
  defaults for the session alone — the
  recoverable options, entries, and
  exceptions beside it still load — and its
  raw value stands preserved in the file.
  The one refusal: a change that would
  replace a value this version cannot read
  at all (adding an entry while the saved
  entries stand damaged, toggling while the
  whole AutoCorrect sub-record stands
  unreadable) refuses the save, names the
  field, and preserves the file; fix or
  remove it and change an option to save
  again. A record whose known fields cannot
  be parsed at all (a newer markup value, a
  wrong-typed option) likewise refuses whole
  rather than partially projecting over it.
  Legacy records keep working: an empty
  object is pure defaults, a sparse record
  defaults the rest and only gains keys the
  session actually moves, and the legacy
  `units` key migrates as the engine states
  it (batch 43): an older value other than
  inches — the old default, not a choice —
  carries over into the session as
  `measurementUnits` on load when the record
  carries no `measurementUnits` of its own,
  so the standing choice is honoured rather
  than merely retained in the file while the
  session follows the region. Inches itself
  projects as follow the region, a legacy
  value this version cannot read migrates
  nothing, and a record carrying
  `measurementUnits` (null included) is the
  newer record the legacy key beside it
  cannot override. The raw legacy key stands
  in the file — a save that does not move
  measurement units retains it and writes no
  new key — until measurement units are
  actually set (a unit, or follow the
  region), which supersede and remove it. "Saved" in the heading means the
  known preferences stand in the file as
  verified — preserved unknown content
  beside them does not change that claim,
  and the read-back after a save verifies
  the merged record, unknown content
  included.
- **An unrecognized object is refused.** A
  non-empty JSON object holding no
  recognized preference at all does not look
  like a preferences record: it is named
  unusable at startup and refused at save
  time, bytes preserved, so a misconfigured
  `WC_PREFERENCES` path cannot have another
  program's JSON accepted as defaults and
  then replaced. A record with at least one
  recognized preference plus unknown content
  is the opposite case and merges as above.
- **Atomic save after each preference act
  that changes preferences** — an
  AutoCorrect option toggle, entry
  add/delete, or exception add/delete (an
  already-standing exception changes
  nothing and saves nothing), an Options
  toggle or view / regional choice, the
  Insert key switch, the toolbar
  Spellcheck toggle, Print Markup, or the
  Statistics word-count scope (batches
  44–45). The
  record is written to a fresh temporary file
  beside the target (created exclusively,
  0600 on Unix, so a planted name or link
  beside the target is never followed) and
  renamed over it, with parent folders
  created, so a crash or failed write never
  leaves a torn file. The written file is
  read back through the preferences path and
  held against the record saved before
  success is claimed.
- **Missing file** is the ordinary first run:
  defaults stand, and the first preference
  change creates the file (launching alone
  creates no config files). An empty file
  counts as missing. Until that first save
  actually lands, nothing is claimed saved:
  the heading, panel line and note, and
  Reload state that options *will* save on
  the next preference or panel change, with
  nothing saved yet.
- **"Saved" means the disk holds it.** The
  shell keeps the last record verified in
  the file — loaded at startup, or read back
  after a save — and the heading, panel
  line and note, Reload, and no-change
  statuses hold the session record against
  that snapshot. A change no panel act saved
  (an exception the engine auto-adds while
  typing, another preference changed outside
  the panel) stands as **unsaved changes**
  that will save on the next preference or
  panel change, and closing before then
  loses them; that change saves
  the whole record, auto-added exception
  included, and only then is "saved" claimed
  again. External changes to the file after
  verification are caught at the next save
  attempt's commit check, not by re-reading
  the file for every heading.
- **Corrupt, oversized, unreadable, or
  non-regular file** (the read cap is
  16 MiB): defaults stand for that session,
  the startup status names the file and the
  reason, the panel states session-only, and
  the file is **never overwritten** — it may
  still hold the user's preferences in a form
  a person can repair. A FIFO, device,
  socket, or directory standing where the
  file should be is refused at once by a
  non-blocking open whose opened object is
  verified a regular file before any read,
  so startup never hangs on it. Fix or
  remove the file and change a preference
  to save again; no restart is owed.
  Loading never creates, truncates, or
  rewrites the file, and never crashes.
- **The standing target is protected at
  commit time, not only at startup.** A file
  that appears or turns corrupt, oversized,
  unreadable, or non-regular after launch is
  re-checked immediately before the rename,
  its identity (device, inode, length,
  modification time) confirmed unchanged
  right before renaming, re-checking a
  bounded few times if it keeps changing.
  An unusable or unrecognized target refuses
  the save, the act stands in the session,
  the status says not saved with the reason,
  and the standing bytes are preserved for
  repair; fixing or removing the file and
  changing an option again is the explicit
  recovery. A usable record another writer
  saved meanwhile is read as the merge
  baseline at commit time, so its unknown or
  damaged content is preserved exactly as if
  it had stood since startup, while the
  known preferences resolve last-writer-wins
  by atomic rename, never torn. The one
  window no portable rename can close — a
  swap between
  the final identity confirmation and the
  rename itself — is that same last-writer
  race narrowed to an instant; it cannot
  tear the file.
- **Save failure**: the act stands in the
  session, the status says "not saved" with
  the reason, and the heading and panel note
  state session-only until a later change
  saves; the note also states whether an
  earlier verified record is the last known
  to have reached the file, or nothing has
  been verified yet. Persistence is never
  claimed for a save that failed. A record
  that would pass the read cap refuses to
  save before touching the standing file, so
  the frontend never writes a file it would
  refuse to read back.
- The panel heading, the line above the
  sections, the panel note (which names the
  file when saving stands active), the toggle
  labels, and every preference status state
  the same standing: saved to preferences,
  will-save with nothing saved yet, unsaved
  changes, or session-only with the reason.

## Honest limits

- Every preference act this frontend
  offers triggers a save (batches 44–45). A
  change no act saved — an exception the
  engine auto-adds while typing — rides
  along whole in the file when the next
  preference or panel change saves, and
  stands as unsaved changes in the panels'
  wording until
  then; it is never claimed saved before
  that save lands.
- Beyond AutoCorrect and Options there is
  no preferences panel, no per-document
  preferences,
  and no sync between machines or running
  instances: two instances saving at once
  resolve last-writer-wins for the known
  preferences by atomic rename, never a torn
  file; the merge over the standing record
  preserves unknown content, it does not
  reconcile two sessions' known changes.
- Alpha HOLD #6 (real display/GPU) and #11
  (IME) unchanged.
