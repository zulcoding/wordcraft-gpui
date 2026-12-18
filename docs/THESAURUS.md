# Thesaurus (batch 37)

A thesaurus panel in the GPUI frontend: Word's
Thesaurus (Shift+F7) over the engine's own
`review.thesaurus`. No synonym list is
reimplemented in the bridge or shell — the bridge
runs the pure command, parses its answer strictly
(a missing or mistyped field, or an answer for a
different word than the one at the caret, is an
error the panel shows, never a list it invents),
and a click replaces exactly the word the engine
looked up.

## What shipped

- **Thesaurus panel** (toolbar Thesaurus, or
  Shift+F7 as in Word), a nineteenth mode of the
  batch-23 links panel with the same pin honesty
  (document + content revision + selection at
  open, re-pinned after each act; a stale click
  refuses with the reason and changes nothing;
  Esc closes). The lookup runs only for this
  mode — opening another panel does not pay it.
  The heading names the word at the caret as it
  stands and how many synonyms the built-in list
  offers for it.
- **Synonym buttons**: one per synonym, in the
  engine's order, each capturing the word and
  synonym it shows — never an index into a
  refreshed list. Clicking replaces exactly the
  word range the engine's `thesaurus_word`
  defines: quotes around the word and the space
  after it stand, an apostrophe inside the word
  is part of it. One undo step; the panel then
  re-looks-up the word as it now stands. The
  bridge re-verifies the word and that the pick
  is still offered before acting, so a stale
  panel can never type into the document, and a
  protected document refuses and changes
  nothing: the selection, formatting
  Backspace had carried at that caret, and
  the AutoCorrect continuation waiting there
  stand as the refusal found them (batch 67,
  pinned by typed style; batch 68 asks the
  guard at the word range before the insert
  runs) — selecting the word
  for the insert must not eat the waiting
  style behind a refusal. The click
  replaces that explicit word range — it is not
  typing over a selection, so it does not follow
  the "Typing replaces selected text" preference:
  with that preference off, typed text goes in
  front of a selection and leaves it standing,
  but a synonym click still replaces the word
  itself (`‘good’` becomes `‘fine’`, never
  `‘finegood’`), the preference is left exactly
  as found, and one undo restores the quoted
  word exactly. Pinned by a regression test with
  the preference off, refusal included.
- **Casing is kept**: the engine's list is
  lower-case, so synonyms are dressed in the
  word's own casing before they are shown —
  `Good` offers `Fine`, `GOOD` offers `FINE` — and
  a button label is exactly the text a click
  inserts. A mixed-case word keeps the synonym
  as listed.
- **Selection honesty**: a caret in a word, the
  word itself selected, the word plus its
  trailing space (as a double-click selects —
  its focus stands on the next word, so the
  bridge probes the selection's own ends), or
  the quoted word all look up that word. A wider selection is
  refused with the reason — the engine answers
  for the word at the selection's focus, and
  presenting that as the selection's synonyms,
  then replacing only it, would misdescribe what
  was selected. A caret between words, on
  punctuation, or in an empty paragraph likewise
  stands as "no word at the caret", never as an
  empty entry.
- **Look again** (Enter) re-looks-up as the caret
  now stands. Like Recount / Reload it is
  deliberately not pin-gated — it is how a stale
  panel recovers without closing — and it edits
  nothing. Reading mutates nothing either: no
  revision bump, no dirty flag, no undo step,
  selection unmoved, pinned by test. Formatting
  Backspace carried at a caret inside the word
  also survives the lookup (batch 66): the
  selection is not parked at the word's start
  when the caret already answers for the word,
  so the next character still types in the
  carried style, pinned by typed style.
- **Screenshot fixture**: `WC_SHOT=1
  WC_DEMO_BATCH37=1` scripts a closing paragraph
  with the caret inside "good", thesaurus panel
  open listing its synonyms (fixture-only
  harness, same guards as every demo flag).

## Honest limits

- The engine's thesaurus is a small built-in list
  of common words. A word it does not carry
  stands as "no synonyms in the built-in list" —
  that is the whole answer, not a loading state.
  There are no definitions, antonyms, or
  part-of-speech groupings, because the engine
  does not offer them.
- No Translate: the engine catalog marks
  `review.translate` as needing an online
  translation service the engine does not wrap,
  and this frontend wires no such service, so no
  Translate button is offered as if it would
  translate. The same honesty applies to
  readability scores: the engine offers no
  Flesch-style command, and the panel does not
  invent one in the shell. Spelling and grammar
  issues themselves remain the Suggestions panel
  and F7 (`docs/PROOFING.md`).
- No typed-word search: the panel looks up the
  word at the caret, like Word's Shift+F7. To
  look up another word, click in it and Look
  again. No right-click Synonyms submenu yet —
  the panel is the surface, as with Suggestions.
- Screenshot is Xvfb/lavapipe, not real-display
  proof. Alpha HOLD #6 (real display/GPU) and
  #11 (IME) unchanged.
