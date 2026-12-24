---
description: Text as Word writes and reads it. Its direction, the look of a document that says little, colours of text and behind it.
paths:
  - "crates/engine/**"
  - "crates/engine-wasm/**"
  - "crates/format-docx/**"
---

# Text model rules (Word's side of each: measured in Word for the web, 2026-12-24)

- **Word reads the direction of text off the runs (`<w:rtl/>`, `SpanStyle::rtl`), never off the letters (#852, #959).** The
  mark decides the ORDER (`text_pipeline::ParagraphBidi::of_runs`: each stretch of equal marks is ordered by itself, the
  stretches stand in the paragraph's direction; Hebrew, by `w:lang w:bidi`, keeps its numbers) and the FORMAT
  (`StyleContext::run_face`: a marked run, or one with `<w:cs/>`, shows ALL its text in the complex-script set, any other in
  the Latin set). A paragraph style's `rtl` counts; a character style's and `w:cs` order nothing.
- **Who marks: the one door `DocumentTree::with_run_marks`** (`engine/src/run_direction.rs`) behind `Engine::push_edit`,
  through which every edit reaches the undo stack. It marks the paragraphs whose text or direction changed by the ONE rule
  `text_pipeline::typed_marks` (the marks with which Word shows the line in the order it has here). Never push onto the undo
  stack beside it; never mark in a command or in the writer.
- **What a file says stays.** A character whose mark is not the rule's is left alone, new text beside it is marked like it, a
  file that was only opened saves byte for byte, and Arabic without marks shows as in Word: in the Latin size, its signs from
  left to right. A date typed in Arabic turns around its slashes as in Word (`24/12/2026` reads from the right).
- **A document that says little gets Word's look, ONE table, `engine/src/word_defaults.rs` (#932, #1016).** Silent
  `<w:docDefaults>` = Times New Roman 10 pt, single lines, no gaps; no `styles.xml` = 12 pt, 278/240 lines, 8 pt after. It
  fills the defaults below every style at read time. A document made here says the same in Arial in its own `styles.xml`,
  never on paragraphs or runs. Arial is drawn with Liberation Sans (`fonts.json` `document_font`) and never reported as
  replaced. The built-in styles are added when used (`builtin_styles`).
- A list button puts a paragraph of the default style into List Paragraph and takes it out again. A line that holds only a
  picture is not stretched by the line spacing.
- **The colour of text that names none (#1019)** is black on a light ground, white on a dark one:
  `engine::text_ground::automatic_text_color` (luma below 60; `w:color auto` = none). The ground is the nearest of run
  shading, paragraph shading, cell, text box, page; a highlight never counts, nor does a gradient (not measured). Layout
  carries it in `StyleContext::ground` (`on(fill)` where a container opens), so every painter and cache key has it; the
  caret asks `text_ground_at` / `text_box_look`. It is read, NEVER written: no colour goes into the model or the file.
- **Two colours lie behind text (#1026):** `SpanStyle::highlight` (`<w:highlight>`) over `bg_color` (`<w:shd>`), each with a
  "none" (`NO_COLOR`) that switches off what a style gives. Painters, clipboard and exports read `shading()`; a tool sets
  both through `with_color_behind` (Word's 16 colours are a highlight, any other a shading).
- **Toggle properties (#913, ECMA-376 §17.7.3):** bold, italic, strike, capitals, hidden and their complex-script twins said by a
  table style, a paragraph style and a character style toggle each other (`char_styles::over_level_below`); an explicit off in a
  style leaves the value below, one `basedOn` chain does not toggle itself, docDefaults' on stays, the run's own is absolute.
