# Engine UX Specification & Roadmap

Authoritative description of how the editor MUST behave. Replaces ad-hoc judgement when a question comes up like "what should arrow-left do here?".

Rooted in:
- **UAX #9** — Unicode Bidirectional Algorithm.
- **UAX #29** — Unicode Text Segmentation (grapheme, word, sentence).
- **W3C `contenteditable`** conventions (no spec is normative; cite Chromium / Gecko behaviour where they agree).
- **MS Word**, **Google Docs**, **LibreOffice Writer**, **OnlyOffice** observed behaviour.

When two references disagree, **MS Word wins** for arrow / selection semantics — every user in the target market built their muscle memory there. Where Word's behaviour is itself ambiguous or platform-specific (e.g., macOS option-arrow vs Windows ctrl-arrow), we pick the most common cross-platform variant and pin it.

Conventions:
- `[STATUS]` tag on each rule: `[DONE]` = current engine matches, `[PARTIAL]` = partially implemented, `[TODO]` = not yet wired, `[INVARIANT]` = must never regress.
- "Logical order" = byte order in the UTF-8 source string. "Visual order" = left-to-right pixel order on screen after BiDi reorder.
- "Caret offset" = byte offset inside the host paragraph's `text` field, always at a Unicode `char_boundary`.

---

## I. Caret Navigation (Linear & Spatial)

The caret is the engine's primary navigational state. Every motion command mutates `SelectionState { anchor, caret, ideal_x, kind }` and emits `SelectionChanged`. The UI is a passive renderer.

### I.1 — Left / Right (logical step)

