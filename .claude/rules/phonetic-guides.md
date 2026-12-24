---
description: The small text over a word (phonetic guide, ruby), read from its bytes.
paths:
  - "crates/engine/src/phonetic_guide*.rs"
  - "crates/engine/src/html_ruby*.rs"
  - "crates/layout/src/guide*.rs"
  - "crates/engine-wasm/src/word_guides*.rs"
  - "crates/format-docx/src/schema/ruby.rs"
  - "ts/e2e/phonetic-guides.spec.ts"
---

# Phonetic guides (issue #1189)

- **The bytes of the opener are the only truth.** The model has no field for a guide: `Paragraph::guided_words` finds
  the words, `PhoneticGuide::read` says what is over one, `open_xml` + `CLOSE` write a new one. The word is text of its
  paragraph for everything that walks over text; the guide goes with its last letter, like any wrapper.
- **Measured in Word's PDF (25 December 2026):** the narrower of the two stands within the width of the other by
  `rubyAlign`, the word too when the small text is wider (`distributeSpace`: half a gap at each end). The line reaches up
  to `hpsRaise` plus the ascent of the small text (31.62 pt for 20 pt text with 10 pt letters raised by 18), an "exactly"
  high line does not grow and cuts nothing. Word for the web shows `word(small)` in a grey box while one edits: we show
  the guide.
- **On purpose not as Word:** its PDF tears an Arabic word apart to fill a wider small text. Letters that join stay
  together, in the middle (`layout::guide::spreads`).
- **Where the room comes from:** `Guided::of` measures before a line is filled and writes the room into the letters'
  advances (`SpanFx::guide`). Breaking, justifying, carets, clicks and the PDF read advances, so none of them knows of
  guides. No line ends inside a guided word (`BreakRules::guides`); a new caller of the line breaker asks the same.
- **Who paints walks `ParagraphBox::painted_lines`**, never `lines`: it yields each line's small texts behind it.
- **The cache key** holds the opener's bytes and the look of each small run (`paragraph_cache_key.rs`).
- **HTML:** `<ruby>word<rt>small</rt></ruby>`, with our own opener in `data-nge-ruby` through the clipboard's filter
  (`Markup::Guide`). What stands over nothing is text in brackets.
- Read aloud: `A11yRun.guide`; a tagged PDF has `Ruby` / `RB` / `RT`.
