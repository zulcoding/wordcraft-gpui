# Design Plan v2.1 — All-Native First

Status: Conditional GO. Step 1 verdict PARTIAL (Architectural GO), plan score 83/100 (Gemini Neon High review, 2026-12-12). Architecture locked: native GPUI glyphs + hybrid per-run raster fallback. Full-page raster is abandoned as the main path.

## Principles

- MVP first, without all features. Best practice, keep it simple.
- All-native as much as possible for speed: GPUI shell and document glyphs.
- Reuse upstream `wordcraft-engine`; never rebuild the document engine.
- Honest alpha: only working actions in the UI, unsupported elements get a banner, no performance claims without measured numbers.

## Architecture (3 crates)

- `wc-bridge` — pure Rust, no GPUI. Session adapter (`Session` is `!Sync`, owned by the main thread), `PageScene` POD extracted from `page_display()`, font bridge (engine face → raw bytes + face index), atomic file I/O + autosave. Headless-testable.
- `wc-gpui` — GPUI app only. Sends edit commands to the bridge, paints `PageScene`. Never touches engine internals directly.
- `wc-gate` — benchmark/drift harness binary (native vs raster typing loop, glyph census). May be feature-gated later.

Engine is the single source of truth for parsing, line breaking, layout metrics, hit-testing, undo/redo, and OOXML serialization. GPUI never does its own line breaking or font fallback: the engine decides, GPUI draws.

## Rendering

- Text: native GPUI `paint_glyph` at exact engine positions (GlyphId + x/baseline from `Draw::Glyphs`).
- Paper, shadow, highlight, selection, caret, table borders, underline/strikethrough, basic shapes: native GPUI primitives (`paint_quad`/`paint_path`).
- Images, charts, complex DrawingML/SVG: hybrid raster slots (`paint_image`), LRU cache over visible pages ±1, explicit `drop_image` eviction, ~64MB cap.
- Fallback runs (color emoji, variable-font non-default axes, synthetic bold/italic, x_scale, TTC index > 0): micro-raster of the run bounding box only. Classifier criteria come deterministically from `Draw::Glyphs` fields.
- Fonts: register the exact face bytes from the engine (`Face::data()`) via `add_fonts`; resolve by family+weight+style. Known risk: family-name collision with OS fonts — issue #5 tests this; mitigation is synthetic unique family names or fallback.
- Zoom: discrete steps 50–200% + fit width; re-snap after gesture to avoid glyph-atlas thrashing.

## Threading, input, I/O

- `Session` lives in a main-thread GPUI entity; mutations are synchronous for minimal input-to-photon latency.
- Slow I/O on the background executor: save exports bytes on the UI thread, then write `.tmp` → fsync → verify ZIP magic → atomic rename in background. Pre-overwrite backup on first save of an existing file.
- Autosave recovery snapshot every 30s when dirty+idle (or 50 edits); on startup offer restore/discard, never silently overwrite.
- IME via `EntityInputHandler`: separate preedit state with underline, accurate `bounds_for_range` for the candidate window, commit only on `replace_text_in_range`. Plain-text clipboard in MVP.

## UI/UX

One honest toolbar (Open, Save, Undo, Redo, B/I/U — only actions that work), alpha banner for unsupported document elements, status bar (page, zoom, saved state, alpha label), virtualized viewport (visible ±1 page), crisp 1.5–2px caret blinking via overlay-only repaint, click/drag/double/triple-click selection, standard OS shortcuts.

## Build order

- Commit #1: governance baseline (this plan, README, licenses, CONTRIBUTING, templates).
- Step 0 (issues #1–#4, Batch 1 combined PR): portable workspace (fetchable pins, zero local paths, Cargo.lock, egui=0), dev build ergonomics (lld/mold, line-tables debug, incremental <8s, debug binary <500MB), CI with egui/local-path guards, `wc-gate` port with synthetic fixture. Kill/pivot: if dependencies cannot be fetched cleanly, vendor a pinned fork or delay public code — never local paths.
- Step 1 debt (#5–#6): FontBridge classifier + family-collision test; real-display GPU paint + VRAM plateau (blocking before Step 3 completes).
- Step 2 (#7–#9): PageScene extraction + cache, painter + raster-slot LRU, window shell + virtual viewport + zoom. Acceptance: 5 real .docx open without panic, scroll ≥55fps real display.
- Step 3 (#10–#11): hit-testing/caret/selection, typing loop + clipboard + IME. Acceptance: typing P50 ≤10ms/P95 ≤16ms real display, IME candidate at caret.
- Step 4 (#12–#13): B/I/U + undo/redo live toolbar, unsupported-element detector + alpha banner.
- Step 5 (#14–#15): atomic save + backup + unsaved guard, autosave crash recovery (kill -9 test), LibreOffice/Word round-trip, v0.1.0-alpha cut.

Estimate: 20–27 workdays all-native. MVP scope: open .docx, type/IME/plain clipboard, selection/caret/scroll/zoom, B/I/U + undo/redo, safe save + autosave. Deferred: table-structure editing, find & replace, spellcheck, font/size picker, color, alignment, list UI, image/shape insert, header/footer, footnotes/comments/track changes, multi-tab, print/PDF, cloud/collaboration, full ribbon.

## Risks

Family-name collision in `resolve_font` (silent wrong face → drift); glyph-atlas thrashing on zoom; IME on pinned GPUI unproven; fallback-run ratio on real office documents (measure % native vs fallback in wc-gate); portable `[patch.crates-io]` for craft-libs vendored crates (consumers must replicate upstream's patch with full rev); engine layout (~5.2ms of the ~5.8ms native loop) is the performance ceiling.
