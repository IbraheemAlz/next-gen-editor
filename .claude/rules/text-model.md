---
description: Text as Word writes and reads it. Which run is right to left, which of its two formats it shows, what a document looks like that says little.
paths:
  - "crates/text-pipeline/src/bidi.rs"
  - "crates/engine/**"
  - "crates/engine-wasm/**"
  - "crates/layout/**"
  - "crates/format-docx/**"
---

# Text model rules

## Right-to-left text is marked on its runs (issues #852 / #959 / #997)

- **Word reads the direction of text off the runs (`<w:rtl/>`,
  `SpanStyle::rtl`), never off the letters** (measured on its pages). The mark
  decides two things, each in ONE place: the ORDER
  (`text_pipeline::ParagraphBidi::of_runs`: every stretch of equal marks is
  ordered by itself, the stretches stand in the paragraph's direction; Hebrew,
  by `w:lang w:bidi`, keeps its numbers) and the FORMAT
  (`StyleContext::run_face`: a marked run, or one with `<w:cs/>`, shows ALL its
  text in the complex-script set, any other in the Latin set). A paragraph
  style's `rtl` counts, a character style's and `w:cs` do not order anything.
- **Who marks: the one door `DocumentTree::with_run_marks`**
  (`engine/src/run_direction.rs`), behind `Engine::push_edit`, through which
  every edit reaches the undo stack (`engine-wasm/src/run_marks.rs`). It
  compares the tree with the one before and marks the paragraphs whose text or
  direction changed by the ONE rule `text_pipeline::typed_marks` (the marks
  with which Word shows the line in the order it has here). Never push onto
  the undo stack beside it, and never mark in a command or in the writer.
- **What a file says stays.** A character whose mark is not the rule's is left
  alone, new text beside it is marked like it, a file that was only opened
  saves byte for byte, and Arabic without marks shows as in Word: in the Latin
  size, its signs from left to right.
- A date typed in Arabic turns around its slashes as in Word (`24/12/2026`
  reads from the right).
