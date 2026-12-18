# Themes (batches 38, 50, 51, 52, 53, 54, 55, 56, 57, 58, 59, 60, 61, 62, 63, and 64)

A themes panel in the GPUI frontend: Word's
Design › Themes, Colors, Fonts, Style Set,
Paragraph Spacing, Scale Font Sizes, Page
Color, Page Borders, and Watermark
over the engine's own `design.themes` /
`design.theme` / `design.themeColors` /
`design.themeFonts` / `design.styleSet` /
`design.paragraphSpacing` /
`design.scaleFontSizes` / `design.pageColor` /
`design.pageBorders` / `design.watermark`. No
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
  refuses through the engine guard — asked for
  before anything runs (batch 75, centrally for
  every design act here and for the
  whole-document page-border distance before its
  checkpoint and caret re-seats), so a refused
  theme, colours, fonts, style set, spacing, page
  colour or borders, watermark, font scale, or
  border distance also leaves the AutoCorrect
  continuation at the caret standing: the
  lowercase-`i` reversal behind an
  auto-capitalised `I ` survives it, and the
  Backspace after it still restores `i`. A
  refusal past the guard still fails in the
  engine run (or rolls back, for the distance),
  and the engine clears the continuation there.
  Reading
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
- **Paragraph spacing** (batch 51): Default, No
  Paragraph Space, Compact, Tight, Open, Relaxed,
  Double. Applying rewrites the document defaults
  and every built-in paragraph style to the
  preset's space before/after and line spacing —
  custom styles and direct paragraph formatting
  stand, so the layout moves exactly where those
  styles govern (pinned by a scene baseline-gap
  test). A preset is checked only where it stands
  whole on the defaults and every built-in style;
  a custom or imported spacing checks nothing,
  never dressed up as the nearest preset. The
  engine reads an unknown value as Default, so the
  bridge runs only an exact offered id — a case
  variant refuses with nothing changed. Standing
  whole is a no-op keeping redo; each real apply
  is one undo step, held after the act to the
  preset standing whole and the theme unmoved.
- **Page colour** (batch 51): No Color plus six
  offered tints (White, Pale yellow, Pale green,
  Pale blue, Pale pink, Light gray, each shown
  with its `#RRGGBB`). The document colour is the
  paper the shell paints, over the Options screen
  paper tint — the same precedence the engine
  raster gives the slot background — and No Color
  hands the paper back to the tint. An imported
  colour outside the palette stands in the row's
  own words (`#123ABC`) and matches no button,
  though it still paints. Applying any colour (or
  No Color) clears a standing page picture, as
  the engine command does; the row states a
  picture where one stands, and one undo restores
  colour and picture whole. Standing whole is a
  no-op. Spacing, page colour, and page borders
  all survive save to `.docx` and reopen, pinned
  by test.
- **Page borders** (batch 51): Box or None,
  whole document, stated on the row — never the
  caret's section dressed as the document's. Box
  is the engine command's standard box (single,
  1 pt, automatic colour, 24 pt from the page
  edge) on every section, drawn by the layout as
  scene lines on every page (pinned localized at
  the 24 pt inset). Checked only where that box
  (or no borders) stands on every section; mixed
  or imported borders check neither box button
  and say so (a uniform imported box stands in
  the style-and-width row below), and either act
  replaces them whole in one undo step.
  Standing whole is a no-op keeping redo.
- **Watermark** (batch 52): the engine
  gallery's six texts (DRAFT, CONFIDENTIAL,
  DO NOT COPY, SAMPLE, ASAP, URGENT) and
  Remove, checked where that text stands (or
  none). The row states the whole standing
  record — text, diagonal or horizontal,
  colour, font, semitransparent — because
  applying a text sets the text alone: a
  standing watermark's diagonal, colour,
  font, and transparency stand, as the
  engine command leaves them, and a first
  watermark takes the engine defaults
  (diagonal, `#C0C0C0`, semitransparent). A
  custom or imported text stands in the row's
  own words and matches no button; a blank
  text stands as stored and paints nothing.
  The standing text, and Remove with none
  standing, are no-ops keeping redo; a real
  act is one undo step. The consumer is the
  page: the engine's `page_display` never
  carries the watermark (only its raster/PDF
  paint it), so the bridge puts one hybrid
  raster slot under every other scene op on
  every page — over the paper, under the
  header and body, the engine raster's own
  order — and the slot raster extracts the
  watermark ink alone from the engine raster
  (rendered with and without it, alpha solved
  per pixel), transparent elsewhere. The
  shape, stretch, turn, colour, and
  transparency are exactly the engine
  raster's; the body text is never doubled
  and no opaque rectangle covers the paper.
  It survives save to `.docx` and reopen,
  pinned by test, and the unsupported-element
  banner never counts it: it is fully painted
  hybrid by design.
