# Preferences persistence (batch 42)

The frontend now saves and restores the
engine's whole per-user preferences record
(`session.prefs`, the engine's own serde
record) between runs, as the engine expects
the frontend to. The AutoCorrect panel
(batch 41, `docs/AUTOCORRECT.md`) is the
first panel whose changes persist: its
options, replacement entries, and exceptions
survive a restart. No other panel claims
persistence yet.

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
  `cleaned()` validation on load, restore,
  and save, so duplicate, overlong, or
  unbounded saved entries cannot enter the
  session.
- **Atomic save after each AutoCorrect act
  that changes preferences** — an option
  toggle, an entry add/delete, an exception
  add/delete (an already-standing exception
  changes nothing and saves nothing). The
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
  defaults stand, and the first AutoCorrect
  change creates the file (launching alone
  creates no config files). An empty file
  counts as missing. Until that first save
  actually lands, nothing is claimed saved:
  the heading, panel line and note, and
  Reload state that options *will* save when
  changed in the panel, with nothing saved
  yet.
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
  that will save on the next AutoCorrect
  panel change, and closing before then
  loses them; the next panel change saves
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
  remove the file and change an option in
  the panel to save again; no restart is
  owed. Loading never creates, truncates, or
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
  An unusable target refuses the save, the
  act stands in the session, the status says
  not saved with the reason, and the standing
  bytes are preserved for repair; fixing or
  removing the file and changing an option
  again is the explicit recovery. A usable
  record another writer saved meanwhile is
  replaced: concurrent valid saves resolve
  last-writer-wins by atomic rename, never
  torn and never merged. The one window no
  portable rename can close — a swap between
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
  labels, and every AutoCorrect status state
  the same standing: saved to preferences,
  will-save with nothing saved yet, unsaved
  changes, or session-only with the reason.

## Honest limits

- Only AutoCorrect acts trigger a save. Other
  preference changes standing in the session
  (for example Print Markup or check-spelling)
  ride along whole in the file when an
  AutoCorrect change next saves, and restore
  with the record at startup, but their own
  panels do not claim to save and do not save
  on their own yet; until that save they
  stand as unsaved changes in the AutoCorrect
  panel's wording. The same holds for an
  exception the engine auto-adds while typing:
  it persists when a later AutoCorrect panel
  change saves, not before, and is stated
  unsaved until then.
- There is no preferences panel beyond
  AutoCorrect, no per-document preferences,
  and no sync between machines or running
  instances: two instances saving at once
  resolve last-writer-wins by atomic rename,
  never a torn file, but also never a merge.
- Alpha HOLD #6 (real display/GPU) and #11
  (IME) unchanged.
