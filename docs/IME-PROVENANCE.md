# IME composition provenance — analysis for issue #11

Status: **composition stays disabled** (`IME_COMPOSITION_SUPPORTED = false`
in `crates/wc-gpui/src/app.rs`). This document records why, with source
evidence from the pinned GPUI, and specifies the upstream GPUI patch
that would make composition implementable safely. It does **not**
close #11: even after such a patch, real-display proof on Rizky's
machine (Wayland and/or X11, real IME) is still required, and alpha
stays on hold until #6 and #11 are both proven there.

## Verdict

**Provenance is not provable at the GPUI v0.3.0 platform boundary**
(pin `531fd5df2f7fb9c6f8406f885c5254dfa5755ba9`, `Cargo.lock`).
No callback, event, or flag available to the app distinguishes:

1. an IME composition commit from ordinary physical typing,
2. a stale commit (composed before a focus/document switch, delivered
   after it) from a fresh commit in the new context, or
3. a platform request to delete marked/surrounding text belonging to
   the current composition from one belonging to a previous one.

Every app-level workaround for that is a heuristic over timing or
text content. Five Dot review rounds in batch 4 already showed those
heuristics can corrupt or lose input (80 ms guard, tombstone, held
queue — all removed; do not reintroduce). The only sound options are
(a) keep composition disabled at the boundary, as now, or (b) fix
provenance upstream in GPUI. This batch does (a) and specifies (b).

Paths below are relative to the GPUI checkout at the pin
(`~/.cargo/git/checkouts/gpui-*/531fd5d/`); line numbers are at that
exact revision.

## What the app-facing API carries

`EntityInputHandler` (`crates/gpui/src/input.rs:25`) and the platform
`InputHandler` trait it forwards to (`crates/gpui/src/platform.rs:2563`)
expose exactly: `text_for_range`, `selected_text_range`,
`marked_text_range`, `unmark_text`, `replace_text_in_range(range, text)`,
`replace_and_mark_text_in_range(range, text, new_selected_range)`,
`bounds_for_range`, `character_index_for_point`, `accepts_text_input`,
plus newer optional hooks (`selection_bounds_for_range`,
`set_selected_text_range`, `text_length_utf16`,
`text_input_configuration`, `text_input_editable_range`). None of the
mutating callbacks carries a source, a composition/session identity, a
serial, or a focus identity. `PlatformInputHandler` internally knows
the registered `focus_id` (`platform.rs:2286-2292`) but never passes
it to the handler, and `query_accepts_focused_text_input`
(`platform.rs:2503-2512`) is a platform-side eligibility check, not
something delivered with an edit.

`KeyDownEvent` (`crates/gpui/src/interactive.rs:25-35`) is
`{ keystroke, is_held, prefer_character_input }` and `Keystroke`
(`crates/gpui/src/platform/keystroke.rs:18-33`) is
`{ modifiers, key, key_char }`. There is no synthetic/IME flag, no
keycode, no timestamp, no serial.

`prefers_ime_for_printable_keys` exists on the platform trait
(`platform.rs:2744-2746`, default `false`), but `EntityInputHandler`
does not expose it: `ElementInputHandler` hard-wires it to
`accepts_text_input` (`input.rs:297-301`), and neither Linux backend
ever calls `query_prefers_ime_for_printable_keys` (zero call sites
under `crates/gpui_platform_linux/src/`). So on Linux the app has no
routing control either: printable keys are not offered to the IME
before keybinding matching by any app-visible switch.

## Wayland (`zwp_text_input_v3` + `wl_keyboard` + xkb compose)

### Enabling/disabling

`accepts_text_input() == false` does disable the platform IME here:
each frame, `update_ime_enabled` queries the handler and calls
`client.enable_ime()` / `client.disable_ime()`
(`crates/gpui_platform_linux/src/linux/wayland/window.rs:1081-1105`,
called from `frame()` at `window.rs:976`), which send
`text_input.enable()` / `text_input.disable()` + `commit()`
(`.../wayland/client.rs:714-749`). This is what makes the current
Option B sound on Wayland: no composition ever starts, so no commit
is ever synthesized, and ordinary typing is physical `key_char` only.

Note the enable state is re-evaluated per frame, not synchronously
when app state changes, and `disable_ime` only flips
`state.composing = false` (`client.rs:744`) — it does not drain or
invalidate already-queued text-input events (see "Stale delivery").

### Commit delivery: the synthetic KeyDown

`zwp_text_input_v3::Event::CommitString` (`client.rs:2305-2329`):

