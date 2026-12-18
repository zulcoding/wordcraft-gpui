# Proofing / spellcheck (batches 17–18)

Check-spelling-as-you-type in the GPUI frontend, on the
engine's own proofing: embedded SCOWL English
dictionaries, layout squiggles as `Draw::Line` strokes
(red `Wave` for spelling, blue `Double` for grammar),
`review.proofing` / `review.language` commands. No
proofing logic is reimplemented in the bridge or shell.

## What shipped

- **Stroke-preserving scenes**: `page_scene` extraction
  used to drop `Draw::Line`'s stroke, so squiggles
  painted as straight red underlines. `LineSeg` now
  carries `LineStroke` (solid/dotted/dashed/double/
  triple/wave/border patterns) and the painter draws
  each style with the engine rasterizer's geometry
  (wave amplitude `max(width*1.2, 0.8)`, alternating
  quadratic humps; double offset `±width*0.9`; dash
  patterns in line widths), capped and degenerate-safe.
- **Toolbar Spellcheck toggle**: engine
  `review.proofing`. A view preference, not an edit —
  no undo step, no dirty flag, no autosave counter —
  but scenes refresh (layout + paint-generation bump).
  The content revision does not move, so an armed discard
  confirmation, recorded lossy-save consent, autosave
  identity, and find matches stay valid across the toggle
  (paint generation vs content revision are separate,
  Dot PR #34 P3). Setting the current value is a true
  no-op.
- **Toolbar Language panel**: proofing language for the
  selection (whole word at a caret inside one, pending
  format between words — same targeting as font
  controls), plus "Do not check" (`w:noProof`).
  Picking a language clears do-not-check, so the
  toolbar never claims a language is checked while its
  flag suppresses proofing. The button label is honest:
  uniform tag, `no proof`, or `Mixed/unset` (the engine
  does not distinguish mixed from unset; unset proofs
  as the document default).
- **Offered languages are exactly the built-in
  dictionaries**: en-US, en-GB, en-AU, en-CA. Every
  offered tag is test-pinned to actually flag a nonsense
  word. Other languages need a Hunspell dictionary or
  language pack, which this frontend does not install
  yet — they are not offered as if they would proof. A
  document already carrying another language still
  reports it in the label; the bridge accepts any valid
  BCP 47 tag, the menu just has no entry to re-apply it.
- **Screenshot fixture**: `WC_SHOT=1 WC_DEMO_BATCH17=1`
  scripts a misspelled en-US sentence, selected, with
  the language panel open (fixture-only harness, same
  guards as every demo flag).
- **Suggestions panel** (batch 18): toolbar
  **Suggestions** (Shift+F10) shows the spelling/grammar
  issue at the caret with the engine's suggestions
  (`review.suggestions`); clicking one replaces exactly
  the flagged text (`review.applySuggestion`, one undo
  step). The bridge re-verifies the flagged word and
  that the pick is a current suggestion before acting,
  so a stale panel can never type into the document.
  **F7** selects the next issue and opens the panel
  over it; a clean document reports the check complete.
  A mutating proofing act the protected guard refuses
  — language pick, do-not-check, or applying a
  suggestion — asks for that refusal before anything
  runs (batch 90), so it also leaves the AutoCorrect
  continuation at the caret standing: the lowercase-`i`
  reversal behind an auto-capitalised `I ` survives a
  refused language pick, and the Backspace after it
  still restores `i`. A seeded redo stack and pending
  caret format stand through those refusals untouched,
  Redo still applying exactly the undone edit and the
  next typed character keeping its pending style. In a
  protected document with an editable exception, all
  three acts land on a flagged word inside the
  exception and refuse on one outside it with the
  post-check wording ("only the editable regions"),
  the outside word, its language/do-not-check state,
  squiggle, body, selection, and history exact after
  each refusal; the refused suggestion then lands on
  that same word once protection lifts. The bridge
  issue also carries the flagged range itself
  (batch 91) — the engine's `start`/`end`, the same
  range the layout underlines and F7 selects, never
  the asking caret — so two occurrences of one word
  are told apart by range alone, and the mixed
  refusal fixture re-reads the whole outside issue
  (range and ordered suggestions) exact after every
  refusal. The range check is shape, order, and
  same-paragraph only (batch 92): both endpoints
  must decode as a `Pos` exactly as sent — a
  present-but-unparseable endpoint is no issue at
  all, never a guessed default — the start must
  not sit after the end, and both must name one
  paragraph, so identical path and offsets in a
  different story refuse while a same-part range
  stands exact. The range is the engine's own
  report carried exact, not re-checked against the
  document in the bridge. The rest of the reply
  is held to the same exactness (batch 93): the
  engine always sends `message`, `suggestions`,
  and `lang`, so a missing or mistyped one — or
  a non-text suggestion, which a dropping parse
  would silently renumber past — is no issue at
  all, never an issue with a defaulted message
  or language or a shortened pick list. Empty
  values the engine itself sends stand: a
  spelling issue's empty message, an empty
  suggestion list, and the empty tag of a
  language with no code. Ignore All /
  Add to Dictionary stay paint-only session/dictionary
  acts and are no bar in a protected document.
- **Ignore All / Add to Dictionary** (batch 18,
  spelling only): Ignore All (`review.ignoreAll`) is
  session-wide and unsaved, as in Word. Add to
  Dictionary (`review.addToDictionary`) persists to
  `$XDG_CONFIG_HOME/wordcraft-gpui/custom-dictionary.txt`
  (else `~/.config/wordcraft-gpui/custom-dictionary.txt`;
  `WC_CUSTOM_DICTIONARY` overrides), loaded at startup when it exists (created on the
  first add, never by merely launching) and wired
  into every document the shell shows, so added words
  survive restarts and Open/Recover. Persistence is
  verified against the file after each add as an
  exact entry under the engine loader's rules
  (encodings, trim/case/composition, caps) — the
  engine swallows save failures, so wiring alone, or
  a longer overlapping entry containing the word, is
  never claimed as saved (Dot PR #35 P2). With
  no config folder known, the status bar honestly says
  the word was added for this session only. Both are
  paint-only: squiggles refresh, document/dirty/undo/
  autosave do not move.
- **Insert picture** (batch 18): toolbar **Image**
  opens a file picker; the engine (`insert.picture`)
  probes the file's magic bytes (PNG, JPEG, GIF, WebP,
  BMP, TIFF, WMF, EMF — the extension is never trusted),
  inserts inline at natural size fitted to the text
  column, file name as alt text. Missing/non-file/
  over-200 MB paths are refused in the bridge before
  any command runs, as are non-UTF-8 paths — a lossy
  conversion could collapse distinct paths onto one
  replacement-character path and insert a different
  file than picked (Dot PR #35 P2). The picker
  callback is pinned to the document, content
  revision, and selection at open time; if any moved
  while the picker was up it refuses instead of
  inserting into the current document/selection
  (Dot PR #35 P3). Undoable, .docx round-trips, and
  the hybrid-raster banner counts it as an image.
  A picture insert the protected guard refuses asks
  for that refusal before anything runs (batch 86),
  so it also leaves the AutoCorrect continuation at
  the caret standing — the lowercase-`i` reversal
  behind an auto-capitalised `I ` survives it, and
  the Backspace after it still restores `i`. The
  Picture panel's resize (percent and exact width),
  reset-to-original, and alt-text acts the guard
  refuses do the same, and a seeded redo stack and
  pending caret format stand through those refusals
  untouched, Redo still applying exactly the undone
  edit and the next typed character keeping its
  pending style. In a protected document with an
  editable exception, all five acts land on a
  picture inside the exception and refuse on one
  outside it with the post-check wording ("only
  the editable regions"), the outside picture,
  body, selection, and history exact after each
  refusal (batch 88). Identity stands exact too
  (batch 89): with distinct media bytes inside and
  outside, a neighbouring ellipse, and a refused
  insert offering a file the store has never seen,
  the whole inline-object inventory and media
  store (keys and bytes) are unchanged after every
  refused act — blanket read-only refusals
  included — and the refused acts then land on
  those same resources once protection lifts.
- **Screenshot fixture** (batch 18):
  `WC_SHOT=1 WC_DEMO_BATCH18=1` scripts the misspelled
  en-US sentence with a generated BMP picture inserted
  after it, caret inside "quik", suggestions panel open.

## Honest limits

- No right-click context menu yet: suggestions live in
  the toolbar panel (Shift+F10 / F7), not on the
  squiggle itself. The custom dictionary's words are
  edited in Options › Proofing (batch 49, list / add /
  remove over the same list Add to Dictionary feeds);
  where the dictionary file lives is still the host's
  config-folder wiring, with no picker. Picture
  resize/crop/wrap controls are not wired — insert
  only, at natural size.
- No language-pack/dictionary installation, and no
  document-scope language apply in the panel (selection
  scope only, like Word's default).
- Grammar marks paint (blue double) wherever the engine
  layout emits them; grammar rules themselves are the
  engine's, not separately verified here beyond stroke
  geometry.
- Thesaurus shipped as its own panel in batch 37
  (`docs/THESAURUS.md`): the engine's small built-in
  synonym list for the word at the caret (Shift+F7).
  Translate and readability scores are not offered —
  the engine wraps no online translation service and
  offers no readability command, and neither is
  invented in the shell.
