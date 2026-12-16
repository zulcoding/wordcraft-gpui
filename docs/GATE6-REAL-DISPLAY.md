# Gate #6 — real-display GPU paint / typing / VRAM (issue #6)

Status: **NOT PROVEN.** Everything measured so far ran under
Xvfb + SwiftShader/lavapipe in a shared VM. That is a headless
baseline, not real-display evidence. #6 closes only with a run on a
real machine + real display, recorded below.

## Harness

```sh
scripts/gate6.sh            # system info + bench-native + real-display window
WC_GATE6_FRAMES=600 scripts/gate6.sh
```

- `cargo run -p wc-gate -- bench-native` — typing-loop CPU (insert +
  layout + page_display extract) on the 46-page fixture, no window.
- `cargo run -p wc-gate -- real-display` — GPUI window, scripted
  insert/backspace typing loop on the caret page of the same fixture,
  native `paint_glyph` every frame. Prints env (DISPLAY /
  WAYLAND_DISPLAY / session type / scale factor), `real_display_paint_ms`
  and `real_display_frame_ms` CSV p50/p95, glyph count/errors, RSS
  start/end/max. Frames via `WC_GATE6_FRAMES` (default 300; must be a
  positive integer — `0`, an unparseable value, or a set-but-non-Unicode
  value exits nonzero with `gate6 INVALID` before any window opens,
  since a zero-frame run paints nothing and must never report DONE;
  only a genuinely unset variable uses the default).

  DONE is per-frame evidence, not an aggregate count: every frame is
  submitted under a unique id `1..=target` with the exact glyph-item
  count it must draw, and DONE requires exactly one paint callback
  per id, each with that many successful glyph draws (> 0), zero
  glyph errors, completed by its deadline. A duplicate callback
  masking a missing frame, a zero/short glyph draw, or a late
  callback finalizes INVALID.

  Each frame's deadline (`WC_GATE6_PAINT_TIMEOUT_MS`, default 10000)
  is armed at submission, and the same bound covers start -> first
  submission and paint -> next submission. A watchdog thread
  independent of GPUI rendering/executor enforces the deadlines, so
  a stalled or wedged renderer — including no subsequent render
  after the last submission — finalizes `gate6 INVALID … timeout …`
  and exits nonzero within the deadline plus one 10 ms poll,
  instead of hanging with no verdict.

## Checklist to close #6 (real machine)

- [ ] Machine recorded: CPU, GPU + driver, OS, display server
      (Wayland/X11), resolution, scale factor (100% and HiDPI if used).
- [ ] `scripts/gate6.sh` output saved verbatim (env line must show the
      real session, not Xvfb).
- [ ] Typing: paint p95 and frame p95 recorded; target frame p95
      ≤ 16.7 ms (60 Hz) on the 46-page fixture; note refresh rate if
      higher. Human typing in `wc-gpui` on a real .docx feels
      responsive, caret/selection track without visible lag.
- [ ] VRAM plateau: GPU memory (e.g. `nvidia-smi` / `radeontop` /
      `intel_gpu_top`) sampled at start, after 300 frames, after
      scrolling the full 46 pages and zooming 50%→200%→100% in
      `wc-gpui`; no monotonic growth after warm-up (atlas/slot LRU
      bounded, `drop_image` working).
- [ ] RSS plateau from harness output (start/end/max) — end within
      ~10% of max, no leak trend across a second run.
- [ ] Screenshot of the real window (not committed; attach to PR/issue).
- [ ] Hybrid slot path exercised on real display (open a .docx with an
      image), no black/placeholder slots.

## Headless baseline (NOT real-display proof)

Recorded 2026-12-14 in the shared VM (Xvfb + SwiftShader, stub
libxkbcommon-x11 local link only). Numbers are for regression
comparison only; VM load makes p95 noisy.

```text
$ wc-gate bench-native        # 46pp fixture, shared VM load ~9
bench fixture pages=46 words=19657 caret_page=20
CSV,native_loop_cpu,46,2,p50_p95,64.532,186.233
CSV,page_display_extract,46,2,p50_p95,0.654,12.360
CSV,layout,46,2,p50_p95,37.941,173.655

$ WC_GATE6_FRAMES=30 xvfb-run wc-gate real-display   # SwiftShader
gate6 env DISPLAY=Some(":99") WAYLAND_DISPLAY=None scale_factor=1
gate6 frames=30 glyphs=82575 glyph_errors=0
CSV,real_display_paint_ms,30,1,p50_p95,87.019,206.189
CSV,real_display_frame_ms,30,1,p50_p95,497.055,1312.075
gate6 rss_kb start=104668 end=129960 max=129960
```

Harness verified end-to-end headless (window opens, scripted typing,
native paint, summary + RSS). Paint/frame numbers are SwiftShader +
shared-VM-load artifacts — orders of magnitude off real GPU paint and
not evidence for #6. Earlier quieter-VM CPU numbers: native loop P50
~5.7-6.2 ms (Gate E / Batch 1).
