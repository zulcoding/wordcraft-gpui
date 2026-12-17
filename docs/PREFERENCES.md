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
  beside the target and renamed over it, with
  parent folders created, so a crash or failed
  write never leaves a torn file. The written
  file is read back and held against the
  record saved before success is claimed.
- **Missing file** is the ordinary first run:
  defaults stand, and the first AutoCorrect
  change creates the file (launching alone
  creates no config files). An empty file
  counts as missing.
- **Corrupt, oversized, or unreadable file**
  (the read cap is 16 MiB): defaults stand for
  that session, the startup status names the
  file and the reason, the panel states
  session-only, and the file is **never
  overwritten** — it may still hold the user's
  preferences in a form a person can repair.
  Fix or remove it and restart to save again.
  Loading never creates, truncates, or
  rewrites the file, and never crashes.
- **Save failure**: the act stands in the
  session, the status says "not saved" with
  the reason, and the heading and panel note
  state session-only until a later change
  saves. Persistence is never claimed for a
  save that failed. A record that would pass
  the read cap refuses to save before touching
  the standing file, so the frontend never
  writes a file it would refuse to read back.
- The panel heading, the line above the
  sections, the panel note (which names the
  file when saving stands active), the toggle
  labels, and every AutoCorrect status state
  the same standing: saved to preferences, or
  session-only with the reason.

## Honest limits

- Only AutoCorrect acts trigger a save. Other
  preference changes standing in the session
  (for example Print Markup or check-spelling)
  ride along whole in the file when an
  AutoCorrect change next saves, and restore
  with the record at startup, but their own
  panels do not claim to save and do not save
  on their own yet. The same holds for an
  exception the engine auto-adds while typing:
  it persists when a later AutoCorrect panel
  change saves, not before.
- There is no preferences panel beyond
  AutoCorrect, no per-document preferences,
  and no sync between machines or running
  instances: two instances saving at once
  resolve last-writer-wins by atomic rename,
  never a torn file, but also never a merge.
- Alpha HOLD #6 (real display/GPU) and #11
  (IME) unchanged.