- A commit whose text is **one byte** (`commit_text.len() == 1`,
  `client.rs:2315`) is **not** delivered as an IME commit at all. It
  is re-packaged as a synthetic `PlatformInput::KeyDown` with
  `modifiers: Modifiers::default()`, `key = commit_text`,
  `key_char = Some(commit_text)`, `is_held: false`,
  `prefer_character_input: false` (`client.rs:2316-2325`). A physical
  press of the same character produces a field-for-field identical
  event (physical path: `client.rs:2216-2221`, same construction from
  `keystroke_from_xkb`). Nothing distinguishes them — this is the
  core provenance failure, and it is deliberate upstream (comment at
  `client.rs:2313-2314`: IBus intercepts `a`/`b`, needed for vim mode).
  Consequences beyond identity: the commit goes through keybinding
  matching and pending multi-stroke handling
  (`crates/gpui/src/window.rs:7032-7202`) as if it were a key press,
  and a held-key repeat timer is *not* armed for it (repeat is armed
  only in the physical `wl_keyboard` path, `client.rs:2223-2260`).
- A commit longer than one byte goes to
  `window.handle_ime(ImeInput::InsertText(text))` (`client.rs:2326`),
  which calls `input_handler.replace_text_in_range(None, &text)`
  (`wayland/window.rs:1510-1512`). Replacement range is always
  `None` on Linux; the app must infer "replace the marked range"
  from its own state.

So one logical operation — "IME committed text" — arrives through
two different channels depending on byte length, and the short form
is indistinguishable from typing. An app that inserts in both
`on_key_down` and `replace_text_in_range` double-inserts or must
guess which channel a given character used; an app that inserts in
only one channel loses the other form. There is no third signal.

### Preedit, ordering, and dropped protocol events

- `PreeditString` only stashes text/range in client state
  (`client.rs:2330-2340`, converting the cursor byte range to UTF-16
  at `client.rs:2336-2339` / `2373-2386`); it is applied on `Done`
  as `SetMarkedText` → `replace_and_mark_text_in_range(None, text, range)`
  (`client.rs:2348-2352`, `wayland/window.rs:1513-1515`), or, with no
  stashed preedit, `DeleteText` → if the app reports a marked range,
  `replace_text_in_range(Some(marked), "")`
  (`client.rs:2361-2366`, `wayland/window.rs:1519-1523`).
- `CommitString` is applied **immediately on receipt**
  (`client.rs:2305-2329`), not deferred to the `Done` that the
  text-input-v3 protocol uses to make a batch of
  commit/preedit/delete-surrounding atomic. Within one batch the app
  therefore sees the commit *before* the preedit update that
  accompanied it, and must already have cleared its marked state in
  the commit handler for the subsequent `DeleteText` to be a no-op
  (it re-queries `marked_text_range()` at delivery time,
  `wayland/window.rs:1520-1522` — whatever composition is current
  *then* is what gets deleted, with no identity check).
- `Done`'s serial is recorded and used only to decide whether to
  re-send the cursor rectangle (`client.rs:2341-2360`); a stale or
  mismatched serial does not stop `SetMarkedText`/`DeleteText` from
  being delivered. That part is protocol-correct, not a bug: per
  text-input-v3, a `done` whose serial differs from the client's
  commit-request count must still have its edit changes evaluated
  and applied as normal — the serial only constrains *state*
  updates (see item 3 of the patch spec). What is missing is the
  separate focus/session check: nothing distinguishes a batch for
  the live entered surface/session from one for a dead one.
- `delete_surrounding_text` has **no handler arm**; it falls into the
  wildcard `_ => {}` (`client.rs:2368`). An IME asking to delete
  surrounding text (backspace handling inside composition,
  autocorrect rewrites) is silently ignored, desynchronizing the
  IME's model from the document. `Enter`/`Leave` likewise ignore the
  surface argument (`client.rs:2297-2304`): commits are routed to
  `state.keyboard_focused_window` **at delivery time**
  (`client.rs:2307-2310`), not to the surface that entered text input.

### xkb compose / dead keys (active even with IME disabled)

