# Page setup (batch 20)

Margins, orientation, and columns in the GPUI frontend, on
the engine's own Layout commands (`layout.margins`,
`layout.orientation`, `layout.columns`, state from the
pure `layout.section`). No page-setup logic is
reimplemented in the bridge or shell: undo grouping, the
protected-document guard, margin rotation on orientation
change, and `.docx` round-trip are the engine's.

## What shipped

- **Toolbar Page setup panel**: heading with the caret
  section's orientation, page size, margins, columns, and
  section position. The panel is pinned to document +
  content revision + selection at open (same pin as the
  picture panel) and re-pinned after each successful
  apply; a stale apply refuses with the reason in the
  status bar. Unapplied field text survives a refresh.
  Fields have their own focus: typing never leaks into
  the document; Tab cycles fields, Enter applies the
  field's group, Esc closes.
- **Margins**: Word's presets (Normal, Narrow, Moderate,
  Wide, Mirrored, Office 2003 — Mirrored turns mirror
  margins on, the others turn it off, as the engine
  command does) plus exact Top/Bottom/Left/Right fields
  in points, fractions kept. Negative or non-finite
  margins and margins leaving under 36 pt of text room
  on any touched section are refused before any command
  runs, never clamped — and so are margins (preset or
  exact) that would strand the existing columns at the
  new text width on any touched section: equal columns
  must keep 18 pt each, space included, and a stored
  unequal row must still fit inside the width (shrinking
  the margins past a stored row is fine; it need not fill
  the width). Word's exact (negative) top/bottom
  margin from a file is reported signed and kept by
  re-applying it unchanged; a new negative value refuses
  instead of silently counting as zero.
- **Orientation**: Portrait / Landscape. The engine swaps
  the page sides and rotates the margins with the paper,
  as Word does. The turn is refused before any command
  runs when the existing columns would no longer fit the
  turned page's text width (other side less the rotated
  margins and gutter) on any touched section, so turning
  landscape columns portrait can never strand them.
- **Columns**: One / Two / Three equal, Left / Right
  unequal (narrow column one third of the text width
  after the space), separator line toggle (preserves
  stored widths exactly, header/footer included), and
  an exact space field for equal columns (0–300 pt,
  refused outside, never clamped). The bridge always
  passes `apply: "section"` — a text selection never
  gains section breaks from this panel, unlike the
  engine's gallery default. Setting the space where
  any touched section stores column widths refuses
  rather than resizing them from one number. Left /
  Right is checked only for the exact preset geometry:
  a custom unequal split from a file shows as unequal
  columns, and clicking Left/Right replaces it. Every
  column apply is fit-checked before any command runs
  — each column at least 18 pt (0.25″) in every touched
  section, the narrow Left/Right column included — so
  a narrower selected section never silently gets
  columns that do not fit.
- **Multi-section honesty**: a body selection spanning
  sections applies to every touched section, and the
  heading says so before the click (values shown are the
  caret section's). The engine clones one columns value
  onto every touched section, so applies that must
  preserve each section's layout refuse over a mixed
  selection and change nothing: separator and space
  when the touched sections' column layouts differ, and
  Left/Right when their text widths differ (each section
  needs widths computed from its own text width) —
  apply in one section at a time instead. From a
  header/footer, state and applies target the section
  the engine resolves for the shown story; the heading
  does not claim a section index the bridge cannot know.
- **Refusals change nothing the user can feel**
  (batch 87): in a protected (read-only) document
  every apply — margin preset, exact margins,
  orientation, equal/unequal columns, separator,
  column space — asks for the guard's refusal at
  the standing selection before any command runs,
  so a refusal that changed nothing also leaves
  the AutoCorrect continuation at the caret (the
  lowercase-`i` reversal behind an
  auto-capitalised `I `), a seeded redo stack,
  and pending caret format standing. Bridge
  validation and no-op checks still refuse or
  return first. The whole page-setup state —
  fractional margins, gutter, mirror margins,
  stored column widths, section position — and
  every section's raw geometry stand exact
  after each refusal, including in a second
  section whose geometry differs from the
  first in every field (batch 88).
- **No-ops checkpoint nothing**: re-applying the current
  preset (mirror setting included), exact margins,
  orientation, column count/shape (exact Left/Right
  geometry included, from a header/footer too),
  separator, or space adds no undo step and does not
  dirty the document.
- **Fractional points report as themselves** (Dot PR #36
  P3): `pt_label` keeps fractions (`180.5 pt`, not
  `181 pt`) in the picture heading/status and every page
  setup label.
- **Screenshot fixture**: `WC_SHOT=1 WC_DEMO_BATCH20=1`
  scripts narrow margins, landscape, and two columns on
  the sample with the panel open (fixture-only harness,
  same guards as every demo flag).

## Known gaps

- No paper-size picker (Letter/A4/…), gutter, header/footer
  distance, or apply-to scope choice (whole document /
  from here forward) yet; the heading shows the current
  page size.
- Column counts above three are reachable only from a
  document that already has them (the bridge accepts
  1–12); the panel offers the Word gallery shapes.
- Screenshot is Xvfb/lavapipe, not real-display proof.
