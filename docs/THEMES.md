# Themes (batch 38)

A themes panel in the GPUI frontend: Word's
Design › Themes over the engine's own
`design.themes` / `design.theme`. No theme table
is reimplemented in the bridge or shell — the
bridge runs the pure list command, parses its
answer strictly (a list that is not a non-empty
array of distinct non-empty names is an error the
panel shows, never a list it invents), and a
click applies exactly the name the button shows,
re-verified against the engine's list as it
stands at the click.

## What shipped

- **Themes panel** (toolbar Themes), a twentieth
  mode of the batch-23 links panel with the same
  pin honesty (document + content revision +
  selection at open, re-pinned after each act; a
  stale click refuses with the reason and changes
  nothing; Esc closes). The theme list reads
  only for this mode — opening another panel does
  not pay it. The heading names the theme the
  document itself carries and its heading/body
  theme fonts as they now stand; a row below
  repeats those fonts with the first accent
  colour (`#RRGGBB`, or "not recorded" when the
  document records no accent slot — never a
  colour invented for the panel).
- **Theme buttons**: one per built-in theme, in
  the engine's order (Craft, Studio, Gallery,
  Atelier, Darkroom, Sketchbook), each capturing
  the name it shows — never an index into a
  refreshed list. Only an exact current name is
  checked (`✓`): a custom or variant name an
  imported document carries (`Office`,
  `Craft (Subtle)`, or no name at all) stands in
  the heading exactly as stored and matches no
  button, never dressed up as the nearest
  built-in theme. It stands until a theme is
  picked.
- **Applying** is one undo step and does not move
  the selection: the engine sets the theme name,
  the heading/body theme fonts, and the accent
  colours, and rewrites the fonts the document's
  styles carry (custom styles included; a style
  that inherits follows the document default,
  which also moves) and the heading styles'
  accent colour to match.
  Direct run formatting stands — a word set in
  Courier New by hand stays Courier New. The
  bridge refuses a name the panel does not offer
  (free text, a case variant, a padded name)
  with nothing changed, and a protected document
  refuses through the engine guard. Reading
  mutates nothing either: no revision bump, no
  dirty flag, no undo step, selection unmoved,
  pinned by test.
- **The current theme is an honest no-op**:
  clicking the checked theme changes nothing —
  no dirty flag, no undo step, and no silent
  overwrite of style fonts or accent colours
  tweaked since the theme was picked. The status
  bar says so. Re-applying the current theme to
  reset those tweaks is not offered; picking
  another theme (and back) is the way to reset.
- **Reload** (Enter) re-reads the theme state as
  it now stands. Like Recount / Look again it is
  deliberately not pin-gated — it is how a stale
  panel recovers without closing — and it edits
  nothing.
- **Screenshot fixture**: `WC_SHOT=1
  WC_DEMO_BATCH38=1` scripts the Studio theme
  applied to the sample (Georgia heading/body,
  its accent on the headings), themes panel open
  with Studio checked (fixture-only harness, same
  guards as every demo flag).

## Honest limits

- Built-in themes only: there is no custom-theme
  creation or import, and no separate
  theme-colour, theme-font, or style-set controls
  in this panel, even though the engine carries
  `design.themeColors` / `design.themeFonts` /
  `design.styleSet` — those are later batches,
  not buttons that pretend. Templates and the
  styles Organizer (`tools.templates`,
  `styles.organizer`) are likewise not in this
  batch: they need a file picker and read another
  document, which this panel deliberately does
  not do. (Batch 39 shipped them as their own
  panel — see `docs/TEMPLATES.md`.)
- A theme's fonts are names the engine resolves
  when drawing; a family that is not installed
  falls back like any other document font. The
  panel reports the names as stored, not a claim
  about what is installed.
- Screenshot is Xvfb/lavapipe, not real-display
  proof. Alpha HOLD #6 (real display/GPU) and
  #11 (IME) unchanged.
