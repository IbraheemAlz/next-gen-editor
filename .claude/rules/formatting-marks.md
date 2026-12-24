---
description: The switches that show spaces, tabs, paragraph ends and breaks (View > Formatting Marks, Ctrl+Shift+P) and hidden text (View > Hidden Text).
paths:
  - "crates/layout/src/format_marks*.rs"
  - "crates/engine-wasm/src/format_marks*.rs"
  - "crates/engine-wasm/src/{hidden_view,shown_hidden_tests}.rs"
  - "crates/engine/src/hidden_text.rs"
  - "packages/ui/src/formattingMarks.ts"
  - "ts/src/state/object-anchor.ts"
  - "ts/e2e/{formatting-marks,show-hidden-text}.spec.ts"
---

# Formatting marks (issue #1261)

- **They are paint on the screen and nothing else.** No glyph, width or caret stop knows of them, and nothing that leaves the screen has one: the file, a copy, an export, the PDF, the word count, the undo steps, the crash log. Never lay out for a mark. `format_marks_tests.rs` compares every page with the switch on and off: the display list is the same but for what the marks add, and nothing else.
- **Where a mark stands is ONE module, `layout::format_marks`.** It reads a finished `ParagraphBox` and its `ParagraphSource` (the text it was laid out from). `source` and `ParaFlow::ends_cell` are paint: they are in no fingerprint and no cache key. A new sign joins `Row::signs_in` (a character) or `MarkSheet::paint` (the end of a line).
- `render::scene::build_marked_scene` paints a paragraph's marks right behind its letters, so cells, notes, bands and text boxes have them without a walk of their own; words inside a drawing have none. Every other scene builder has no sheet, and so no marks.
- **The signs are paths** (no face has all of them), pale blue-grey, paler on a dark ground (`is_pale` of the text's colour). What shows something else than its text (a field's value, a symbol) is read through `VisualRun::reads_as`.
- **A break is a dotted line with its name** to the far side of its column: single for a page or a column, double for a section, whose line takes the place of the paragraph's ¶ (as in Word). The NEXT section says of which kind it is. In a cell a page break is a small bar, in a note, a band or a text box a line's end: there it breaks nothing.
- **The names travel with the command** (`SetFormattingMarks { enabled, names }`), because the engine holds no words of the interface: `breakNames()` in `@nge/ui`, the words of the Breaks menu. The switch sends the command again when the interface changes its language (`nameBreaksAgain`).
- **View state:** the browser keeps the choice (`nge.formatting-marks`), and `setupEngine` tells every engine before its first page, the one after a crash too.
- **Speed:** the switch paints the canvases in view again and lays out nothing. A page's name for the painter is `PageFacts::stamp` mixed with the marks (`ShownMarks::stamp`); with the switch off it is the old stamp. Whatever else a mark comes to depend on joins that mix, or its page is not painted again.
- **A break one sees goes where one clicks:** on the line that a page break ends the caret stands in FRONT of the break, by a click, End or a step from line to line (`in_front_of_page_break`), so that Delete takes it. A drag out of the letters and Shift+End take it in; a press that slips (`dragged_to`) does not. The other breaks need no rule: they are the end of their line or paragraph.
- **The anchor beside the paragraph of a selected floating object** is no paint of the engine but part of the picture's overlay (`object-anchor.ts`): the caret of an object's selection stands in that paragraph, so nobody asks for its place.

## Hidden text on the screen (issue #910)

- **It shows with the marks, as in Word, or by a switch of its own** (`SetFormattingMarks.hidden_text`, kept as `nge.hidden-text`). The marks change no line; this does: the page is laid out as if nothing were hidden, with dots under what is (`SpanFx::hidden_shown`, painted under the letters, lower than an underline).
- **Whether it shows stands on the tree, `DocumentTree::hidden_shown`,** and is in no file, no undo entry's difference and no revision. Two questions, and no third: `hidden_on_screen()` for the page, the caret, a click, Find and every edit, `hidden_text()` for whatever leaves the editor (a copy, an export, the PDF, a table of contents, a reference). Who forgets to choose gets the printed text, so nothing can leak. A page for the PDF or for the page numbers written into a file is laid out from `as_printed()`.
- **While it shows it is text like any other:** the caret stops in it, Backspace takes its letters, what is typed in it is hidden like its neighbours (`shown_insertion` steps aside). So an edit depends on the switch, and unlike the marks alone the command is in the crash log, and the switch in the recovery snapshot (`EngineSnapshotV1::shows_hidden_text`), or a replay would put a word elsewhere.
- **The cache keys know it only where something is hidden:** a paragraph's (`paragraph_cache_key`), a table's (`table_cache`), the whole layout's (`incremental_layout::same_rules`). A document that hides nothing is not laid out again when it is switched (`hides_text`).
- Numbers count what shows: a list item, a note and a page number on the screen are those of the text on it. A copy and a print count the printed text.
