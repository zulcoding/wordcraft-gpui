# ADR: Defer GPUI Kit until upstream icu bump

- Status: accepted (defer)
- Date: 2026-12-16
- Review deadline: week 2 of the 7–8 week plan, i.e. by 2026-12-30
- Related: PR #23 (`spike/gpui-kit-1.0`, draft), issue #6
  (real-display), issue #11 (typing/IME)

## Context

PR #23 swaps raw GPUI v0.3.0 for the `gpui-kit ~1.0` facade
(the Figcraft F1 pattern): x11 as a default feature,
Wayland-only via `--no-default-features`, Kit
components/assets, and no `libxkbcommon-x11` on Wayland-only
builds. The spike itself verified: check/test green, clippy
`-D warnings` and fmt clean, screenshot identical to main, and
the Wayland-only binary does not link `libxkbcommon-x11`.

It is not mergeable today. Kit pulls a newer `icu` (~2.4)
than the vendored `craft-i18n` in the engine graph accepts
(~2.3), so merging would need a vendored/forked `craft-i18n`
via `[patch]`. The clean unblock is upstream bumping icu:
<https://github.com/storytold/craft-libs/issues/8977>.
Lockfile cost is also real: 791 → 941 packages.

Kit does not solve either open proof gate: real-display
GPU/VRAM/latency (#6) and IME composition (#11, deferred —
see `docs/IME-PROVENANCE.md`) are unchanged by the facade.

## Decision

Defer Kit. Main stays on raw GPUI v0.3.0 (pinned in
`Cargo.toml`; do not change without an issue first).

- PR #23 stays open as a **draft, isolated**: it is not
  blocking main, not rebased on a schedule, and no feature
  work lands on it. Its branch is a reference for the swap,
  not a staging area.
- No vendored `craft-i18n` fork and no `[patch]` workaround
  is introduced to force the merge. A fork needs its own
  explicit approval, separate from this ADR.
- Batch work (selection, UI chrome, formatting, interop)
  proceeds on raw GPUI; nothing waits on Kit.

## Revisit criteria

Revisit at the week-2 review (by 2026-12-30), or earlier if
any of these happens:

1. storytold/craft-libs#8977 lands (icu bump) and the engine
   pin can move to a rev that accepts it — then re-run PR #23
   against current main: check/test, clippy, fmt, screenshot
   parity, Wayland-only `ldd`, and egui still 0 in the graph.
2. A concrete Kit-only component becomes necessary for a
   planned batch (name it; "nicer API" alone is not enough).
3. Raw GPUI v0.3.0 blocks a proof gate (#6/#11) in a way Kit
   demonstrably fixes — with evidence, not assumption.

If none holds at the deadline, record the outcome here
(extend deferral with a new date, or close PR #23 and keep
the branch as reference) instead of letting the draft rot
silently. Merging still requires the normal gates: exact-head
CI green and review ≥90.
