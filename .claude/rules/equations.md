---
description: Equations that are typed and changed (issues #898 / #1027 / #899).
paths:
  - "crates/engine/src/{math*,formula_doc,html_math}*"
  - "crates/engine-wasm/src/formula*"
  - "crates/format-docx/src/parts/omml*"
  - "crates/layout/src/math/**"
  - "packages/ui/src/{Equation,equation}*"
  - "ts/e2e/{equation,formula}*"
---
# Equations

What a formula is in the model and in the file: `docx.md` "Formulas"; how it is set: `render.md` "Formulas".

- **A place in a formula is named by the way down to it** (`engine::math_edit::MathPos`: line, item, slot, item, …), never by a node number. `SelectionKind::Equation { anchor, caret }` holds two of them and the outer selection stays the formula's one character, so everything that asks about a selection (protection, review, stories, undo, the log) needs no rule of its own. `check_equation` settles both after every command: an undo that takes the formula away leaves a caret.
- **One edit is: read the bytes, change the tree, write the bytes** (`omml_write::open_formula` → `MathEditor` → `formula_from`). A node remembers the bytes it was read from; what was not touched is written as it came, with elements we do not know. A formula the reader could not hold whole refuses (`EquationReadOnly`): changing it would lose what is missing.
- **Typing is plain characters; a space, an operator or a closing bracket builds up** what stands in front of it (UnicodeMath, `math_build.rs`; names in `math_names.rs`). The build-up is an undo step of its own: the first Ctrl+Z gives the typed line back. A closing bracket nothing in the slot opened closes the one in front of the object: `(sin x)`. A typed space where the page sets one itself (beside `+`, `=`, behind a comma) goes, as in Word: `a + b` is `a+b`; one rule for both, `engine::math_class`. The examples of Word's help page are a test (`the_examples_of_word_s_help_are_typed`).
- **Keys.** Left / Right are visual in the text and in the formula; stepping over a formula goes INTO it, out at its ends. Shift past an edge takes the whole formula. Tab / Shift+Tab: next / previous slot. Enter: a row of the matrix, else out and a new paragraph; Shift+Enter: a line of the formula. Escape: `MOVE_CARET OutOfEquation`, sent also while an earlier arrow key is unanswered (`equationForKeys()` answers `undefined` then), or the letters behind a fast Escape land in the formula.
- **A double click arrives twice**: `SelectUnitsInPage` with the press, `SelectWordAt` once the button is up. Both ask `double_click_in_equation`; without it the second one takes the whole formula.
- An inserted equation is display when its paragraph holds nothing else and is no list item. Every other insert (picture, field, break) goes behind the formula the caret is in.
- **Size and colour (#1027): the span over the character speaks for the whole formula** (`SpanStyle::of_formula`), and only those two. While it is silent each part keeps its own (`MathFormula::in_look`). Never read a size from a run directly, and a colour only by `named_color`: "automatic" is a say like any colour, with none to paint. The other way round a formula says nothing about text: what is typed behind one goes on as the text in front of it (`Paragraph::typing_donor`), beside nothing but formulas as the paragraph mark.
- **A change Word recorded in ALL of a formula is one change over it** (`omml_change.rs`), saved as `<w:ins>` / `<w:del>` around it once its paragraph is edited. One in a part of it stays markup and is not listed (#899).
- The ribbon's structures and symbols are one list, `packages/ui/src/equations.json`: a new entry is a line of linear text there, no code.
- Tests: `math_edit_tests.rs` (every key without an engine), `formula_edit_tests.rs` (`session`: live and from the log), `omml_write_tests.rs`; e2e `equation-editing.spec.ts`, `equation-page.spec.ts`.