The physical `wl_keyboard` path feeds every non-modifier press
through the xkb compose state regardless of `ime_enabled`
(`client.rs:2175-2215`): `Composing` clears `key_char` and sends
`SetMarkedText(pre_edit)` *before* the `KeyDown` (`client.rs:2178-2188`);
`Composed` puts the composed text in `key_char` (`client.rs:2190-2197`);
`Cancelled` first delivers the old preedit as `InsertText`
(`client.rs:2197-2211`), then the current key proceeds as a normal
`KeyDown`. With composition disabled in the app, the mark/insert
callbacks are no-ops: a dead-key sequence shows no preedit, and a
cancelled compose loses the preedit character. That is a known,
bounded limitation of Option B (documented here so it is not
rediscovered as a bug); fixing it needs the same upstream provenance
work, because `InsertText(pre_edit)` here is yet another source
conflated into `replace_text_in_range(None, …)`.

### Focus changes

Keyboard `Leave` resets compose, drops preedit, and sends
`DeleteText` to the previously focused window
(`client.rs:2103-2112`). Pointer press while composing does
disable+enable+`UnmarkText` before the click is delivered
(`client.rs:2559-2566`) — the one place ordering is actually
guaranteed. But none of this invalidates queued `CommitString`/
`Done` events: after `disable_ime`, a commit already in flight is
still processed by the `CommitString` arm, which checks neither
`ime_enabled` nor `composing` nor any serial, and routes to the
*current* `keyboard_focused_window`. If the app switched documents
internally (open file, tab switch) the commit lands in the new
document; if focus moved to another window, it can land there. The
app cannot tell this stale commit from a fresh direct commit in the
new context — direct commits with no preceding preedit are legal
(IBus plain-letter commits, emoji pickers), so "reject commits with
no active marked state" would break legitimate input, and "accept"
corrupts the new document. That dilemma is exactly what a
provenance token exists to resolve, and it does not exist here.

### Candidate-window bounds

Wayland asks `ime_candidate_bounds()` (`wayland/window.rs:1529-1538`),
which prefers the marked range and walks back to the visual line
start (`platform.rs:2402-2451`) over the app's `bounds_for_range`.
That part is implementable accurately *if* marked state could be
trusted; it is not the blocker.

## X11 (XIM + xkb compose)

X11 is worse: **`accepts_text_input` is never consulted at all.**
There are zero references to it under
`crates/gpui_platform_linux/src/linux/x11/`. XIM is enabled on
`FocusIn` whenever an XIM connection exists
(`.../x11/client.rs:1068-1078`, `enable_ime` at `client.rs:823-865`),
and there is no disable path. While XIM is connected, every
`KeyPress`/`KeyRelease` is forwarded to the input method
(`client.rs:753-800`, `xim_handle_event` at `client.rs:1534-1563`);
the IM then either returns the key as an `XimXEvent` (replayed as a
physical `KeyDown`, `client.rs:1153-1216`), calls back with preedit
(`xim_handle_preedit` → `replace_and_mark_text_in_range(None, text, None)`,
`client.rs:1577-1588`, `x11/window.rs:1258-1269` — note: no selected
range, ever), or calls back with a commit (`xim_handle_commit` →
`replace_text_in_range(None, text)`, `client.rs:1565-1575`,
`x11/window.rs:1245-1256`).

Consequences for the current build, stated plainly:

- With an XIM server connected (e.g. IBus via `XMODIFIERS=@im=ibus`),
  characters the IM commits arrive only via `replace_text_in_range`,
  which Option B makes a no-op — **that typing is lost**, while keys
  the IM forwards back type normally. Document integrity is
  protected; input completeness is not. This is an upstream gap
  (no `accepts_text_input` gate on X11), not something the app can
  fix without accepting unprovenanced commits.
- `pre_key_char_down` is written before forwarding
  (`client.rs:1538-1542`) and discarded on the next physical press
  (`client.rs:1159`); nothing reads it. Whatever deduplication it was
  meant for does not exist.
- `FocusOut` resets the IC and sends delete-marked
  (`client.rs:1079-1094`), pointer press while composing resets +
  unmarks (`client.rs:1251-1255`), but a queued XIM commit callback
  still calls `handle_ime_commit` on its window with no IC, focus,
  or generation check (`client.rs:1565-1575`). Same stale-commit
  dilemma as Wayland.
- Candidate bounds use only the *selection* range, not the marked
  range (`x11/window.rs:1299-1312`), so during composition the spot
  location is only as accurate as the app keeping its selection at
  the marked-text end.

The xkb compose handling mirrors Wayland (`client.rs:1171-1207`:
mark before `KeyDown`, composed text in `key_char`, cancelled
preedit committed via `handle_ime_commit`), with the same Option B
limitations.

## The shared conflation

Even ignoring the synthetic KeyDown, `replace_text_in_range(None, text)`
on Linux means at least five different things, with no discriminator:

| Source | Call site |
|---|---|
| IME commit (multi-byte Wayland / any XIM) | `wayland/window.rs:1511`, `x11/window.rs:1252` |
| Physical key fallback: `KeyDown` with `key_char` that propagated past app handlers | `wayland/window.rs:1631-1641`, `x11/window.rs:1229-1242` |
| Delete marked text (`Some(marked)`, `""`) | `wayland/window.rs:1521`, `x11/window.rs:1292` |
| Cancelled xkb compose preedit flushed as insert | `wayland/client.rs:2203`, `x11/client.rs:1196` |
| Paste (default `EntityInputHandler::paste`) and pending-binding replay (`dispatch_input`) | `input.rs:55-59`, `platform.rs:2398-2400`, `window.rs:7489-7494` |

"Just insert only in `replace_text_in_range` and stop inserting
`key_char` in `on_key_down`" (single-channel) was considered and
rejected: it makes the *count* of insertions depend on propagation
and keybinding-pending behavior, it still cannot reject a stale
commit without also rejecting physical typing and paste (same
callback, same arguments), it inherits the dropped
`delete_surrounding_text` desync, and on X11 it silently changes
which keys the IM may swallow. Exactly-once insertion for the happy
path is not provenance; the failure modes are precisely the
focus/document-switch and cancel cases #11 must prove.

Esc-cancel has the same shape: Esc may be consumed by the IM
(preedit cleared via `Done` → `DeleteText`), delivered as a physical
`KeyDown`, or both, in either order, and none of the deliveries
identifies which composition it cancels. Idempotent clearing works
only until a *stale* `DeleteText` arrives after a new composition
has started — then it deletes the new marked text, because deletion
is resolved against current marked state at delivery time.

## What stays true in the current build

- Wayland: `accepts_text_input() == false` ⇒ `text_input.disable()`
  ⇒ no composition, no synthetic commits; ordinary typing inserts
  exactly once from physical `key_char`. Mark/unmark/commit
  callbacks are total no-ops as defense in depth.
- X11 without XIM: same ordinary-typing guarantee. X11 with XIM:
  document cannot be corrupted by composition, but IM-committed
  characters are dropped (upstream gap above).
- Dead-key compose: composed character types; no preedit shown;
  cancelled compose drops the preedit character.
- `bounds_for_range`, `selected_text_range`, `text_for_range`,
  `character_index_for_point` remain implemented and UTF-16-correct
  for the caret paragraph, ready for a future composition state.

## Required upstream GPUI patch (specification)

Composition becomes implementable when GPUI provides **all** of the
following; partial adoption does not unblock #11. This is written
as a patch spec against the pin, in dependency order.

1. **Provenance on every mutating callback.** Add a source/identity
   parameter (new trait methods with defaults, or an event struct)
   so the app can distinguish at minimum: `PhysicalKeyFallback`,
   `ImeCommit { session }`, `ImePreedit { session }`,
   `ImeDeleteMarked { session }`, `ComposeFlush`, `Paste`,
   `Replay`. `session` is a monotonically increasing composition
   session id minted by the backend when a composition starts
   (first preedit or text-input enter) and carried by every
   subsequent preedit/commit/delete/unmark of that composition.
   A commit with no preceding preedit still carries the current
   session id. This is the single change that makes
   generation-binding possible: the app records
   `(session, document_generation, focus_id)` at first preedit and
   rejects any later callback whose session does not match the
   live composition.
2. **No synthetic KeyDown for commits.** Wayland one-byte commits
   must be delivered as commits (item 1), not re-packaged as
   `KeyDown` (`wayland/client.rs:2315-2325`). If vim-mode consumers
   need letter commits as keys, that must be an explicit opt-in
   (`prefers_ime_for_printable_keys`-style, actually wired on Linux
   and exposed on `EntityInputHandler`), never the default for a
   handler that accepts text input. Equivalently acceptable: a
   `synthetic: bool` / `source` field on `KeyDownEvent` that is
   `true` exactly for IME-generated key events — but then the app
   still needs item 1 to bind the commit to a session.
