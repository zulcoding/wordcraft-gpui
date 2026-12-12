# Wordcraft GPUI

Experimental all-native GPUI frontend for [WordCraft](https://github.com/storytold/wordcraft) (.docx). **Pre-alpha — under architecture gates. Not usable as a daily driver yet.**

WordCraft upstream already provides the document engine (parsing, layout, commands, .docx round-trip) with an egui UI. This repo does not rebuild that engine; it builds a thin, fast GPUI frontend on top of `wordcraft-engine`: native GPUI glyphs for document text, native primitives for caret/selection/borders, and hybrid raster slots only for images, complex shapes, color emoji, and runs GPUI cannot represent (synthetic bold/italic, x_scale, variable-font coords, TTC faces).

## Evidence so far (technical spike, 2026-12-12)

| Gate | Result |
|---|---|
| A — engine API audit | GO: caret/selection/hit-test/format/dirty/sub-rect APIs public, 0 LOC upstream patch; Session is `!Sync` (main thread) |
| B — raster typing loop | Conditional GO: 46-page doc P50 ≈13.1ms; P95 not cleanly proven on shared VM |
| C — GPUI + engine graph | GO: builds, egui/eframe = 0; debug binary 1.6GB (build hygiene is Step 0) |
| D — Xvfb render | GO under Xvfb only: correct render, caret drift ±2px, `drop_image` memory plateau; real display/VRAM unmeasured |
| E / Step 1 — native glyph | PARTIAL (Architectural GO), plan 83/100: 1,537 glyphs painted, 0px drift vs raster, native loop P50 ≈5.8ms / P95 6.9–8.8ms vs raster P95 31–37ms; real-display GPU paint, VRAM, and IME still owed |

## Plan

See [docs/DESIGN_PLAN.md](docs/DESIGN_PLAN.md). MVP first, without all features: open .docx → type (incl. IME) → basic format (B/I/U, undo/redo) → safe save (atomic + autosave recovery). Alignment, lists, headings UI, find & replace, print/PDF, tables editing, comments/track changes are explicitly deferred.

Work is tracked as GitHub issues per step; parallel tasks land in one combined PR per batch. See [CONTRIBUTING.md](CONTRIBUTING.md).

## License

MIT OR Apache-2.0, matching upstream WordCraft and GPUI. See LICENSE-MIT and LICENSE-APACHE.
