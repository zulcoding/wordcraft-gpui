# Performance + accessibility (batch 15)

Honest scope: headless CPU measurements on a shared VM plus
code-level audit findings. No GPU paint, no input-to-photon,
no real-display claim — that stays gate #6. No screen-reader
claim beyond "accesskit tree is populated": no AT-SPI /
NVDA / VoiceOver session has been run against this shell.

## Audit findings (what was actually wasteful)

1. **Scene cache hit still paid `page_display`.**
   `DocumentView::scene` built the page draw list first and
   only then consulted the cache, so every repaint (scroll,
   caret blink, pure navigation) re-extracted display draws
   for visible pages. Fixed: cache is checked first
   (`SceneCache::get`), draws are built only on a miss.
2. **Unsupported-element banner extracted every page per
   revision.** The banner counts hybrid raster slots
   document-wide; on a 46-page document each keystroke
   extracted all 46 scenes to refresh it. Fixed: incremental
   scan, at most 4 uncached pages per call, cached pages
   counted free, budget 0 while typing (resumes on idle
   repaints). The banner says `scanning hybrid elements…
   (x/y pages)` until counts are exact — "all elements
   native" is claimed only on a completed scan.
3. **Word count recounted the whole body per repaint**
   (~1.6 ms on the 46-page fixture). Fixed: cached per
   revision; during a typing burst the status bar shows the
   last count stale-marked (`~19,657 words`), exact again
   after a 700 ms pause.
4. **`format.state` ran twice per repaint** (B/I/U and font
   state separately). Fixed: one `toolbar_state()` run.
5. **Scene cache was unbounded across pages** (only stale
   revisions of the same page were evicted; scrolling a
   46-page document pinned all 46 scenes). Fixed: LRU cap
   of 16 scenes.
6. **Pure navigation audit: clean.** `caret.*` commands are
   registered non-mutating in the engine; the bridge does
   not relayout, bump the scene revision, or dirty the
   document for navigation, click hit-testing, or drag
   selection. Pinned by `perf_tests::
   pure_navigation_never_relayouts_or_bumps_revision`
   (same layout allocation, same scene `Arc`).

## Bench: `wc-gate bench-bridge`

Same synthetic 46-page fixture as `bench-native` (19,657
words, caret page 20), driven through `DocumentView` with
a **selected** set of bridge calls — the per-keystroke /
scroll-step / repaint reads itemised in the table below,
not every bridge call a real shell frame makes (status,
menus, find state, accessibility description, and GPUI
paint are outside the timed rows). Headless CPU only,
shared VM (loadavg ≈ 4.3 during these runs; p95 spikes
are VM noise, p50 is the readable number):

| Row | p50 ms |
|---|---|
| bridge_typing_render_cpu (insert + visible ±1 scenes + toolbar state + geometry; scan/word-count deferred) | 6.2–7.6 |
| bridge_insert_layout_cpu (engine insert + relayout, the dominant cost) | 5.9–6.4 |
| bridge_visible_scenes_cpu (3 pages re-extract after edit) | 0.93–0.95 |
| bridge_word_recount_cpu (why it is deferred) | 1.6 |
| bridge_toolbar_state_cpu | 0.11–0.13 |
| bridge_repaint_cpu (no edit; cache hits) | 0.003 |
| bridge_scene_hit_cpu | 0.001 |
| bridge_nav_cpu (caret move + geometry + visible scenes) | 0.013 |
| bridge_scroll_step_cpu (window ±1, one new page per step) | 0.29 |

Scroll cache accounting over a full down-and-back pass
(92 window steps): 196 hits / 76 misses, 16 entries retained
(LRU cap). Typing is layout-bound in the engine; the shell
adds ~1 ms of scene extraction for the ±1 window on top.

Reproduce: `cargo run -p wc-gate -- bench-bridge`
(and `bench-native` for the raw-engine comparison).

## Accessibility model

GPUI 0.3 at the pinned rev does support accesskit
(`role` / `aria_label` / `aria_toggled` / `aria_expanded` /
`aria_selected` / tooltips / `focus_visible`), so this batch
uses it rather than documenting its absence:

- **Keyboard focus:** F6 moves focus document → toolbar
  (Shift+F6 backwards), Tab / Shift+Tab move between
  controls, Enter / Space activates (GPUI synthesized
  click), Esc closes a panel or returns focus to the page.
  While a control holds focus, typing never reaches the
  document, and neither do editing chords (Ctrl+X/V/C/Z,
  formatting, alignment): only an allowlist of global
  shortcuts still works — Save (Ctrl+S / Ctrl+Shift+S),
  Find (Ctrl+F), and zoom (Ctrl+= / Ctrl+- / Ctrl+0).
  Mouse activation returns focus to the document, so
  click-then-type keeps editing and a disappearing warning
  row cannot orphan focus.
- **Focus visible:** 2 px ring (`0x4fc3f7`, 7.6:1 on the
  toolbar), layout space reserved so focus never shifts
  the toolbar.
- **Names + tooltips:** every toolbar/find/table/menu
  control has an accessible name (glyph-only B/I/U/A−/−/+/
  Aa get real names), a hover tooltip, and its shortcut
  where one exists (`aria_keyshortcuts`). Toggles report
  toggled state, panel buttons expanded state, menu items
  selected state, unavailable controls say so in their name
  (accesskit divs have no disabled flag here).
- **Structure:** root `Application`, toolbar `Toolbar`,
  canvas `Document` (label: name + page; description: caret
  paragraph text), banner `Note`, status bar `Status`,
  find fields `TextInput` with value/placeholder.
- **Contrast:** palette is named constants with a WCAG AA
  test (≥ 4.5:1 for every text/background pair). The audit
  found disabled text (3.1:1) and the find placeholder
  (3.9:1) failing; both lightened.
- **Zoom text:** Ctrl+= / Ctrl+- step the discrete
  50–200% zoom, Ctrl+0 fits page width; zoom label is a
  status node. Chrome (toolbar) text does not scale yet.

Known limits: document text reaches assistive technology
only as the caret-paragraph description (no per-paragraph
tree, no live region for status changes, no braille);
real screen-reader verification is still owed; IME
composition remains deferred (#11).