3. **Atomic Wayland batches; the state serial never gates edits.**
   Buffer `commit_string` / `preedit_string` /
   `delete_surrounding_text` and apply them on `done` in the
   protocol's evaluation order (replace existing preedit with the
   cursor, delete surrounding text, insert commit string,
   calculate surrounding text to send, insert new preedit, place
   cursor inside it, perform any action). Two independent checks
   then apply, and they must not be conflated:

   - *State serial* (`done.serial` vs the number of `commit()`
     requests the client has issued): on mismatch, text-input-v3
     requires the batch's edit changes to be evaluated and
     applied as normal; only the client's text-input *state* must
     not change — pending state requests (`set_surrounding_text`,
     `set_content_type`, `set_cursor_rectangle`) are held and
     sent + committed after a `done` with a matching serial.
     A serial mismatch alone is therefore never grounds to drop
     a commit/preedit/delete batch: the compositor simply had
     not yet seen the client's newest state commit, and dropping
     the batch would lose valid input.
   - *Focus/session identity* (item 1's session id, the entered
     surface, item 4's generation): a batch is dropped/rejected
     only when its session is no longer live — `leave`, disable,
     focus change, or handler replacement invalidated it, or its
     surface is not the entered one. Route by the surface from
     `enter`, not by current keyboard focus. A matching serial
     does not resurrect a dead session, and a mismatched serial
     does not kill a live one.

   Implement `delete_surrounding_text(before_length, after_length)`
   as a first-class callback. Its lengths are **UTF-8 byte**
   counts — bytes before/after the cursor index, excluding the
   selection; with a preedit present, `before_length` counts from
   the preedit's beginning and `after_length` from its end (the
   protocol order above first replaces the preedit with the
   cursor, so conversion happens against that state). Byte
   lengths must never be forwarded as UTF-16 counts. The backend
   must convert against the surrounding-text snapshot it last
   sent for that session (`set_surrounding_text` text plus
   cursor/anchor byte offsets, and the current preedit range).
   Because the lengths exclude the selection, measure from the
   selection span `sel_start = min(cursor, anchor)`,
   `sel_end = max(cursor, anchor)` (equal when nothing is
   selected): validate that `sel_start - before_length` and
   `sel_end + after_length` lie inside the snapshot on
   code-point boundaries, then count UTF-16 code units of the
   snapshot slices `[sel_start - before_length, sel_start)` and
   `[sel_end, sel_end + after_length)` and only then expose
   those UTF-16 before/after counts — still excluding the
   selection, which the app deletes/replaces as part of the same
   batch — to the app. The snapshot may be truncated (the protocol caps
   surrounding text at 4000 bytes), so a length reaching beyond
   it, landing mid-code-point, or arriving with no snapshot for
   the session is unconvertible: never clamp, extrapolate, or
   guess a deletion — apply none of that batch's text mutations,
   cancel the session (item 6), log, and resync surrounding
   state. (Preedit `cursor_begin`/`cursor_end` are likewise byte
   offsets, converted against the preedit string itself.)
4. **Disable actually invalidates.** `disable_ime` (both backends)
   must bump the session generation so any in-flight commit/preedit/
   delete from before the disable is dropped by the backend or
   delivered with a dead session id the app can reject. Same on
   focus leave / `FocusOut` and on handler replacement with a
   different `focus_id`.
5. **X11 honors `accepts_text_input`.** Query it like Wayland does
   (per frame and on focus change); when false, do not forward keys
   to XIM (or unset the IC focus) so ordinary typing reaches the
   app as physical keys. When true, XIM commit/preedit callbacks
   carry the session id (item 1); `reset_ic` on focus-out bumps the
   generation (item 4). Remove or use `pre_key_char_down`.
6. **Cancel is an event, not an inference.** Deliver an explicit
   composition-cancelled callback (session id, reason:
   Esc / focus-loss / pointer / app-requested reset) exactly once
   per session, and guarantee no commit for that session is
   delivered after it. Esc consumed by the IM must not also be
   delivered as an app `KeyDown` for the same press.
7. **Ranges mean something on Linux.** Commit/preedit callbacks
   should carry the replacement range they apply to (marked range
   or selection at composition start) in UTF-16, instead of always
   `None`; X11 preedit should carry its selected range like
   Wayland does. Candidate bounds on X11 should prefer the marked
   range, matching Wayland (`platform.rs:2402-2451`).

With items 1–7 in a GPUI release we can pin, the app-side work is
the originally planned one: preedit state bound to
`(session, document_generation, focus)`, underlined rendering,
commit as a single undo step, Esc/focus/document switch cancelling
cleanly, UTF-16 replacement ranges, and `bounds_for_range` for the
candidate popup — each with tests, then real-display proof on
Rizky's machine before #11 closes.

Until then: composition remains disabled, no timing/text heuristic
is acceptable, and any PR claiming IME support must cite the
upstream change that provides the provenance above.
