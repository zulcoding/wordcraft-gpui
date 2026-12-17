# Themes (batches 38 and 50)

A themes panel in the GPUI frontend: Word's
Design › Themes, Colors, Fonts, and Style Set
over the engine's own `design.themes` /
`design.theme` / `design.themeColors` /
`design.themeFonts` / `design.styleSet`. No
theme table is reimplemented in the bridge or
shell — the bridge runs the pure list command,
parses its answer strictly (a list that is not a
non-empty array of distinct non-empty names is
an error the panel shows, never a list it
invents), reads each theme's font pair and first
accent from the engine's own table cross-checked
name for name against that list, and a click
applies exactly what the button shows,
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
- **Theme colours** (batch 50): one button per
  built-in theme with its accent (`Studio
  #8C2F39`), checked where the standing accent
  is that theme's. Applying moves the heading
  and intense styles' accent colour and the
  document's first accent slot alone — the theme
  name and fonts stand, so Studio colours under
  the Craft name read as both in the heading.
  The standing colours whole are an honest
  no-op (no revision, dirty flag, or undo step);
  a real apply is one undo step, held after the
  act to the accent, name, and fonts as they
  then stand.
- **Theme fonts** (batch 50): one button per
  built-in theme's heading/body pair (`Futura /
  Avenir Next`, a single name where both match),
  checked where both standing fonts are that
  pair. Applying moves the theme fonts, the
  document default, and the styles' fonts alone;
  the theme name and accent stand. A pair the
  panel never offered together refuses with
  nothing changed. Standing pair whole is a
  no-op, as colours.
- **Style set** (batch 50): Default, Basic,
  Lines, Shaded, Casual, Centered, Minimalist,
  Title. An act, never a checked state — the
  document records no standing set name, so no
  button claims one. Applying overlays the set's
  built-in style definitions onto the document:
  custom styles stand, a built-in style's own
  tweaks are replaced by the set's definition,
  and the standing theme fonts and accent
  re-apply after, so name, fonts, and accent
  stand as they were (the accent's re-apply is
  why Basic/Minimalist heading colour is the
  accent's). Shaded's Heading 1 stands in the
  black-or-white foreground that contrasts more
  against the accent shading — white on a dark
  accent, black on a white or pale imported
  one — the bridge holds that foreground inside
  the same act, across colours and theme
  re-applies, where the engine's accent
  re-apply alone would colour the text to its
  own fill (Dot PR #67 P2); a
  set that clears the shading clears that with
  it, and a user's own shading at another
  colour is never moved. The set already
  carried whole is a
  no-op; each real apply is one undo step, held
  to the set's defining mark on the styles.
- **Reload** (Enter) re-reads the theme state as
  it now stands. Like Recount / Look again it is
  deliberately not pin-gated — it is how a stale
  panel recovers without closing — and it edits
  nothing.
- **Screenshot fixture**: `WC_SHOT=1
  WC_DEMO_BATCH38=1` scripts the Studio theme
  applied to the sample (Georgia heading/body,
  its accent on the headings), themes panel open
  with Studio checked; `WC_DEMO_BATCH50=1`
  scripts Studio colours and the Georgia pair
  over the Craft name with headings centered by
  the style set, themes panel open with those
  rows checked (fixture-only harness, same
  guards as every demo flag).

## Honest limits

- Built-in themes only: there is no custom-theme
  creation or import, and no paragraph-spacing,
  watermark, page-colour, or page-border controls
  in this panel yet, even though the engine
  carries them — those are later batches, not
  buttons that pretend. Templates and the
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