- **Scale font sizes** (batch 53): -2, -1, +1,
  and +2 pt steps, stated with the sizes as
  they now stand (Normal and Heading 1,
  resolved through the style chain). A step
  moves the document default and every
  explicit style size at once — custom,
  character, and table styles and
  complex-script sizes included — clamped to
  1–1638 pt and rounded to the half point, as
  the engine command does; a style that
  inherits its size follows, and direct run
  formatting stands, so the page glyphs move
  exactly where styles govern (pinned by a
  scene glyph-size test). An act, never a
  checked state — the document records no
  standing scale — and a step that can move
  nothing at the clamp is a no-op keeping
  redo. The stepped sizes survive save to
  `.docx` and reopen, pinned by test. The
  scene oracle binds each size to its line
  and run — heading, body, and the direct
  run beside the body run — never a bare
  set of sizes a swap would pass (Dot
  PR #70 P3).
- **Watermark layout and colour** (batch 54):
  Diagonal or Horizontal, and Silver
  `#C0C0C0`, Gray `#808080`, Blue
  `#2E75B6`, or Red `#C00000`, checked
  where they stand on a watermark with
  text. Each act moves that field alone —
  text, the other field, font, and
  transparency stand, custom text
  included — and the ink under the body
  turns or recolours with it (pinned by
  the slot ink's bounding box and channel
  order). The standing layout or colour
  is a no-op keeping redo; with no
  watermark standing, or a blank one that
  paints nothing, either act refuses with
  nothing changed rather than recording a
  blank mark. An imported colour outside
  the palette stands in the watermark row
  and matches no button until one is
  picked. Layout and colour survive save
  to `.docx` and reopen, pinned by test.
- **Page border style and width** (batch 55):
  Single, Double, Dotted, Dashed, Thick,
  Triple, Dot-dash, or Wave, at 0.25, 0.5,
  0.75, 1, 1.5, 2.25, 3, 4.5, or 6 pt, whole
  document. A uniform box on every section
  stands in the row's own words — style,
  width, recorded colour or automatic, and
  its distance from the page edge — checked
  where it stands visible in an offered
  style or at an offered width; a compound
  imported line or an unoffered width
  matches no button, and a recorded line
  that paints nothing checks neither. Each
  act moves that field alone where the
  other stands offered, keeping the
  recorded colour, and lays the box 24 pt
  from the page edge. Thick paints at
  1.5 pt however thin it stands recorded,
  so laying Thick over a thinner width
  lays it at 1.5 pt, and an imported
  line under its painted floor (Thick
  1.5 pt, any line 0.25 pt) stands with
  the painted width beside the stored
  one, checking no width button it does
  not paint at. While a uniform Thick box
  stands, the widths under 1.5 pt stand
  disabled in the row, with the floor
  stated beside them — pick 1.5 pt or
  wider, or another style first (batch 56,
  Dot PR #72 P3) — rather than offered and
  then refused for recording a width no
  page shows; the bridge act refuses one
  all the same, so a click that somehow
  lands changes nothing. Every other
  standing — no border, a mixed or
  per-side one, any other uniform style —
  leaves every width enabled, because
  there the act paints the thinner width
  it records. With no border, a
  mixed or per-side one, or the other field
  unoffered standing, the act applies the
  box whole at the standard other field
  (1 pt, or Single), as the row states. The
  standing whole is a no-op keeping redo;
  each real act is one undo step, and the
  scene lines at the inset stand in the
  style's stroke at the width on every
  section's page (pinned localized). Style
  and width survive save to `.docx` and
  reopen, pinned by test.
- **Page border colour** (batch 57):
  Automatic, or Black `#000000`, Gray
  `#808080`, Blue `#2E75B6`, Red
  `#C00000`, Green `#1A7F37`, or Purple
  `#7030A0`, whole document, checked
  where that colour stands on a visible
  uniform box. Automatic records no
  colour — distinct from a recorded
  black painting the same line, and
  picking either over the other is a
  real act. A colour act moves the
  colour alone where the standing style
  and width are offered (a Thick box
  under its floor laid at 1.5 pt); a
  standing style or width the panel
  does not offer falls back to Single
  or 1 pt alone, the offered field
  beside it kept, and with no border or
  a mixed one the act applies the box
  whole in Single at 1 pt in the picked
  colour, as the row states. An
  imported colour outside the palette
  stands in the row's own words and
  matches no button, and a recorded
  line that paints nothing checks
  neither automatic nor a colour. A
  colour the panel does not offer
  refuses with nothing changed. The
  standing whole is a no-op keeping
  redo, and a checked colour
  re-clicked preserves an imported box
  whole — its unoffered style, width,
  or inset beside the checked colour
  stands exactly, never silently
  canonicalized (batch 62, as the
  checked style and width do since
  Dot PR #78 P2); each real act is one
  undo step, and the scene lines at
  the inset stand in the colour on
  every section's page (pinned
  localized, all four sides). Colour
  survives save to `.docx` and reopen,
  pinned by test. The colour chips
  stand in the style/width row itself
  from batch 62, so the section colour
  row fits the window.
- **Page border sides** (batch 58):
  Top, Left, Bottom, and Right, whole
  document, checked where that side
  stands visible on every section — a
  recorded side that paints nothing
  checks no button. A toggle takes a
  standing side off alone, or lays an
  absent side on in the standing line
  (the first visible side's style,
  width, and recorded colour; the
  standard single 1 pt automatic line
  where no side paints), so a box
  side off and on restores the box
  exactly. The other sides keep their
  line exactly as recorded — style,
  width, colour, and inset alike,
  differing imported lines included
  where they stand in the form the
  command carries (visible, 0.25–6 pt,
  24 pt from the page edge). A record
  outside that form — an imported
  12 pt box at a 10 pt inset, a
  recorded side that paints nothing
  (`nil`, zero, negative, or NaN
  width) beside a standing one —
  stands checked as it paints with
  every side disabled and the reason
  in the row, and a toggle refuses
  with nothing changed (Dot PR #75):
  the command could only rewrite the
  sides the toggle does not state,
  and off/on could never restore
  them. Where no side paints, a first
  toggle lays the standard line
  alone. Toggling the last side off
  leaves no page borders. Where the
  sections' records differ, or inner
  borders stand beside the sides,
  every side likewise stands disabled
  and the act refuses with nothing
  changed, as a side the panel does
  not offer does;
  a style, width, or colour act over
  per-side borders still replaces
  them whole, as its row states.
  Each toggle is one undo step, and
  the scene lines at the inset stand
  on exactly the sides that stand, on
  every section's page (pinned
  localized, presence and absence).
  Sides survive save to `.docx` and
  reopen, pinned by test. In a
  vertical-text section the layout
  turns the sides with the text
  frame, as the engine lays them —
  the checked side is the recorded
  side.
- **Page borders on this section**
  (batch 59): Box or None on the
  caret's section alone, the row
  stating which section of how many
  ("this section, 2 of 3") — in a
  header or footer the caret page's
  section, by the engine's own focus
  rule, the very section its
  `applyTo: "section"` act moves.
  Checked only where that section
  itself stands at the standard box
  or none; a uniform, per-side, or
  inner record there checks neither
  and says so, and either act
  replaces that section's record
  whole. Every other section's
  record stands exactly as it stood,
  bit for bit — a box can go on one
  section of a mixed document, or
  one section's borders come off,
  without the whole-document act
  replacing every section. The
  standing whole on that section is
  a no-op keeping redo — judged bit
  for bit before dispatch, so an
  unchanged non-finite record on
  another section cannot turn it
  into a spurious edit that consumes
  redo (Dot PR #76 P2) — and a caret
  in a header two sections share
  names the caret page's section
  (pinned, section 2 of 2); each real
  act is one undo step, and the
  scene lines stand on that
  section's pages alone (pinned
  localized, presence and absence
  on both sections' pages). A
  refusal keeps a seeded redo entry
  standing and reappliable (Dot
  PR #75 P3, pinned on the imported
  and mixed side refusals too).
  Per-section records survive save
  to `.docx` and reopen, pinned by
  test. Style and width on this
  section followed in batch 61, and
  colour on this section in batch 62.
- **Page border sides on this
  section** (batch 60): Top, Left,
  Bottom, and Right on the caret's
  section alone, the row stating
  which section of how many,
  checked where that side stands
  visible on that section — a
  recorded side that paints nothing
  checks no button. A toggle takes
  a standing side off alone, or
  lays an absent side on in that
  section's standing line (the
  first visible side's style,
  width, and recorded colour; the
  standard single 1 pt automatic
  line where no side paints there),
  so a box side off and on restores
  that section's box exactly. That
  section's other sides keep their
  line exactly as recorded, and
  every other section's record
  stands exactly as it stood, bit
  for bit — a mixed document, or a
  differing, inner, or imported
  record beside the caret section,
  never disables these sides. Inner
  borders on the caret section
  itself, or an imported record
  there a toggle cannot preserve
  exactly (a width outside
  0.25–6 pt, an inset other than
  24 pt, a recorded side that
  paints nothing beside a standing
  one), stand checked as they paint
  with every side disabled and the
  reason in the row, and a toggle
  refuses with nothing changed, as
  a side the panel does not offer
  does; Box or None on this section
  is the way in. Toggling the last
  side off leaves no page borders
  on that section. Each toggle is
  one undo step, a refusal keeps a
  seeded redo entry standing and
  reappliable, and the scene lines
  at the inset stand on exactly the
  sides that stand, on that
  section's pages alone (pinned
  localized, presence and absence
  on both sections' pages).
  Per-section sides survive save to
  `.docx` and reopen, pinned by
  test. Style and width on this
  section followed in batch 61, and
  colour on this section in batch 62.
- **Page border style and width on
  this section** (batch 61): Single,
  Double, Dotted, Dashed, Thick,
  Triple, Dot-dash, or Wave, at 0.25,
  0.5, 0.75, 1, 1.5, 2.25, 3, 4.5, or
  6 pt, on the caret's section alone,
  the row stating which section of how
  many. A uniform box on that section
  stands in the row's own words —
  style, width, recorded colour or
  automatic, and its distance from the
  page edge — checked where it stands
  visible in an offered style or at an
  offered width; a compound imported
  line or an unoffered width there
  matches no button, and a recorded
  line that paints nothing checks
  neither. Each act moves that field
  alone where the other stands offered
  on that section, keeping the recorded
  colour, and lays that section's box
  24 pt from the page edge. Thick
  paints at 1.5 pt however thin it
  stands recorded, so laying Thick over
  a thinner width there lays it at
  1.5 pt, and while a uniform Thick box
  stands on that section the widths
  under 1.5 pt stand disabled in the
  section row, with the floor stated
  beside them — another section's Thick
  box disables nothing here, and the
  whole-document widths answer to the
  whole-document box alone. With no
  border, a per-side or inner record,
  or the other field unoffered standing
  on that section, the act applies that
  section's box whole at the standard
  other field (1 pt, or Single), as the
  row states. Every other section's
  record stands exactly as it stood,
  bit for bit — a mixed document, or a
  differing, inner, or imported record
  beside the caret section, never
  refuses a style or width act that
  does not move it. The standing whole
  on that section is a no-op keeping
  redo — judged bit for bit before
  dispatch, as the section box act is,
  and a checked style or width chip
  re-clicked preserves an imported box
  whole — its unoffered width, compound
  style, or inset beside the checked
  field stands exactly, never silently
  canonicalized (Dot PR #78 P2; the
  whole-document chips preserve theirs
  the same way) —
  a refusal keeps a seeded redo entry
  standing and reappliable, each real
  act is one undo step, and the scene
  lines at the inset stand in the
  style's stroke at the width on that
  section's pages alone (pinned
  localized, presence and absence on
  both sections' pages). Per-section
  style and width survive save to
  `.docx` and reopen, pinned by test.
  A recorded colour on the caret
  section stands beside a style or
  width act there; colour on this
  section followed in batch 62. The themes
  buttons stand as compact chips from
  this batch, and the panel footer
  states its limits more shortly, so
  the section style/width row fits the
  window with Reload and the footer
  painted (CI dispatch failures at the
  first heads, fixed at the next).
- **Page border colour on this
  section** (batch 62): Automatic, or
  Black `#000000`, Gray `#808080`, Blue
  `#2E75B6`, Red `#C00000`, Green
  `#1A7F37`, or Purple `#7030A0`, on
  the caret's section alone, the row
  stating which section of how many —
  the chips in the section
  style/width row itself, beside the
  styles and widths, so Reload and the
  footer stay painted. Checked where
  that colour stands on a visible
  uniform box on that section;
  automatic records no colour there,
  distinct from a recorded black
  painting the same line, and picking
  either over the other on that section
  is a real act. A colour act moves
  the colour alone where the standing
  style and width on that section are
  offered (a Thick box under its floor
  laid at 1.5 pt); a standing style or
  width there the panel does not offer
  falls back to Single or 1 pt alone,
  the offered field beside it kept, and
  with no border, a per-side or inner
  record on that section, the act
  applies that section's box whole in
  Single at 1 pt in the picked colour,
  as the row states. An imported
  colour outside the palette on that
  section stands in the row's own words
  and matches no button, and a recorded
  line that paints nothing there checks
  neither automatic nor a colour. Every
  other section's record stands exactly
  as it stood, bit for bit — a mixed
  document, or a differing, inner, or
  imported record beside the caret
  section, never refuses a colour act
  that does not move it. A colour the
  panel does not offer refuses with
  nothing changed. The standing whole
  on that section is a no-op keeping
  redo — judged bit for bit before
  dispatch, as the section box act is,
  and a checked colour re-clicked
  preserves an imported box there
  whole — a refusal keeps a seeded
  redo entry standing and reappliable,
  each real act is one undo step, and
  the scene lines at the inset stand in
  the colour on that section's pages
  alone (pinned localized, presence and
  absence on both sections' pages).
  Per-section colour survives save to
  `.docx` and reopen, pinned by test.
- **Page border distance on this
  section** (batch 63): 0, 6, 12, 18,
  24, or 31 pt from the page edge, on
  the caret's section alone, the chips
  in the section style/width/colour
  row itself. The engine's
  `design.pageBorders` lays every box
  24 pt out and takes no distance, so
  the act hands the caret section
  itself — distance alone moved — to
  `layout.pageSetup`, whose check
  keeps a border distance at 0–31 pt.
  Checked where that distance stands
  on a visible uniform box on that
  section; an imported distance
  outside the list stands in the row's
  own words and matches no button. A
  distance act keeps the standing
  style, width, and recorded colour
  exactly — an imported compound
  style, an unoffered width inside
  the check's 0.25–6 pt, and an
  imported colour included — and the
  whole section beside the box
  exactly. Where the distance could
  not move alone — no uniform visible
  box there (none, per-side, inner,
  or a recorded line that paints
  nothing), a selection spanning
  sections (page setup would replace
  every section it touches with the
  handed one), a header/footer caret
  whose page-setup section is not the
  caret page's section, or a section
  value the engine check would move
  beside the distance (a 12 pt width
  it would clamp to 6, a gutter past
  its range) — the chips stand
  disabled with the reason in the row
  and the act refuses with it, nothing
  changed, never silently
  canonicalized. Every other
  section's record stands exactly as
  it stood, bit for bit. The standing
  distance re-clicked is a no-op
  keeping redo and the imported box
  whole; a refusal keeps a seeded
  redo entry standing and reappliable,
  each real act is one undo step, and
  the scene lines stand at the inset
  on that section's pages alone
  (pinned localized, presence at the
  new inset and absence at the old,
  on both sections' pages, 0 pt at
  the page edge and 31 pt at the
  check's far end included).
  Per-section distance survives save
  to `.docx` and reopen, pinned by
  test beside the other section's
  24 pt. A style, width, or colour
  act on that section still lays its
  box back at 24 pt, as those rows
  state. The watermark has no
  per-section form to offer beside
  it: the engine keeps it as a
  document setting, one mark for
  every section, so no section
  watermark button stands here.
- **Page border distance, whole
  document** (batch 64): 0, 6, 12, 18,
  24, or 31 pt from the page edge, on
  every section, the chips in the
  whole-document style/width/colour
  row itself. One page setup handed a
  selection spanning sections would
  replace every section it touches
  with the handed one, homogenizing
  setups that differ, so the act hands
  each section itself — distance alone
  moved — to `layout.pageSetup` in
  turn, the caret re-seated in it and
  the selection the act found restored
  exactly, spanning sections or in a
  header or footer alike. Checked
  where that distance stands on a
  visible uniform box on every
  section; an imported distance
  outside the list stands in the row's
  own words and matches no button. A
  distance act keeps the standing
  style, width, and recorded colour
  exactly — an imported compound
  style, an unoffered width inside
  the check's 0.25–6 pt, and an
  imported colour included — and each
  whole section beside the box
  exactly, differing margins and page
  setups included. Where the distance
  could not move alone on every
  section — no one uniform visible
  box (none, per-side, inner, mixed,
  or a recorded line that paints
  nothing), a section with no block
  of its own a page setup could move
  alone, or a section value the
  engine check would move beside the
  distance on any section (a 12 pt
  width it would clamp to 6, a gutter
  past its range, a lone custom
  column width it would clear) — the
  chips stand disabled with the
  reason in the row and the act
  refuses with it before any
  dispatch, nothing changed on any
  section, never silently
  canonicalized and never a first
  section moved beside a later one
  refused. The standing distance
  re-clicked is a no-op keeping redo
  and the imported box whole; a
  refusal keeps a seeded redo entry
  standing and reappliable; the
  sections move as one undo step,
  Undo restoring the distance and the
  selection the act found; and the
  scene lines stand at the inset on
  every section's pages (pinned
  localized, presence at the new
  inset and absence at the old, on
  both sections' pages, 0 pt at the
  page edge and 31 pt at the check's
  far end included). Whole-document
  distance survives save to `.docx`
  and reopen, pinned by test. A
  style, width, or colour act still
  lays the box back at 24 pt, as
  those rows state. The act is
  explicitly non-recordable: while a
  macro records, the chips disable
  with that reason and the act
  refuses — a recording would keep
  the full section payloads without
  the caret re-seats, and replay
  over a spanning selection could
  lay one section's whole setup over
  both — the stopped macro carries
  no step and replaying it moves no
  margin, and Repeat keeps the
  command it found, never the act's
  page setups. Formatting waiting
  at the caret fails closed: while
  it waits — Backspace's carried
  formatting included — the chips
  disable with that reason and the
  act refuses, since the anchor
  cannot be carried through the
  page setups and handing the props
  back unanchored would leak them
  to a click elsewhere (every
  branch pinned on its own fixture:
  immediate replacement bold, and
  regular after an actual single
  click at scene coordinates and
  after a direct paragraph-selection
  assignment, each isolated with no
  navigation command first that
  could clear the pending formatting
  itself, and moving elsewhere and
  back by either route does not
  resurrect it — the bridge's
  front-end selection moves go
  through the engine's
  `set_selection`, which drops
  carried formatting the caret has
  left, never a raw assignment;
  batch 65, Dot PR #81 P3); the
  autocapitalised-pronoun state is
  the engine's alone and does not
  survive the act.
- **Watermark authored size** (batch 55,
  Dot PR #71 P3): an imported watermark's
  authored box — the size the text is
  stretched to fill, not the default frame
  — stands in the watermark row where it
  governs the paint, and a text, layout, or
  colour act holds it beside the field it
  moves, through undo and redo and save to
  `.docx` and reopen, pinned by test at a
  non-default size with the slot standing
  at the authored box level and turned. A
  hostile size the frame ignores stands as
  stored beside each act while the default
  frame paints.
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
  rows checked; `WC_DEMO_BATCH51=1` scripts
  Relaxed paragraph spacing, a pale yellow page
  colour painting the page, and the standard page
  border box, themes panel open with those rows
  checked; `WC_DEMO_BATCH52=1` scripts the
  DRAFT watermark painting under the body,
  themes panel open with DRAFT checked;
  `WC_DEMO_BATCH53=1` scripts every style
  stepped 2 pt larger, themes panel open
  with the stepped sizes standing;
  `WC_DEMO_BATCH54=1` scripts the DRAFT
  watermark horizontal in blue under the
  body, themes panel open with Horizontal
  and Blue checked; `WC_DEMO_BATCH55=1`
  scripts the page border box dashed at
  3 pt, themes panel open with Dashed and
  3 pt checked; `WC_DEMO_BATCH56=1`
  scripts the page border box Thick at
  its 1.5 pt floor, themes panel open
  with Thick and 1.5 pt checked, the
  thinner widths disabled, and the floor
  stated in the row; `WC_DEMO_BATCH57=1`
  scripts the page border box dashed at
  3 pt in red, themes panel open with
  Dashed, 3 pt, and Red checked;
  `WC_DEMO_BATCH58=1` scripts that
  border with the bottom side off,
  themes panel open with Top, Left,
  and Right checked and Bottom
  unchecked; `WC_DEMO_BATCH59=1`
  scripts the standard box on the
  caret's section alone (the sample
  carries one section), themes panel
  open with this section (1 of 1) Box
  checked beside the whole-document
  row; `WC_DEMO_BATCH60=1` scripts
  the page border dashed at 3 pt in
  red with the bottom side off on
  the caret's section alone (the
  sample carries one section),
  themes panel open with this
  section (1 of 1) Top, Left, and
  Right checked and Bottom
  unchecked; `WC_DEMO_BATCH61=1`
  scripts the page border box dashed
  at 3 pt on the caret's section alone
  (the sample carries one section),
  themes panel open with this section
  (1 of 1) Dashed and 3 pt checked in
  the section style/width row;
  `WC_DEMO_BATCH62=1` scripts the page
  border box dashed at 3 pt in red on
  the caret's section alone (the sample
  carries one section), themes panel
  open with this section (1 of 1)
  Dashed, 3 pt, and Red checked in the
  section style/width/colour row;
  `WC_DEMO_BATCH63=1` scripts the page
  border box dashed at 3 pt in red,
  12 pt from the page edge, on the
  caret's section alone (the sample
  carries one section), themes panel
  open with this section (1 of 1)
  Dashed, 3 pt, Red, and 12 pt
  checked in the section
  style/width/colour/distance row;
  `WC_DEMO_BATCH64=1` scripts the page
  border box dashed at 3 pt in red,
  12 pt from the page edge, on the
  whole document, themes panel open
  with Dashed, 3 pt, Red, and 12 pt
  checked in the whole-document
  style/width/colour/distance row
  (fixture-only harness, same guards
  as every demo flag).

## Honest limits

- Built-in themes only: there is no custom-theme
  creation or import, and no effects or
  set-as-default controls in this panel yet.
  The engine's effects command only suffixes
  the theme name — it paints nothing — and
  set-as-default writes a Normal template this
  frontend does not wire a store for, so
  either button today would pretend; those
  are later batches. Scale font sizes offers
  the four steps above, not the engine's
  percent form or a free delta. Page colour offers the six tints
  above, not a custom colour picker, page
  borders the standard box or none, in the
  offered styles, widths, and colours (or
  automatic), with each side toggling
  beside the others' line, for the whole
  document, and the standard box or none,
  each side toggling beside the others'
  line, and the offered styles, widths,
  colours (or automatic), and
  distances from the page edge for the
  caret's section alone and for the
  whole document — a distance moves a
  uniform visible box alone, not a
  per-side or inner record, and stands
  unavailable with its reason where a
  section value the engine page-setup
  check would move beside it — not a
  custom colour, and the
  watermark the
  gallery texts
  or Remove with the layout and four colours
  above, not a custom text, font, size, or
  transparency picker, and no
  per-section watermark — the engine
  keeps the watermark as a document
  setting, one mark for every
  section — a custom watermark
  an imported document carries paints as it
  stands and keeps its record, authored
  size included, beside a gallery text,
  layout, or colour act. Where native body glyphs antialias
  over the watermark, their fringe blends over
  the paper rather than the ink, a shade
  lighter than the engine raster's. Templates and the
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
