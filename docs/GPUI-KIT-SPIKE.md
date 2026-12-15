# GPUI Kit 1.0 spike (Wordcraft, like Figcraft F1)

Base main 7e0206b, branch spike/gpui-kit-1.0, local only.

## Change
- `gpui = { package = "gpui-kit", version = "~1.0", default-features = false, features = ["gpui-pre","component","assets"] }`
- wc-gpui + wc-gate: default feature `x11 = ["gpui/x11"]` (Wayland+X11);
  Wayland-only via `--no-default-features`.
- Only call-site change: `gpui_platform::application` -> `gpui::application` (2 files).

## Blocker found
Without patch, resolution fails: wordcraft-engine -> craft-i18n pins
`icu_properties ~2.3` (CLDR data generated per ICU minor), gpui-kit ->
gpui-fast needs `icu_properties ^2.4`. Upstream craft-libs main still ~2.3
(checked 2026-12-15). Spike workaround: vendored `vendor/craft-i18n`
(1.5MB) with all icu ~2.3 -> ~2.4 via `[patch."https://github.com/storytold/craft-libs"]`.
That is NOT mergeable as-is: needs upstream icu bump (with regenerated
CLDR data) or an explicit fork/patch decision.

## Results with workaround
- cargo check --workspace --all-targets: exit 0, all call sites compile
- cargo test --workspace: 88 passed (44 bridge + 6 gate + 38 gpui)
- clippy -D warnings: exit 0; fmt: exit 0
- Cargo.lock packages: 791 -> 941 (+150)
- Binary debug: Wayland-only 445M, X11 default 453M, stripped X11 170M
- Wayland-only ldd: libxkbcommon.so.0 only, no libxkbcommon-x11
- Xvfb+lavapipe screenshot visually verified identical shell/document;
  paint page0 glyphs=1493 errors=0, page1 glyphs=593 errors=0
  (screenshot kept outside repo: kit-spike-screenshot.png)
- Glyph painter unchanged; IME still deferred #11 (no regression, no fix)

## Verdict
Conditional GO technically, NO-GO merge until icu conflict resolved
upstream or fork approved. Kit does not solve #6 real-display or #11 IME.