| Modifier | Behaviour |
| --- | --- |
| none | One **grapheme cluster** in logical order (UAX #29 grapheme break). At paragraph start, wrap to end of previous paragraph in the doc-flat walk. At paragraph end, wrap to start of next. At document boundary, pin. |
| Shift | Same motion; anchor stays put. Selection becomes (anchor, new caret). |

**Grapheme caret stops** `[DONE]` (epic #555 row 2, cursor memo §1 / §3) — the logical fallback steps (`step_left` / `step_right`) walk `grapheme_indices`, and the line geometry every spatial motion and hit-test reads (`Engine::document_geometry`) carries caret stops on grapheme boundaries only (`engine-wasm/src/grapheme_slots.rs`): a base and its marks are one stop, a ligature over several clusters (Amiri's `تب`, a Latin `fi`) is split evenly across its advance, and a run boundary inside a cluster (an emoji ZWJ sequence split across faces) offers no stop. A click can therefore never land inside a cluster either.

**Hidden text is stepped over** `[DONE]` (issue #857; Word's print and desktop default, 2026-12-24) — text formatted Hidden is not on the page, and no key stops in it: Left / Right cross it together with the visible character beside it, a paragraph hidden with its mark is no line and no stop, Backspace / Delete take the next VISIBLE character and leave the hidden text where it is. Hidden text between two selected visible characters is deleted with them (as in Word); at the edge of the selection it stays. What is typed or pasted beside hidden text is visible. Copying never takes hidden text along. To bring it back: select across it and clear the Hidden box of the Font dialog. One rule: `engine::HiddenText`, walked by `hidden_view::CaretWalk`.

**Backspace is finer than the caret** `[DONE]` (issue #776, oracle row J4: Word for the web and Google Docs, 2026-12-23) — a collapsed Backspace right after a letter and its combining marks (Unicode `Mn` / `Me`) deletes the LAST mark alone, one code point per press, then the bare letter: `كَتَبَ` → `كَتَب` → `كَتَ`; after shadda + fatha the fatha goes, then the shadda; the same for Hebrew points and decomposed Latin accents. The arrows, a forward Delete and Ctrl+Backspace are unchanged (whole clusters / words). What a reader sees as ONE symbol still goes in one press: an emoji with its ZWJ parts, skin tone, variation selector or keycap, a flag, a letter with an invisible mark (a variation selector goes with it), Hangul jamo, an inline object. A lam-alef is two letters: the alef goes. A ZWNJ (Persian Shift+Space) or a ZWJ right before the caret goes alone too and leaves its letter (issue #811, Word for the web, 2026-12-24: `می` + ZWNJ + Backspace + `x` is `میx`); only a ZWJ between two emoji belongs to their one symbol. One rule (`engine::Paragraph::backspace_offset`, module `backspace`), read by the one planner (`Engine::collapsed_delete_plan`), so the body, table cells, headers / footers, notes, text boxes and review mode (the mark alone is recorded as deleted) agree.

**Cross-paragraph wrap** `[DONE]` — `step_left` / `step_right` already descend into table cells via `doc_paragraph_neighbor`. Cell-paragraph at offset 0 + Left → end of preceding cell-paragraph (or out of the cell to the body paragraph above, if at row 0 col 0). Symmetric for Right.

**Pin at document boundary** `[INVARIANT]` — never wrap from end-of-doc to start.

### I.2 — Up / Down (spatial step)

Walks the **line geometry** (`document_geometry()`'s flat `Vec<LineGeom>`), not the document tree.

| Modifier | Behaviour |
| --- | --- |
| none | Find the geometrically adjacent line above (Up) / below (Down) the current line's `y_top`. Snap caret to the slot nearest `ideal_x`. |
| Shift | Same motion; anchor stays put. |

**`ideal_x` — sticky column** `[DONE]` — On the first vertical motion of a gesture, lock `ideal_x` to the caret's current `x`. Subsequent verticals re-use it. Cleared by any Left/Right/Click/Type. Lets the caret snap back to its original column after wandering through short lines.

**Spatial scan, not doc-order** `[DONE]` — Tables interleave cells in document order in a way that doesn't match visual order: `cell(0,1)` follows `cell(0,0)` in the array but sits to the right on the same row, not below. Up/Down must scan by `y_top` and tie-break by horizontal distance to `ideal_x`.

**Text columns** `[DONE]` (epic #555 row 40; not measured in Word for the web) — Up / Down follow the text: the lines of the caret's own column first, at its end the first line of the next column in reading order (page, section on the page, column; a right-to-left section begins at the right), then the next page. `ideal_x` keeps its distance from the column's leading edge. PageUp / PageDown stay in their column and go to the text's end where the column has no line left.

**Text a row of an exact height has no room for** `[DONE]` (issue #255; not measured in Word for the web) — The row does not grow, its text is cut at the cell. Up / Down, the page steps, clicks and the marks of a selection pass the hidden lines by. Left / Right and typing go through them, so the text can be reached; the caret stands at the end of the last line that shows until it comes out again.

**Boundary escape (table trap)** `[DONE]` — When the spatial scan finds no candidate AND the caret is inside a cell, fall back to the closest body line outside the containing table. `insert_table` auto-appends a trailing paragraph so the boundary always exists.

**Slotless target lines** `[DONE]` — An empty paragraph's placeholder line has zero caret slots. When the target line is slotless, land on `line.start_byte` rather than bouncing back to the previous caret position.

**Page-boundary continuity** `[INVARIANT]` — The Y proximity scan must work across page breaks. `LineGeom.y_top` is absolute document-Y; pages are stacked vertically with `PAGE_GAP_PT × scale` between them. Pressing Down at the bottom line of page N lands on the top line of page N+1 (or the body line that paginated to N+1).

**Home / End / PageUp / PageDown** `[TODO]`:
- **Home** — caret to start of current line. **Shift+Home** — extend. **Ctrl+Home** — caret to document start.
- **End** — caret to end of current line. **Shift+End** — extend. **Ctrl+End** — caret to document end: the end of the LAST paragraph in document order, inside a trailing table's last laid-out cell when the story ends in one (a vertically merged continuation cell is never a caret home); Select All and Shift+Down past the last line end there too (`story_edge_pos`, issues #637 / #638). `[DONE]` (issue #738, Word for the web and Google Docs, epic #733 rows A1 / A2): on a WRAPPED line (the paragraph's next line starts where it ends) a collapsed End stops BEFORE the separators the line ends in (`engine::words::trailing_separators_start`), so a letter typed there joins the line's last word on that line (`zeta |eta` → `zetaQ eta`); a wrapped line broken inside a word, and the paragraph's last line, end at the line's end. Shift+End still extends to the wrap point, through the trailing space (owner decision 2026-12-23, row B4: Google Docs and ours agree, only Word for the web differs). The line is the ONE `caret_line` resolution (epic #555).
- **Ctrl+Up / Ctrl+Down** `[DONE]` (issue #739, epic #733 row A4) — `MoveDirection::ParagraphUp`: the caret to the start of its paragraph, or, already there, to the start of the previous paragraph; `ParagraphDown`: to the start of the next paragraph (the story's last paragraph: its end). Logical document order (`doc_paragraph_neighbor`: into and out of table cells, inside the active story), the same in an RTL paragraph. **Shift** extends paragraph-wise. Applied to the caret overlay at once, like the other vertical moves (`isVerticalMove`).
- **PageUp / PageDown** `[DONE]` (issue #1477, measured in Word for the web, 25 Dec 2026) — caret moves by one viewport-height in line geometry; `ideal_x` preserved. **The window goes along by its whole height**: the line behind the last one stands at the upper edge, and the caret keeps its height in the window (between two pages it takes the nearest line, and the window gives way as far as it takes to see it); at the ends of the document the window goes to its end (#673). With the caret out of the window the key goes on from the CARET, not from what one sees, and brings it back into view. **Ctrl+Home** shows the upper edge of the first page (Word for the web cuts 30 px of it off). Every other key moves the view only as far as it takes to see the caret. As many up as down end on the line they began on (issue #1032, Word for the web): a run of these keys counts its steps from the depth it began at, not from line to line; any other key, a click or an edit begins a new run. **Ctrl+PageUp / PageDown** — page-card-boundary jump (start of next/previous paginated page).

### I.3 — Mouse pointer

| Gesture | Behaviour |
| --- | --- |
| Single click | Hit-test → place caret at nearest slot. Anchor + caret collapse to same position. Reset `ideal_x`. `[DONE]` |
| Click beside a line, on the side it begins at | The start of the line. Where the line begins with a word that is read the other way (`مرحبا hello` left to right, a click left of it; `hello مرحبا` right to left, a click right of it), the END of that word: the edge one clicked at (epic #555; Word for the web and Google Docs, 2026-12-25). A drag that goes out there takes the line to its start all the same (not measured). On the other side it is the end of the line (#553). `[DONE]` |
| Click behind the letters of a line that a page break ends | The caret stands in FRONT of the break, so that Delete takes it (#1261); End, Up and Down do the same. A drag out of the letters and Shift+End take the break in. Not measured in Word for the web. `[DONE]` |
| Drag | `pointermove` during drag → extend selection (anchor pinned at down position, caret follows). Cross-page drags continue to resolve via document-absolute coords. A drag over a whole paragraph that ends behind its text takes the paragraph's mark along, as do Shift+End and Ctrl+Shift+End (#608). `[DONE]` |
| Double-click | Selects the WORD under the pointer — the word model of §II (the same one word motion uses): a text / punctuation / object unit **with the separators after it** (cursor memo §6), chosen from the logical character under the pointer, or the line's logical last word past its end (#553). A double-click on a space selects the word that space trails. Issue #598: the second PRESS selects (`SELECT_UNITS_IN_PAGE { unit: Word, from = to }`, so a key typed right after it replaces the word); the `dblclick` event only selects (`SELECT_WORD_AT`, same resolution) when no press did. Typing over the selection keeps its trailing separators when a word follows (`engine::words::typing_replace_end`): `one two three`, double-click `two`, type `X` → `one X three` — Google Docs does the same; the owner kept it over Word for the web's `Gdelta` (#723 not planned, 2026-12-23). The SAME rule covers an IME commit (and its preview, #571), and every paste since #605: a single- or multi-line plain paste (`a\nb` → `one a` / `b three`) and an HTML paste (its last paragraph's text decides); a paste ending in a space of its own replaces the whole selection. `[DONE]` |
| Press on the selected text | Decides nothing (#1239, as in Word; the details are not measured there). Let go within 4 px, the caret goes there. Moved further, the text goes along: a line of its own shows where it would go in, the selection stays, and letting go moves it, with Ctrl held (Option on a Mac) copies it: one undo step, the text selected at its new place. Escape, another button, a window that loses the focus, letting go beside the pages, outside the window or on the selection itself change nothing; the pointer may leave the window and come back. A second press in quick succession goes on selecting by words, a finger opens the menu. It is a cut and a paste: into cells and out of them, inside a header, a note or a text box, the same in review mode; a place that takes no text refuses before anything has gone. Cells, a picture, a part of a formula, the first words and the box of a content control are not dragged, and Control + click on a Mac opens the menu. `[DONE]` |
| Drag after a double / triple click | Grows by whole words / paragraphs (cursor memo §6): `SELECT_UNITS_IN_PAGE { from: the press, to: the pointer }` on every move. Forward, the anchor is the first unit's start and the caret the far end of the unit under the pointer; back past the first unit, the anchor is its END — the double-clicked word stays selected. `[DONE]` (#598) |
| Drag held at the upper or lower edge of the view | The page scrolls by itself, also while the pointer rests (#1448): from 12 px inside the edge on, the faster the further out the pointer is, outside the window too, two pages a second at most. A drag that marks text (letters, words, paragraphs) goes on marking, up to the edge of what is visible and no further; dragged text keeps its line under the pointer, so that it gets from the first page to the third without the wheel. It stops when the button comes up, with another button, with Escape (what is marked stays marked) and when the window loses the focus. Inside the view nothing scrolls, nor along a line at the edge on which the press lies; a finger scrolls as ever. Not measured in Word. `[DONE]` |
| Triple-click | Whole paragraph (`SELECT_UNITS_IN_PAGE { unit: Paragraph }` at the third press, `SELECT_PARAGRAPH_AT` on the `click` without one). `[DONE]` |
| Quadruple-click | `[TODO]` — Whole block (cell content if inside a cell; whole table if `SELECT_TABLE`; whole document on the body). |
| Shift+click | Extend selection from anchor to hit position. `[TODO]` (currently a fresh click resets anchor). |

---

## II. Word Boundaries (UAX #29)

The target word boundary algorithm is UAX #29's `WB1`–`WB14`.

**Word motion** `[DONE]` (epic #555 row 20, cursor memo §5) — `step_word_left` / `step_word_right` and `DELETE_AT_CARET { by_word: true }` share `word_units` (`crates/engine/src/words.rs` since issue #598): UAX #29 word segments (`split_word_bounds`: `isn't`, one ideograph, a letter with its marks stay whole; issue #743 — a FULL STOP inside a segment ends the word and is punctuation of its own, so `3.14` is `3` `.` `14` and `www.example.org` is `www` `.` `example` `.` `org`) classified as **text**, **punctuation** (a class of its own; adjacent punctuation is one unit), **separators** (horizontal white space — space, tab, no-break space; adjacent ones are one unit) and **objects** (an inline object's `U+FFFC`, and since #598 a line / page break — any UAX #29 newline — a word by itself). Ctrl+Right skips a run of one class, then the separators after it; Ctrl+Left skips separators, then a run of one class. So Ctrl+Right over `word, next` stops at `,` then at `next`. A tatweel or harakat stays inside its Arabic word.

**The Arabic comma and question mark belong to their word** `[DONE]` (epic #555 rows W1 and D1: Word for the web AND Google Docs, 2026-12-25) — `،` and `؟` right behind a letter or a digit: Ctrl+arrow does not stop in front of them, a double-click takes `عليكم،` with its comma, Ctrl+Backspace behind the comma takes both. The Latin `.` `,` and the brackets stay words of their own, and so does what follows the sign (`حقا؟!` is `حقا؟` and `!`). `؛` is not measured and stays punctuation. Find with "whole words only", Shift+F3 and the Format Painter go by the letters alone.

**Word selection** `[DONE]` (epic #555 row 22, issue #598) — the SAME model: `engine::words` owns the classifier, and a WORD is one unit plus the separators after it (separators at the start of a paragraph are a word of their own; a line / page break, like an inline object, is a word by itself). Double-click (`Paragraph::word_bounds`), the drag after it, Ctrl+Right (the end of the word = the start of the next), Ctrl+Left (the start of the word before the caret) and Ctrl+Backspace / Delete all read it — so `word, next` holds the words `word`, `, `, `next`.

**A full stop ends a word** `[DONE]` (issue #743, epic #733 row B5: Word for the web AND Google Docs) — a double-click on `12` of `123.45` selects `123`, on `b` of `a@b.com` selects `b`, on `example` of `www.example.org` selects `example` (UAX #29's MidNumLet join is undone for `.`, `․`, `﹒`, `．`); the apostrophe still joins (`don't`, `don’t` whole). Ctrl+arrows stop at the same edges. Kept as before (owner decision 2026-12-23, row B6 — Google Docs and ours agree, only Word for the web splits): `abcعربي` stays one word; the comma of `1,000` and the colon of `a:b` are unobserved and still join.

### II.1 — Ctrl/Cmd + ArrowLeft / ArrowRight

| Motion | Target rule |
| --- | --- |
| `WordLeft` | Caret jumps to the start of the previous **word break** (UAX #29 WB boundary preceding the caret, after skipping any whitespace-only segment). Word's "go to start of previous word" semantics. |
| `WordRight` | Caret jumps to the start of the **next word** — i.e., the WB boundary AFTER the run of whitespace following the current word. NOT the end of the current word. Word's "go to start of next word" semantics. |

**Cross-paragraph** `[DONE]` — At paragraph start, WordLeft hops to the end of the previous paragraph in the doc-flat walk (descends into cells). At paragraph end, WordRight hops to offset 0 of the next paragraph.

**Shift extends** `[DONE]` — `extend: e.shiftKey` carries through to the engine's anchor/focus model.

**Alt+Arrow** `[RESERVED]` — Treat as a no-op for now. macOS Word uses Option+Arrow for word-jump; this overlap is intentional — the TS wiring is `(ctrlKey || metaKey) && !altKey`, leaving Alt available for future motions (subword? camelCase split?).

### II.2 — Ctrl/Cmd + Backspace / Delete

| Motion | Target rule |
| --- | --- |
| Ctrl+Backspace | Delete from caret backward to the previous word boundary. `[DONE]` |
| Ctrl+Delete | Delete from caret forward to the next word boundary. `[DONE]` |
| Cmd+Backspace (Mac), and the browser's other "delete to the start / end of the line" | From the caret to that end of its visual line; at the end itself the break goes and the lines join. A selection goes alone. One undo step. `[DONE]` (issue #673) |

### II.3 — Word segment classification

Current rule: word motion and word selection both follow the rule below (`engine::words`, see §II). The UAX #29 segmenter is `unicode-segmentation`'s `split_word_bound_indices`; the segments are then classified (text / punctuation / separator / object) and adjacent punctuation and separators merged.

Target rule (UAX #29 with carve-outs for ergonomic Word/Google Docs behaviour):

1. **Letter run** — any consecutive `Letter` or `Mark` chars (UAX #29 ALetter / Hebrew_Letter / Katakana / etc.).
2. **Number run** — `Numeric` chars, with `MidNum` (`,`) joining adjacent number runs (`1,000` is a single word). A full stop does NOT join (issue #743: `3.14` is `3` `.` `14`, as Word for the web and Google Docs select it).
3. **Whitespace run** — `White_Space`-property chars.
4. **Other run** — punctuation, symbols, control chars; adjacent ones form ONE run (cursor memo §5). `،` and `؟` at its start, right behind a letter or number run, belong to that run (epic #555).

`WordLeft` / `WordRight` jump from the start of one Letter/Number run to the start of the next, skipping intermediate whitespace and treating each "other" run as a word of its own.

**Apostrophe inside words** — `"isn't"` is ONE word (WB6 / WB7). Don't break at the apostrophe.

**URLs and emails** — out of scope for caret motion. They're a tokenizer concern; treat them as ordinary word runs: motion and double-click split them at `.` (issue #743) and `/`.

---

## III. BiDi (RTL/LTR) Navigation — UAX #9

The hardest part of the spec. Measured in Word for the web and in Google Docs on 2026-12-25 (epic #555): both go by the TEXT, not by the picture.

### III.1 — Left and Right go by the text

The direction of the PARAGRAPH says which key leads on in the text, never the direction of the word the caret is in:

| Paragraph base direction | ArrowLeft | ArrowRight |
| --- | --- | --- |
| LTR (English-led) | one place back in the text (offset−) | one place on (offset+) |
| RTL (Arabic-led) | one place on (offset+) | one place back (offset−) |

`[DONE]` — so inside a word that is read the other way the caret moves against its key. `hello مرحبا`, End, Left, Left: the caret stands between `مرح` and `با`; Home, Right eight times in `hello مرحبا world`: behind the second Arabic letter. From one end of a line to the other every place of the text is met once, there and back, with Shift too (issue #1227, `visual_walk.rs`). A selection is left to its end by the key that leads on, to its start by the other one; so is a selected picture or placeholder. Until 2026-12-25 the arrows went by the picture here (a press never moved the caret against its key), which neither program does.

### III.2 — Word jump in BiDi

The same rule applies to Ctrl+Arrow:

| Paragraph base direction | Ctrl+ArrowLeft | Ctrl+ArrowRight |
| --- | --- | --- |
| LTR | `step_word_left` (logical backward) | `step_word_right` (logical forward) |
| RTL | `step_word_right` (logical forward) | `step_word_left` (logical backward) |

`[DONE]`

### III.3 — In a table

`[DONE]` — in a cell the direction of the CELL's paragraph counts, not the body's and not the table's, also for the key that leaves the cell: on to the start of the next cell in the text, back to the end of the one before, whichever side it stands on. In a right-to-left table with English text, Right at the end of the first cell goes to the second one, which stands on its left; in a left-to-right table with Arabic text, Left does. Behind the last cell the text behind the table follows.

### III.4 — Direction-aware Home / End

| Paragraph base direction | Home lands on | End lands on |
| --- | --- | --- |
| LTR | Logical offset 0 (visual leftmost slot) | text.len (visual rightmost slot) |
| RTL | Logical offset 0 (visual RIGHTMOST slot) | text.len (visual LEFTMOST slot) |

Both Home and End are logical — they refer to the **start** and **end** of the paragraph's text in source order, which is the visual leading and trailing edge respectively. Word's behaviour.

### III.5 — Caret rect orientation at the BiDi seam

A caret at the boundary between an LTR run and an RTL run has TWO valid visual positions — one at the trailing edge of the LTR run, one at the trailing edge of the RTL run (which visually point in opposite directions). `[DONE]` — an arrow draws the caret beside the word that is read the way of the paragraph, unless the other word's end has no place of its own left (`visual_walk::stops`), so that each place of the text has one place on the page; a click, Up and Down draw it on the side one pointed at (`CaretAffinity`).

The bar is drawn on the side of the next letter: to the right of the caret's place in left-to-right text, to the left of it in right-to-left text, so it never lies over the letter typed last (issue #1233).

### III.6 — Selection across BiDi seams

Already handled by `selection_rects_geom` emitting one rect per `RunGeom` (Backlog #7 fix landed pre-beta.3). A selection that crosses a directional run boundary renders as two disjoint rects, not one box that over-covers the gap. `[DONE]`

---

## IV. Cross-Container Selection

A "container" is any sub-tree of the document that can host paragraphs: the body, a cell, a footer (Phase 6b), a footnote band (Phase 8a). Selections that start in one container and end in another raise three problems: rect generation, logical range correctness, and edit-command semantics.

### IV.1 — Linear range across paragraphs (same container)

Anchor + caret may sit in different paragraphs within the same container. `cmp_doc_order(anchor, caret)` puts them in canonical order; `selection_rects_geom` emits rects for every line in the bracketed paragraphs. `[DONE]`

While something is selected no caret blinks (Google Docs and Word for the web draw none); it is back where the selection is left. `[DONE]` (`caret-extent.spec.ts`)

### IV.2 — Selection that includes a whole table

When the selection range strictly brackets a table (start.path precedes `[Block(t_idx)]`, end.path follows it, AND end.path is not a descendant of the table), the entire table renders as **filled cells** — every line inside every cell gets a `hit_left .. hit_left + hit_width` rect instead of a per-text-span clip. `[DONE]` (commit `b4f6823`).

**Single big rect vs filled cells** — current implementation emits filled cells. The alternative (one solid rect covering the table's outer bbox) over-covers the inter-cell gutters and looks ugly with non-rectangular tables (rowspan/colspan). Filled cells is the chosen target.

### IV.3 — Selection that ends INSIDE a table

E.g., anchor in body paragraph 0, caret in cell(1, 2). **The selection snaps to WHOLE ROWS** of every table it enters from outside — Word for the web (issue #615, 2026-12-23: `Before` + a 3 x 3 table, Shift+click in b2 highlights rows 1-2 entirely, a3 and b3 included); clean-room memo §6. The engine stores the snapped range (`Engine::store_selection` → `DocumentTree::snap_range_to_rows`, the ONE normalisation behind `SET_SELECTION`, `EXTEND_SELECTION[_TO_POINT]`, Shift+arrows, `SELECT_UNITS_IN_PAGE`, Tab, `SELECT_CELL_AT` and the re-clamp after an edit), so `SELECTION_CHANGED.range`, the overlay, the clipboard and every command see it; an end inside a table the other end is not in moves to its row's start (the range's start) or end (the range's end), at any nesting depth. Both ends inside ONE table (different cells) stay a `TABLE_CELLS` selection (IV.4), never snapped. The ends the user placed are kept for the next extension (`Engine::extension_ends`), so Shift+Left / Shift+click shrink the selection again instead of snapping back. Every line the range covers whole inside a table it enters or brackets renders as a filled cell (`hit_left .. hit_left + hit_width`, empty cells included). `[DONE]`

### IV.4 — Cell-rectangular selection (drag inside a table)

A drag whose start AND end both fall inside the same table renders as a **rectangular block of cells** (`SelectionKind::TableCells`), not a linear text range. The selection covers every cell whose row ∈ [from_row, to_row] AND col ∈ [from_col, to_col]. `[DONE]` (Phase 5 PR 4.4).

A selected cell is highlighted whole, from border to border on every page it stands on, so an empty one shows that it is selected and no white is left between two (issue #1130, `CellBoxes`; the box a click resolves by). `[DONE]`

**Linear vs cell selection switchover** — currently determined by `derive_selection_kind` on every selection mutation. The kind is sticky once set; a drag that starts cell-rectangular stays cell-rectangular even if the cursor briefly exits the table. `[DONE]`

### IV.5 — Selection across page boundaries

Pages are paginated layout fragments, not document containers. A selection from page 1 to page 3 is logically a linear range that happens to render rects on each intervening page's overlay. The per-page `PageSelectionOverlay` filters by Y range. `[DONE]` (Phase 6c).

### IV.6 — Selection across containers (body ↔ footer ↔ footnote)

`[TODO]` — Currently illegal: anchor in body, caret in footer is not addressable via the linear `BlockPath` model. The target rule is to permit it (BlockPath augmented with a container tag), but defer rendering and edit semantics to a follow-up sprint. Word handles this with "discontinuous" selections (Ctrl+drag). Out of scope until the body↔footer cross-container case has a concrete user request.

### IV.7 — Shift+Click

Sets caret to the click position WITHOUT resetting anchor. `[TODO]` — currently every click resets anchor. Fix in `pointer.ts::onPointerDown` by checking `e.shiftKey` and routing to `EXTEND_SELECTION` instead of `SET_SELECTION`.

### IV.8 — Shift+ArrowDown / Shift+ArrowUp across paragraphs and tables

Already supported via the existing `extend: e.shiftKey` pass-through plus the spatial scan and boundary escape. `[DONE]`

### IV.9 — Shift+End / Shift+Home

`[DONE]` — Shift+End extends to the end of the caret's line: on a wrapped line THROUGH its trailing space to the wrap point, the caret drawn at the end of that line (`LineHint::Preceding`); Shift+Home from there extends to the line's start (issue #738; the collapsed End stops before the space, I.2). Ctrl+Shift+Up / Ctrl+Shift+Down extend paragraph-wise (issue #739).

### IV.9a — One picture, shape or chart of the line, alone

`[DONE]` — A selection that comes to cover exactly one object of the line is that object selected, as after a click: its handles, its tab, every key and command of a picture (issue #1388). Shift and an arrow make it, a drag, Undo. The next Shift+arrow goes on from there as in text, and back to it. A letter typed then goes behind the object, which stays; Escape changes nothing (in a header, a note or a text box it leaves the object first and that part with the next press). A formula marked alone brings its tab the same way. Measured in Word for the web on 25 December 2026, but for the formula and the parts beside the body.

An object that stands in no line, a floating picture or a text box, is stepped over by the arrows. Ctrl+Alt+5, Word's documented key, selects the object nearest to the caret in the text being edited: the next one behind it, else the last one in front (issue #1453). From there Tab and Shift+Tab go on, the arrows move it, Escape goes back to the text. `[DONE]`

### IV.10 — Deleting / replacing a cross-container range

A range whose ends sit in different containers of one story (body text into a table, a cell into the body, a Tab-selected cell whose content starts / ends with / is a nested table) is deleted over EVERY paragraph it reaches — the paragraphs `range_targets` resolves for formatting (#509) — by one routine, `DocumentTree::delete_range_at` (`crates/engine/src/range_delete.rs`, issues #561 / #615). Pinned from the clean-room memo and the Word for the web oracle (#615, 2026-12-23: `Before` + a 3 x 3 table, caret at the start of `Before`, Shift+click in b2):

1. **The range snaps to whole rows** of every table it enters from outside (IV.3; `delete_range_at` snaps again, so an explicit range acts the same).
2. **Delete and a replace clear, Backspace / Cut remove** (`RowDelete`, chosen by `Engine::row_delete_for_key` — Cut is sent as Backspace): Delete leaves the entered rows in place with every cell cleared to one empty paragraph (its end-of-cell mark; `DocumentTree::clear_cell_rect`) — rows 1-2 empty, row 3 untouched, caret in a1; Backspace and Cut remove those rows — only row 3 left — and a table left with no rows goes. Typing, pasting, Enter and an IME commit over such a range clear the rows and keep them, as Delete does (issue #756; Word for the web, 2026-12-24, measured for typing: from the start of `Before` the `X` stands in the first cell, from `Bef|ore` it follows `Bef`; one Ctrl+Z brings the text, the rows and the selection back). Every replace starts from ONE place, `Engine::replace_base`. A table the range brackets (text on both sides) is removed by either key and by a replace; so is one Select All runs past because it ends the story (#637).
3. **A body paragraph covered whole goes with its mark**: a range starting at the very start of the paragraph before the table it enters removes that paragraph (Word: `Before` disappears), unless its mark ends a section or nothing would be left to hold the caret (the table went whole and no paragraph follows). Started mid-paragraph, the head stays.
4. **Deletion never crosses a cell boundary** (memo §7). Paragraphs merge only inside one container; a body paragraph is never merged into a cell (nor a cell's into the body, nor one cell's into another's).
5. **Inside one table** (a Tab-selected cell's content, an explicit range across its cells) the #561 rules hold: a cell the range reaches stays and loses the covered text, a cell covered whole keeps one empty paragraph, a row / table covered whole is removed; a table that IS the whole range is replaced by an empty paragraph (minted, issue #560).
6. **Typing over / pasting over** such a range = the clear of item 2, then the insert where the range's start landed (`delete_range_at` returns it): behind the head that stayed, else in the first cleared cell.
7. **A `TABLE_CELLS` rectangle** clears exactly its cells (Word's Delete over a cell selection): `DocumentTree::clear_cell_rect`; the typed text goes into its first cell. A whole ROW selected is cleared by Backspace too (row C8: Google Docs does the same, Word deletes the row — owner decision, 2026-12-23: ours stays). The rectangle is grid columns: a cell whose span reaches into it is in it, a merged cell once (#810).
   - **Every cell of the table selected** (row C9, issue #757; Word for the web and Google Docs): **Backspace deletes the TABLE**, at any nesting depth and in any story (`Engine::whole_table_selected` → `DocumentTree::delete_whole_table`); Delete still clears every cell, and typing / pasting / Enter clears them and fills the first. The caret goes to the start of the paragraph after the table; with none there, to the first cell of a table that follows, else the end of the paragraph before; where neither can hold it (nothing is left, or a table precedes) an empty paragraph takes the table's place. **Cut** is the copy, then a Backspace, so it removes the table, and a paste brings it back (V.1, V.2; #617). A one-cell table has no cell rectangle: both keys clear its text.
8. **Review mode**: Backspace / Cut keep the #365 rule — every row a range entering a table touches is marked deleted (`try_tracked_delete_range`); Delete and a replace (#756; `try_tracked_delete_range_rows` with `RowDelete::Clear`, the typed text going in at the range's start) mark the CONTENTS of those rows' cells deleted and leaves the rows unmarked, so accepting it clears the cells like the untracked edit. A cell RECTANGLE is its cells for every key, as with review mode off: the text of exactly those cells is marked, no row (issue #618, `tracked_delete_cell_rect`) — except Backspace over a table selected whole, which marks every row deleted, a one-row table's too (`tracked_delete_whole_table`, issue #757; a table the reviewer inserted goes at once). All of it holds in a header, footer, note or text box too (issue #368). What is struck already stays as it is: a key over it moves the caret and makes no undo step, and so do the table tools over rows that are struck (issue #1446). (The start paragraph's mark is not recorded as deleted before a table yet: accepting leaves an empty paragraph where the untracked delete removes it — #755.)

9. **A floating picture or text box whose anchor lies between the selected letters stays** (issue #1105; Word for the web, 2026-12-24): the letters go, for Delete, Backspace, Cut, typing and a paste over them, also when the selection runs from inside one paragraph into the next. It goes with its whole paragraph, from the start to the mark (a triple click, Ctrl+A, a paragraph in the middle of the selection), and when it is selected itself. A copy of such a selection holds the letters alone, so a cut word pasted back does not bring a second picture. Word keeps the two paragraphs of such a selection apart; ours joins them, as without a picture.

10. **Whole paragraphs selected as such go with the mark of the last one** (issue #1195; Word for the web and Google Docs, 2026-12-24): after a triple-click, or a drag by paragraphs behind it, Delete, Backspace and Cut leave no empty line, and Undo brings the paragraph back selected. Typing, a paste, Enter and an IME commit over it keep the mark. The same text selected by the keys (Home, Shift+End) leaves its empty line, as in Google Docs; Word takes the paragraph there too. The last paragraph of a document, cell, header, note or text box has nothing to go into and stays, empty; so does (not measured) one whose mark ends a section or a content control. Right above a table the paragraph goes too (IV.11, item 2). Review mode records the mark. What a Cut took is what its paste brings back, a paragraph with its look; a Copy stays the text (not measured).

`[DONE]` (issues #561, #615, #618, #756, #757, #1105, #1195).

### IV.11 — A collapsed Delete / Backspace at a table's edge

Epic #555 row 28, Word for the web (2026-12-23), one planner for the body and every story (`Engine::collapsed_delete_plan`):

1. **Delete at the end of a non-empty paragraph right before a table** deletes NOTHING and moves the caret to the start of the table's first cell (`DocumentTree::next_table_first_paragraph`) — no edit, no undo step: `Y` + Delete + type `D` leaves `Y` and turns the first cell `c1` into `Dc1`. In review mode, and before a section break, the same.
2. **Delete in an EMPTY paragraph right above a table** removes that paragraph and puts the caret at the END of the paragraph above it (issue #756, Word for the web, 2026-12-24: typing `Q` next continues that paragraph). With no paragraph above it — the table then starts its story or cell, or follows another table — the caret goes to the start of the table's first cell. One rule for the body and every story (`DocumentTree::remove_empty_paragraph_above_table`). In review mode the paragraph's mark is recorded as deleted (accepting it removes the paragraph; the reviewer's own new paragraph goes at once), the caret as above. A paragraph that ends a section stays, and one already recorded as deleted has nothing left to record: the caret then only moves into the table, as 1.
3. **Backspace at the start of the paragraph right after a table**, and any collapsed Delete / Backspace at a cell's edge, deletes nothing and leaves the caret (memo §7). `[DONE]`

### IV.12 — Table tools (styles, properties, distribute, sort)

**Insert > Table** (issue #1049) opens a grid of 10 columns x 8 rows. The squares up to the pointer (or the arrow keys, mirrored in a right-to-left interface) are marked and named, columns first: "7 × 4 table". A click, Enter or letting go of a drag inserts that size at the caret. "Insert Table..." below takes two numbers, up to 63 columns.

Issue #864, after Word for the web (measured 2026-12-24; what it does not have is Word desktop's). Every command is one undo step, and none when it changes nothing. They act on the innermost table the selection is in.

1. **Table style.** The gallery changes `<w:tblStyle>` only: the style options and what a cell sets itself stay. "Clear" removes the style. A table that states no options has Header Row and First Column on, no bands. "Table Color" keeps the pattern of the current style and changes its accent.
2. **Table Properties** shows the value the selected rows / columns / cells share; a value they do not share is an empty box. OK changes only what was edited. Boxes take points, `cm`, `mm` and `in`. Issue #919, as in Word's Table Options and Cell Options: "Default cell margins" are the table's (`<w:tblCellMar>`, only the sides that were edited), the cells below follow them while "Same margins as the whole table" is ticked; without it the selected cells get four of their own (`<w:tcMar>`). Left and Right are the sides on the page: the file's `left` is the side a row begins on, the right one of a right-to-left table (measured for borders, not for margins).
3. **Distribute Columns / Rows** evens out the selected columns / rows, the whole table when only one is selected; together they stay as wide (columns), and a row is never lower than its fullest cell needs.
4. **AutoFit** Contents clears every preferred width, Window makes the table 100 % of the text width, Fixed keeps the columns as they are.
5. **Repeat Header Rows** makes the rows from the first down to the selected one repeat on every page; again: none.
6. **Sort** orders rows by up to three columns as text, number or date; equal rows keep their order; repeating header rows, and the first row when it is said to be a heading, stay. A table with cells merged across rows is refused with a message. Order of text: `engine/src/table_sort.rs`. **Sort on the Home tab (issue #921)** does the same to the selected paragraphs, by all their text or by a field between two tabs, commas or other characters, and to the rows of the table when the caret or a cell selection is in one (several paragraphs selected inside ONE cell are sorted there). One undo step, the sorted paragraphs stay selected, list numbers are counted anew. A table, a section break or a field over several paragraphs among them is refused in words; while Track Changes is on sorted rows are recorded (point 9) and the sort of paragraphs is closed, for their new order cannot be recorded yet (#1264).
7. **Cell Properties** shows the lines the cell draws, its own or its table style's. Switched off is off, whatever the style says. Over several cells only what was touched is applied, all of it one undo step (issue #1023). The line between two cells also belongs to the other one (#954). `[DONE]`
8. **The caret stays where the work is (issue #1104; deletions: Word for the web and Google Docs, 2026-12-24).** A deleted table: the start of the text behind it (both), else the end of the text in front, never in another section (one that held only the table keeps an empty paragraph). A deleted column: the first row's cell of the column that took its place, else of the last one (both). A deleted row: the row that moved up, in the caret's column (Word: its first cell; Google Docs: the end of the row above); the last row: the end of the row above (Google Docs; Word puts an empty paragraph under the table, which nobody asked for). The view never moves. Merged cells: the start of the merged cell. A new row or column, on whichever side: its cell in the caret's column or row (Word desktop selects the new row; not measured in Word for the web). The same in a header, a footer, a note, a text box and for a table inside a cell; Undo brings the caret back. `[DONE]`
9. **In review mode** (issues #660, #1095; not measured in Word) every tool of this section is recorded: how the table, its rows, cells and column widths are set as ONE change with the table as it was, a sort as rows deleted and inserted, as few as possible. Inserting or deleting columns, merging and splitting cells are closed and say why (#488). `[DONE]`
10. **Split Cells… (issue #1355; after Word's dialog, its details not measured yet)** splits the cell of the caret, a merged one too, or every selected cell into the columns and rows typed; "Merge cells before split" (on for several cells) joins them first. It starts with 2 columns and 1 row; for a merged cell with what it covers, so that Enter takes the merge back; for several cells with twice their columns. Columns share the width evenly; the cells above, below and beside look as before. A cell over several rows can be split into a divisor of these; the dialog says which numbers there are. The text stays in the first part, the caret in its text; where cells were joined first it stands at the start of theirs, as after Merge Cells. One undo step. Refused where a cell that would change with it (one across a new line, one beside a new row) lies in locked content. Not in review mode: Word does not record it either.
11. **With the mouse (issue #1175; both kinds of lines measured in Word for the web, 2026-12-24).** Over the line between two columns, or under a row, the pointer is a double arrow; a drag shows where the line goes and letting go moves it: one undo step, Escape gives it up. A line between two columns gives one what it takes from the other, the last one makes the table wider, the line under a row makes it higher, never lower than its text. A press on a line that does not move is a press in the text; along the line it marks text. A press just above a column takes the column, one in front of a row (right of it in a right-to-left table) the row, the square at the table's first corner all of it; a drag goes on over more, onto the next page too. The same at every zoom, in a table inside a cell, in a header, a footer and a note. The lines of a heading row that is shown again on the next page move the real one; the line of a row that a page cuts is the one under its last part (#1357, not measured). Recorded in review mode; where the document may not be changed the lines stay, picking works. Not measured: a table that fits its contents keeps doing so, so its column stops at its longest word. What is left: #1358. `[DONE]`

---

## V. Clipboard Operations

Three flavours: plain text, rich text (HTML), and the engine's own internal format. Web clipboard exposes `text/plain` and `text/html` types; `text/rtf` is supported on macOS Safari only.

### V.1 — Copy

Output formats:
1. **`text/plain`** — UTF-8 plain text. Paragraphs joined with `\n`. Table cells joined with `\t` within a row, rows joined with `\n`. `[DONE]` — for the whole document (`DocumentTree::to_plain_text`) and, since issue #561, for any selection (`DocumentTree::targets_plain_text` over the paragraphs `range_targets` / `cell_rect_targets` reach: body ↔ cell, nested tables, a `TABLE_CELLS` rectangle by its rows; inside a crossed cell its own line breaks and tabs become spaces so one row stays one line). 
   **The rich flavours cover the same paragraphs (issue #617, `[DONE]`)**: `text/html` and the `.docx` fragment are written from `DocumentTree::slice_targets` over the very targets the plain text reads. A selection inside one cell (Tab, a quadruple click) is that cell's content, a nested table included; a table the selection enters or brackets is a table of the whole rows it covers, every column kept; a `TABLE_CELLS` rectangle — or the whole table — is a table of its rows x columns with their widths. A merged cell counts once; a merge the selection cuts spans the rows that are left. The table keeps its style, look, borders, width, alignment, direction, row heights and header rows (`crates/engine/src/html_table.rs`); other applications read each cell's painted borders and shading as CSS.
2. **`text/html`** — A minimal `<div>` containing `<p>`, `<table><tr><td>`, `<strong>`, `<em>`, `<u>`, `<a>` elements that round-trip into the engine on paste. Out-of-scope tags (script, style, headers/footers) stripped. `[PARTIAL]` — engine emits plain `<p>` runs; bold/italic/underline preserved; tables emitted but cell attributes not yet round-tripped.

**Cut** = Copy + `DELETE_RANGE`. `[DONE]`

### V.2 — Paste

The flavours are read from the `paste` event's own `clipboardData` (every flavour, the raw HTML included — the async clipboard API's sanitizer drops Word's `<style>` list definitions), else from `navigator.clipboard.read()`. Which one is inserted is ONE decision, `ts/src/input/paste-plan.ts` (`planPaste`):

1. **A picture alone** — `image/png` / `image/jpeg` / `image/gif` / `image/webp` and nothing else that is content (no text in the plain or HTML flavour, no `<img src="data:…">` carrying its bytes): a screenshot, a browser's "Copy image" (which also writes `<img src="https://…">`), a lone picture from Word. Inserted at the caret through `INSERT_IMAGE` (natural size, shrunk to the room between the margins — `PICTURE_FIT`, #1198), replacing a non-empty selection in one undo step (issue #613), a selected picture too (#789). A new picture IS selected, so the next one takes its place, pasted or by Insert > Image, unless a key or a click has left it first (#965: measured in Word for the web with Insert > Pictures twice in a row). Over a shape, a chart, a text box or a picture that floats only a paste does that; Insert > Image goes behind them. A picture over the clipboard budget (16 MiB) or in another format is refused before it is read, and said (V.2a). `[DONE]`
2. `text/html` from a known-good source (Word, Word for the web, Google Docs, this app's own copy). Parsed by the HTML paste path (`PASTE_HTML`). `[PARTIAL]` — handles `<p>`, `<table>`, lists (`<ul>` / `<ol>`, and Word's `mso-list` paragraphs with the `@list` level kinds of its style sheet, the `supportLists` marker text dropped — #749), headings, links, basic spans (CSS colours with alpha — `transparent` / alpha 0 paints nothing; font sizes in `pt` / `px` / … read as points; Word for the web's `*_MSFontService` / `*_EmbeddedFont` font aliases read as their base family — #781); text copied here in a character style is in that style again when this document has it, or Word defines it, and keeps its look as direct formatting otherwise (#801); ignores CSS classes.
3. `text/plain` — raw UTF-8; inserted as a single text run at the caret. `[DONE]`
4. **`text/rtf`**, drag-dropped files — out of scope at the spec tier. `[TODO]`

### V.2a — Pictures a paste leaves behind

`[INVARIANT]` (Honest UX, issue #616) — a paste never drops a picture in silence. The reply to `PASTE_HTML` counts the pictures that did not come across per reason (`SELECTION_CHANGED.pictures_not_pasted`): over the clipboard budget, an unsupported format (EMF / WMF / TIFF / BMP / SVG), only a web address, only a linked file (`file:`, `cid:`, `blob:`, a relative path; a picture the copied document itself only links to, #225), no picture data. A picture the shell refuses itself (V.2 item 1) is reported the same way (`EngineClient.reportPasteNotes`). `@nge/core` `lastPasteNotes()` holds the last such report and `@nge/ui` `RecoveryBanner` shows it (`data-kind="paste-notes"`, one line per reason) until dismissed or the next one.

**Web pictures are not downloaded (decision, issue #614).** The editor is cross-origin isolated (`Cross-Origin-Embedder-Policy: require-corp`): a cross-origin picture whose server sends no CORS / CORP headers cannot be read at all, and a paste must not reach out to the network on the user's behalf (it would also reveal the user's address to whoever hosts the picture). COOP / COEP are never weakened for it. An `https:` picture is reported (`WEB_ADDRESS`); the user saves it and inserts it with Insert → Image. A browser's "Copy image" carries the picture's bytes as well and pastes as a picture (V.2 item 1).

**Paste-as-plain shortcut** — Ctrl+Shift+V forces the `text/plain` path even when `text/html` (or a picture) is present. `[DONE]`

**A pasted table's place** `[DONE]` (issue #617) — a paste that opens with a table at the START of a paragraph puts the table above that paragraph (Word), so a table cut and pasted back is where it was; right behind another table an empty paragraph keeps the two apart; inside a paragraph's text the paragraph splits around the table. The caret goes to the start of the paragraph behind it.

**Cells pasted over a table's cells** `[DONE]` (issue #833) — a fragment that is one table and nothing beside it, pasted with the selection inside a table (nested ones included), overwrites cells from the caret's cell, or the first selected one, to the right and down, one undo step. Rows and columns the table lacks are added at its edge, their other cells empty; added columns share the last column's width. A cell takes the copy's text, shading, borders, margins and vertical alignment and keeps its width. The table's merged cells stay: what lands in one follows each other there; merged cells of the copy are merged again where the table's own are not in the way. The caret goes behind the last pasted text. A fragment with text beside its table still nests in the one cell, and so does one past the table size limits. Review mode records text and rows, and refuses a paste that would add columns (#488).

### V.3 — Clipboard data sanitization

`[INVARIANT]` — Pasted HTML is parsed by the engine's HTML paste parser, NOT inserted into the live DOM. Never `innerHTML` paste data; the parser must whitelist tags, ignore inline JavaScript, and reject `<style>` blocks. (A `<style>` sheet is never applied: the parser only LOOKS UP Word's `@list lN:levelK { mso-level-number-format }` rules in it to tell a bulleted list level from a numbered one, #749.)

### V.4 — Cross-document copy/paste (round-trip)

Copying a styled selection from this editor and pasting it back into the SAME editor must round-trip without style loss. Bold + italic + a `<a>` hyperlink survive the HTML serialize → clipboard → HTML parse cycle. `[PARTIAL]` — Phase 5b sprint shipped the basic round-trip; sub-properties (cell borders, image sizing) lose fidelity.

### V.5 — Selection state after paste

Caret lands AFTER the pasted content. Selection collapses (anchor = caret). The pasted range remains undoable as a single `UNDO` step. `[DONE]`

---

## VI. Find and Replace; the Navigation Pane

Issue #845 (and the Headings half of #850), measured in Word for the web on 2026-12-24. `[DONE]` unless a line says otherwise.

### VI.1 — The pane

One pane at the start of the document, "Navigation", with three tabs (Headings | Find | Replace) over one search box, and a back arrow that closes it. `Ctrl+F` / `Cmd+F` opens Find, `Ctrl+H` Replace, and neither ever reaches the browser's own find. The box takes the focus and starts with the selected words (one paragraph, at most 255 characters); the last search stays when nothing is selected.

| Key | Does |
|---|---|
| typing in the box | selects the first match from where the selection is; the focus stays in the box |
| `Enter`, `F3`, down arrow button | next match, round to the first |
| `Shift+Enter`, `Shift+F3` (in the pane), up arrow button | previous match, round to the last |
| `Escape` | closes the pane; the match stays selected and the document has the focus |

`F3` works from the document too, with the pane closed as well (it opens on the last search). `Shift+F3` there is Word's Change Case (§IX).

Under the box: "Result 2 of 5", then one row per match with its line and the match in bold, the current one outlined; a row in a header, footer, note or text box says so. A click goes there. In the document every match is highlighted and the current one is the real selection; where the selection covers more, a whole field with two matches in it, the one meant is framed (issue #1040). After an edit, an undo or a replace the count, the rows and the highlights are those of the document as it is.

**Fast typing ends where slow typing does** `[INVARIANT]`: a step first sends the text that is still waiting, and only the newest text is searched for while a search is on its way.

### VI.2 — What matches

A match lies in one paragraph, across its formatting runs. Body first (a text box where its anchor stands, a table's cells row by row), then headers, footers, footnotes, endnotes; a header shown on many pages is one result.

| | By default | Option |
|---|---|---|
| Capitals | ignored (Unicode: `straße` = `STRASSE`) | Match case |
| Parts of words | found (`zcat` in `conzcat`) | Whole words only (the word rule of II) |
| Accents | count: `cafe` does not find `café`; composed = decomposed | |
| Kashida (U+0640) | ignored on both sides | |
| Harakat, tanween, shadda, superscript alef | ignored on both sides | Match Arabic harakat |
| `ا أ إ آ`, `ي ى`, `ة ه` | different letters | Treat … as the same |
| No-break and other spaces, curly quotes, hyphens | equal to the plain one | |

A line break inside a paragraph equals a space. A picture, a page break and a live field (a page number) are never inside a match; text deleted under Track Changes is not there, and neither is hidden text: a search never shows what the page does not (a match may span it: `AB`, hidden words, `CD` is found as `ABCD`). A match never holds half a letter (a letter without its marks, one letter of a lam-alef).

*Our decision where the two differ:* Word for the web lets harakat count and offers no Arabic option. Our users write Arabic, desktop Word has these options, and Google Docs ignores harakat too.

### VI.3 — Replacing

**Replace** replaces the current match, if one is selected, and goes to the next; one undo step each. **Replace All** is ONE undo step over the whole document, every story included; then "All done!" and "'zcat' was replaced with 'zdog' in 2 places.", and nothing is highlighted any more. Ctrl+Z in the pane right after either takes the replacement back and Ctrl+Y makes it again; once something is typed in a box, both keys are that box's own.

1. The new text takes the formatting of the first character it replaces. A link, a comment and a form field around the text stay.
2. With Match case off it follows the match: `zcat` → `zdog`, `ZCAT` → `ZDOG`, `Zcat` → `Zdog`.
3. The new text is never searched again (`a` → `aa` ends), and replacing a text with itself is no edit.
4. In review mode each replacement is recorded as a typed one is: a deletion and an insertion.
5. A read-only or comments-only document can be searched; the buttons are off and say why. In a protected form only the form's own controls are replaced in, and the pane says how many places stayed as before.
6. Arabic text that is all a paragraph holds after the replacement makes it right-to-left, as when it is typed there.
7. Hidden text is never replaced. Hidden words inside a match stay in the document, behind the new text.

A match in a text box inside a note or a table in a table is listed, highlighted and replaced by Replace All, but cannot be gone to: its row is off and says so, and next / previous pass over it. `[TODO]` #1252, #1100.

### VI.4 — Headings

The document's headings by the one outline rule (the TOC's), one step further in per level, the one the caret is under marked. A click puts the caret at the heading's start, shows it near the top of the view (§X.4) and gives the document the keyboard, so one types there at once; Enter or Space on a heading leave the keyboard in the list (#1291). The search box filters the list while this tab is open. Headings inside tables are not listed (Word).

---

## VII. Roadmap (consume in this order)

Each section is its own commit / sprint. Sections III and IV cross-cut — III should land first so cross-container selections in BiDi paragraphs are correct.

1. **Grapheme-cluster Left/Right** (I.1) — switch char-step to grapheme-step. Foundational; everything else assumes this.
2. **Home / End / Ctrl+Home / Ctrl+End / PageUp / PageDown** (I.2, III.4) — caret motion primitives.
3. **UAX #29 word boundaries** (II) — swap the inner classifier to `icu_segmenter::WordSegmenter`.
4. **BiDi-aware arrow mapping** (III.1, III.2, III.3) — track paragraph direction at the caret, swap ArrowLeft/Right semantics in RTL paragraphs.
5. **Caret rect orientation at BiDi seam** (III.5) — directional intent on `SelectionState`.
6. **Shift+Click and Ctrl+Backspace/Delete word** (II.2, IV.7) — minor wiring on existing engine commands.
7. **Quadruple-click block select** (I.3) — extension of triple-click.
8. **HTML clipboard fidelity** (V.1, V.2) — flesh out the engine's HTML serializer and parser.
9. **Discontinuous and cross-container selection** (IV.6) — only when a concrete user case appears.

---

## VIII. Invariants (never regress)

The bullet items tagged `[INVARIANT]` above, restated in one place:

1. **Pin at document boundary** — Left at offset 0 of the first paragraph never wraps. Right at the last paragraph's `text.len` never wraps.
2. **Page-boundary continuity** — Up/Down via the spatial scan must work across pagination breaks; tables that span pages must still be navigable cell-to-cell.
3. **Clipboard sanitization** — Pasted HTML is parsed, not `innerHTML`-injected. No code execution from paste.
4. **Engine owns selection** — The TS shell never holds caret state; every motion round-trips through the engine. UI is a passive renderer of `SelectionState`. (CLAUDE.md core invariant.)
5. **Anchor + caret + ideal_x are the complete navigational state** — no out-of-band "intended position" tracking in the TS shell or in scratch state.

---

## IX. Out of scope (deliberately)

Don't implement these without an explicit user request:

- **Smart quotes / autocorrect** during typing.
- **Track-changes redline view** during editing (the data model exists; the rendering / accept-reject UI does not).
- **Caret prediction / IME composition window styling** beyond the existing inline underline (Backlog #8).
- **Multi-caret editing** (Sublime / VS Code style).

Document them here so they aren't lost; pick them up when a user requests them.

---

## IX. Formatting tools and shortcuts (issues #847 / #848)

### IX.1 — The keys

`[DONE]` ONE table, `@nge/core` `formatShortcuts.ts`: the key handler asks it (`ts/src/input/edit-shortcuts.ts`), the toolbar's tooltips are written from it. "Source": **web** = Word for the web's published list, **Win** = the Windows list of the same page (the web list has nothing for that command), **Docs** = Google Docs.

| Key | Command | Source |
|---|---|---|
| Ctrl+B / I / U | bold / italic / underline | web |
| Ctrl+Shift+X (also Alt+Shift+5) | strikethrough | web (measured), macOS Word (Docs) |
| Ctrl+= / Ctrl+Shift+= | subscript / superscript | Win (until 2024, see below) / web (measured) |
| Ctrl+Shift+A / Ctrl+Shift+K | all caps / small caps | Win |
| Ctrl+] / Ctrl+[ | font size + / - 1 pt | web, Win |
| Ctrl+Shift+> / Ctrl+Shift+< | next / previous size of the size list | Win |
| Ctrl+D | Font dialog | Win |
| Shift+F3 | next letter case | Win |
| Ctrl+L / E / R / J | align left / centre / right / justify; again: back (see below) | web |
| Ctrl+Left Shift / Ctrl+Right Shift, alone, on release | left to right / right to left; only for a reader of, or a document with, right-to-left text (issue #1267) | Win |
| Ctrl+M / Ctrl+Shift+M | indent more / less (a list item: its level) | Win |
| Tab / Shift+Tab over whole paragraphs | the same (see below) | Win, Docs |
| Ctrl+1 / 2 / 5 | line spacing 1 / 2 / 1.5 | Win |
| Ctrl+. (also Ctrl+Shift+L) | bulleted list on / off | web (Win) |
| Ctrl+/ | numbered list on / off | web |
| Ctrl+Alt+0 (also Ctrl+Shift+N) | Normal | Docs (Win) |
| Ctrl+Alt+1 / 2 / 3 | Heading 1 / 2 / 3 | web |
| Ctrl+Space / Ctrl+Q | reset character / paragraph formatting | Win |
| Ctrl+Alt+C / Ctrl+Alt+V | copy / paste formatting | Win |
| Ctrl+Shift+Space | non-breaking space | Win |
| Ctrl+Shift+- (also Alt+Shift+-) | non-breaking hyphen | Win |
| Ctrl+Alt+- | optional hyphen | Win |
| Alt+= (no key on a Mac) | equation at the caret (issue #898) | web, Win |
| Ctrl+Shift+P | formatting marks on / off (#1261; Word: Ctrl+Shift+8) | Docs |
| Ctrl+Shift+Enter | in a table: cut above this row (Split Table, #1356); elsewhere a column break (#871) | Win; web not measured |
| Alt+Shift+Up / Down (no key on a Mac) | the selected paragraphs, or the rows of the table they are in, past what stands beside them (issue #1240) | Win; web not measured |
| Ctrl+Alt+M | a new comment on the selected words (#1280); where one is refused, the reason | web (its right-click menu, 2026-12-24) |
| Ctrl+Alt+F / Ctrl+Alt+D (Mac: Cmd+Option+F / E) | a footnote / an endnote at the caret, which goes into it (#1380); where one is refused, the reason | Win, macOS Word; not in the web list |

- A key is the Latin letter the layout has there, else the physical key (#971): Ctrl+Z is Undo on a German keyboard too, Ctrl+A is Select all on a French one, and every key works on an Arabic layout. An AltGr character is always typed (#678).
- **The browser's own action is prevented for every row** while the document has the focus, also when the command does nothing (a protected document) - Ctrl+L, Ctrl+D, Ctrl+R, Ctrl+J, Ctrl+E and Ctrl+1 / 2 / 5 are all browser shortcuts. A text box of the page keeps its keys.
- **The alignment keys toggle, the buttons do not** (Word for the web, read from its saved files, 2026-12-24). When every selected paragraph is aligned so already, the key takes it back: Ctrl+E on centred, Ctrl+J on justified and Ctrl+R on right-aligned text go to the paragraph's start side; Ctrl+L makes left-aligned text justified and justified text left-aligned. Ctrl+L / Ctrl+R are the sides of the PAGE, so a right-to-left paragraph is the mirror image: Ctrl+R is its start side. Measured in a right-to-left paragraph (2026-12-24): Ctrl+L goes to the left edge and back; the second Ctrl+E goes to the LEFT edge in Word for the web, stays centred in Google Docs, and goes back to the paragraph's own side here (#905). Ctrl+R itself is by analogy.
- **More ways to justify** (#1271). The Paragraph dialog has Distributed, Justify Low, Justify Medium and Justify High beside Justified. No alignment button is pressed for them, and Ctrl+J makes such a paragraph plainly justified (Word for the web, 2026-12-25).
- **Tab never takes the place of whole paragraphs** (#1109; Word for the web and Google Docs, 2026-12-24). Over a selection that reaches several paragraphs, or one whole one (a triple-click; Home, Shift+End), Tab and Shift+Tab move the paragraphs one indent step, the text and the selection stay. A PART of one paragraph gives way to a tab character; a list item changes its level, a cell goes to the next one.
- **Which of these keys Word for the web has** (measured 2026-12-24, #905): Ctrl+M, Ctrl+Shift+M, Ctrl+Q, Shift+F3 and Ctrl+Shift+> work there too; Ctrl+1 / 2 / 5 and Ctrl+Shift+Space do nothing. Its menu Home > "..." names three keys: Ctrl+Shift+X for strikethrough and Ctrl+Shift+= for superscript are ours too; **Ctrl+Shift+- for subscript is not**: that key types the non-breaking hyphen here, as in Word on a computer, and subscript has Ctrl+=. Not measured: Ctrl+=, Ctrl+R, Ctrl+D, Ctrl+Alt+C / V.
- **Ctrl+Shift+N opens a private window in Chrome** before the page sees the key (an installed app's window delivers it): Ctrl+Alt+0 is the key that always works, and the one the style menu shows.
- **Ctrl+Alt+D is the system's on Ubuntu** (it shows the desktop), and Cmd+Option+D on a Mac (the Dock): the page never sees either. On a Mac the endnote has E, as in Word there.
- **Zoom has no key of ours.** Word for the web leaves Ctrl+Plus / Ctrl+Minus / Ctrl+0 to the browser's own zoom; so do we (the zoom buttons and Fit width stay). Ctrl+= and Ctrl+Shift+= are the exception: Word's subscript and superscript. Word moved subscript to Ctrl+Shift+- in 2024 only to free Ctrl+= for a zoom it does not have on the web. A layout with `+` / `-` on other physical keys (German) keeps them for the browser too.
- Not bound here: Ctrl+F / H / K / P (find, replace, link, print), Ctrl+Shift+D (the Dev HUD).

### IX.2 — Clear All Formatting, Ctrl+Space, Ctrl+Q

`[DONE]`
- **Ctrl+Space**: the selected characters lose their formatting and character style. At a bare caret the text typed next is plain.
- **Ctrl+Q**: every paragraph the selection touches loses its direct paragraph formatting; its style and its characters stay.
- **The button**: both, and the paragraph goes back to Normal. **Which paragraphs**: Word keeps paragraph formatting in the paragraph MARK, so a paragraph is reset when the selection holds its mark or its whole text; a partly selected paragraph loses only the characters' formatting.
- **The button at a bare caret** (#905, Word for the web, measured 2026-12-24): the paragraph is reset, and of its characters only the WORD the caret touches; what is typed next is plain. Google Docs changes nothing on the page there. Hidden text beside the word stays hidden.
- Kept: links (without the blue underline), fields, comments, notes, pictures, bookmarks, the language, the highlight (Microsoft: "The Clear Formatting command will not remove highlighting"), the paragraph's direction (as in Google Docs; Word for the web turns the paragraph left to right), section breaks and drop-cap frames.

### IX.3 — Format Painter

`[DONE]`
- **What is copied**: the formatting of the selection's first character; with a whole paragraph selected (its mark or all its text), also that paragraph's style, properties and list. Both come from the same paragraph, the first one a reader sees selected: an empty line gives its own formatting, a paragraph whose end the selection only touches gives none. Hidden text is no source, and what is painted always shows. A bare caret copies its paragraph too, and of the characters what typing there would produce (Word for the web and Google Docs, measured 2026-12-24, #905); a selected word gives the characters alone.
- **What painting does**: the target ends up looking like the source, whatever style either is in; the target's links, fields, language and direction stay. When a paragraph was copied, every paragraph the target touches takes it.
- A plain click paints the word under it; between words only the paragraph, when one was copied. A drag paints the dragged range, a cell selection its cells.
- **The button**: a click arms one paint, a double click keeps the brush until Escape or the next click on the button. The pointer shows a brush while it is armed. The double click that enters a header does not use it up.
- Ctrl+Alt+C / Ctrl+Alt+V copy and paste the same formatting without the brush. A new document drops it.

### IX.4 — Change Case

`[DONE]` Word for the web has the key and a menu under Home > "..." (measured 2026-12-24); Google Docs has the menu and no key.
- **Shift+F3** goes lowercase → Capitalize Each Word → UPPERCASE → lowercase, over whole sentences too: Sentence case is no step of it (Word for the web; Windows takes it there). Text in none of the three becomes UPPERCASE. The "Aa" menu sets one of the five cases (Windows). A bare caret changes its word (Windows; Word for the web does nothing).
- Unicode's full mapping: `ß` → `SS`, a word-final sigma is `ς`, Turkish and Azerbaijani text (by its language) pairs `i` / `İ` and `ı` / `I`; formatting, links and comments keep their extents when a letter changes length, and the selection stays on the same letters. Scripts without case (Arabic) are never touched. A field's result and text recorded as deleted stay.

### IX.5 — Enter behind a heading (issue #294)

`[DONE]` Measured in Word for the web and in Google Docs (2026-12-24), which agree:
- Enter at the end of a paragraph whose style names the style of the next one (a heading, the title: Normal) begins the new paragraph in that style and takes NOTHING of the heading's own formatting along: no alignment, indent, spacing, border, shading or tab stop, no size, colour, weight, highlight or character style, and nothing that was armed for typing. The page or section behind a break at that place begins the same way.
- Two things are no look of the heading and stay: its direction (behind a right-to-left heading the text goes on from right to left), and the list the heading was put into itself (the new paragraph is its next item, as in Google Docs; Word drops the number). A list that only the heading's STYLE gives stays behind with the style.
- A paragraph whose style names no other one (body text, a list item, a quote) goes on as it was, formatting and all, and so do both halves of a split anywhere but at the end.

Every command of this section is one undo step (none when nothing changes), works on a range, a cell rectangle and in every story, is recorded in review mode, and is refused where the document's protection says so.

---

## X. File menu, printing, Go to page, symbols

### X.1 — New, Close, Open: unsaved changes (issue #399)

- File > New gives a blank document on the host's page (A4 or Letter). File > Close closes the document; the window then shows a blank one, there is no empty state. Neither can be undone: one Ctrl+Z does not bring the old document back. `[DONE]`
- With unsaved changes New, Close and Open ask **Save your changes?** with **Save**, **Don't save**, **Cancel**. Escape is Cancel. Without changes they do not ask. A document file dropped on the page is an Open. `[INVARIANT]`
- Save writes the `.docx` first and goes on only when it was written. A failed save says why in the box and stays; a save that had to repair the document stays too, so the repair notice can be read.
- After New or Close a reload does not offer the old document and the browser does not warn: the blank document is a new, clean session.
- Ctrl+N opens a browser window and stays the browser's.

### X.2 — Print (issue #849)

- File > Print and Ctrl+P (Cmd+P) open the browser's print dialog on a PDF of the WHOLE document as it was at that moment, as Word for the web does. The web page itself is never printed. `[INVARIANT]`
- The document stays editable meanwhile; what is typed after Ctrl+P is not in the print.
- A print that takes longer than a moment says "Preparing the document for printing…". A second Ctrl+P while one is under way does nothing.
- When the browser blocks the print window, one click opens it; when it shows no PDFs, the file is downloaded and a message says so. A failed print says why.

### X.3 — What an export left out (issue #190)

- A PDF (exported or printed) that lacks something the page shows says so in a notice, one line per kind ("1 picture could not be included …"), until it is dismissed or the next export replaces it. A complete export says nothing. `[INVARIANT]`

### X.4 — Page counter and Go to page (issue #850)

- The status bar names the page of the caret: "Page 3 of 12", or "Page 3 of 14+" while the rest of a long document is not laid out yet. Scrolling alone does not change it, also when that page is out of the window; in a header or footer it is the page whose header or footer is open. Measured in Word for the web, 2026-12-25. `[INVARIANT]`
- A click opens a small box with that number selected. Enter puts the caret on the first line of the page typed and shows it from its top; focus goes back to the document. Arabic and Persian digits are read too.
- Pages are counted from the start of the document, whatever number a section prints.
- What is no page number, or a page the document does not have, is refused in the box and moves nothing. `[INVARIANT]`
- **A jump to a place shows it near the top** (issue #1092): a link to a bookmark or heading, a cross-reference, a line of the table of contents, a heading in the navigation pane, a bookmark chosen in its dialog. The caret goes to the start of the place and its line stands 112 px under the upper edge of the view, going down and going up, so that one reads what comes behind it; the view moves there also when the place was in it already. Only where the document ends sooner does it stand lower. Measured in Word for the web, 2026-12-24 (110 to 115 px of 735); Google Docs has about 55 px. Typing, the arrow keys, Find and a click on a comment or a note scroll only as far as it takes to show the caret. `[INVARIANT]`

### X.4a — Insert > Page Numbers (issue #1050)

| Action | Rule |
|---|---|
| The six places | Header or footer, left / center / right of the PAPER, in a right-to-left document too. A line of its own at the top of the header (footer) |
| Which pages | The kind of page the caret stands on (first, even, other), in every section that shows that kind; a section linked to the one before is not given a second number |
| While a header or footer is being edited | Every page shows its own number, the page it was opened on too, and so does a PDF made meanwhile (issue #1106) `[INVARIANT]` |
| A field that says how | `\* roman`, `\* Ordinal` (in the language of the text) and `\# "000"` go before the section's format; what we cannot write keeps its stored number (issue #1123) |
| Saving | A header or footer nobody edited keeps the number stored in it: Word works it out when it opens the file (issue #1119) `[INVARIANT]` |
| In a footnote or an endnote | The number of the page the note stands on, of every page of a note that goes on; the count of pages and a date are live there too. F9 stores them, a save leaves an untouched note as the file has it (issue #1151; not measured in Word) `[INVARIANT]` |
| A number is there already | Another place or count replaces it, text beside it stays; the same choice again changes nothing. Word leaves an empty line behind, we do not `[INVARIANT]` |
| Include Page Count | "3 of 12"; "3 من 12" where the text reads from right to left. Unticked again the next time |
| Page Number Settings | The caret's section: the format, and "Continue from previous section" or "Start at" (0 to 32767) |
| Include chapter number | "2-14": the number of the first Heading 1 (to 9) on the page, else of the last one in front of it, the sign, then the page's own; in the text, the contents and the page references too, without F9. In front of the first heading, and under one without a number, the page's number stands alone (issue #1194; not measured in Word) |
| Remove Page Numbers | Out of EVERY header and footer, with the words that only go with a number ("Page", "صفحة", "of N", dashes, brackets). Word takes the footer's only |
| Keys | One undo step each; the next key goes on where the caret was, in a header being edited behind its new number |
| Review mode | A number put in is an insertion, one taken out a deletion with the words and the line that go with it; another place is the same change, and one's own number taken out again leaves none. A document without a header gets one, which a rejection leaves empty (issue #1054; not measured in Word). The settings are recorded with the section |

A file's page number without a stored result (Word for the web, docx.js and
python-docx write those) shows its number and is saved as it came. (issue #1051)

### X.4b — Different first page, different odd and even pages (issue #1118) `[DONE]`

Switched in an open header or footer, the page shows the header of its new kind at once, an empty one when it has none, with the caret in it. That is one step: one Ctrl+Z gives back the header, the switch and the caret, one Ctrl+Y brings them again.

Layout > Margins, Size, Orientation, Columns and the rest of the page setup work while a header or footer is open: for
the section of its page, and the header stays open (issue #1113, as in Word for the web). A document's first header
belongs to every section linked to it, whichever page it is typed on (issue #1220).

### X.5 — Insert > Symbol (issue #851)

- The symbols used last (one row, kept across sessions) come first, then the groups; the row does not change while the picker is open.
- A click, or Enter on the focused symbol, inserts it as if it had been typed: at the caret, in the caret's formatting, over a selection. The picker stays open. Escape closes it and typing goes on in the document.
- The search takes the start of any word of the name, a code point (`20C1`, `U+20C1`), the character itself, or the Arabic words of an honorific; Enter inserts the first match.
- Only characters the editor draws are offered. `[INVARIANT]`

---

## XI. Links

Reference: Word for the web, measured 2026-12-24 (issues #846 / #149).

### XI.1 — Making and changing one

- Ctrl/Cmd+K or Insert > Link opens the dialog **Link** with the address box focused: display text, then the tabs *Enter Link* and *Headings and Bookmarks*. Enter inserts, Escape closes; both give the keyboard back to the document.
- What it is about: the link the caret touches or the selection lies in; else the selected text (white space at its ends stays out); else a new link at the caret. A selection over several paragraphs, or one with a picture or hidden text in it, has no display text to edit. A link put in beside hidden text is never hidden itself. A selected picture gets the link itself.
- `example.com` is stored as `https://example.com`, `name@example.com` as `mailto:…`, `#Name` as a link to that bookmark, in the bookmark's own spelling. Another scheme than http, https, mailto, ftp or tel is refused with a message and the dialog stays open. A new link without a display text shows the address as it was typed.
- The text takes the document's `Hyperlink` style and keeps the rest of its formatting. The caret goes to the link's end. One undo step. In review mode the old text is marked deleted and the new link stands beside it as an insertion.
- A link to a heading puts a bookmark at the heading when it has none.

### XI.2 — Typing at its ends

`[INVARIANT]` Text typed at the start or the end of a link is **outside** it and does not look like one, also right after Insert; text typed inside is part of it. Word joins text typed at the END to the link. This difference is deliberate: Google Docs does what this editor always did.

### XI.2a — An address that is typed (issue #893)

- `https://…`, `www.…` and `name@example.com` become links while one types: at the space or Enter behind them, or at once with a sign that cannot go on with the address (a closing bracket, a quotation mark, a comma behind a mail address). `www.example.com` leads to `https://www.example.com`; `example.com` alone stays text. Measured in Word for the web, 2026-12-24 (#1092): the same, at the space or Enter only.
- The signs of the sentence around it (`( ) , ; : ! ? .` and quotation marks) stay outside the link. Measured, 2026-12-24.
- The first Ctrl+Z takes only the link; the text and the space stay. Measured, 2026-12-24.

### XI.3 — The card and following it

- A plain click on a link places the caret and shows a card under it: where it leads, what the document itself says about it (its ScreenTip), the full stored address, Copy, Edit, Remove. A character that reorders the text around it is spelled out in the address (`%E2%80%AE`), so one address cannot be drawn as another. Escape, typing or a click elsewhere hides it. Nothing is fetched for it, not even the page's title.
- Ctrl/Cmd+click follows the link. An address opens in a new tab (`noopener,noreferrer`), never in the editor's own. A place in the document takes the caret there and shows it near the top of the view (§X.4), also on a page that is not laid out yet. While the key is held the pointer over a link that can be followed is a hand.
- Alt+Enter follows the link the caret is in (issue #891: Google Docs' key; in Word for the web it does nothing, measured 2026-12-24). On a link that leads nowhere it shows the card, which says why; outside a link it does nothing.
- No tip comes up over a link, however long the pointer rests there: neither in Word for the web nor in Google Docs, not even the document's own (measured 2026-12-24, #1092). The card has it, and a screen reader hears it at the link. Over the number of a note there is one: the note's text (#133).
- An address from a file that no editor opens (`javascript:`, `file:`, a relative path) is shown in full and stays closed. The exported PDF makes no such address clickable either.
- Remove keeps the text and takes the link's look off.
- A picture, a shape or a chart with a link of its own is followed the same way (issue #894); its card stands at the frame while it is selected. Of a linked picture inside linked text the text's link counts.
- A cross-reference is followed the same way (issue #1035). Its card has no tools: what it says and where it leads is the field's.

---

## XII. References (issue #866)

The References menu inserts Word's own fields, so Word updates them too. Every
action is one undo step; an action that changes nothing leaves none.

| Action | Rule |
|---|---|
| Bookmark: name | Starts with a letter (any script), then letters, digits, `_`; at most 40 characters; names that start with `_` are hidden ones and listed on request |
| Bookmark: add | Over the selection, or a point at the caret; a name that exists moves here |
| Bookmark: edit around it | Typed at its start or inside it: part of it. Typed at its end: not. All its text deleted: gone |
| Bookmark: go to | Selects what it covers, in any story |
| Caption: subject | The selected picture, else the innermost table of the caret, else the caret's paragraph (an empty one becomes the caption). Suggested above a table, below everything else. Body only |
| Caption: label | Figure, Table, Equation, the document's own labels; in right-to-left text شكل, جدول, معادلة come first |
| Dialogs | A choice made before the engine has answered is kept; Enter pressed twice inserts once |
| Caption: number | Every `SEQ` of the document counts again with the insertion, and with F9 |
| Cross-reference | Over the selection, in any story: a numbered item, heading, bookmark, note or caption, by its text, number, page or "above" / "below". What is typed behind it is not part of it. F9 brings it up to date; a target that is gone shows Word's error text |
| Table of figures | At the caret, outside tables; one label, with or without "label and number"; F9 updates it after the numbers |
| Review mode | Captions, references and both kinds of table are recorded; a bookmark is no text change and is not |
