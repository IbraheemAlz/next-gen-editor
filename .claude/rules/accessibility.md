---
paths:
  - "ts/src/a11y/**"
  - "crates/engine-wasm/src/a11y*"
  - "ts/e2e/a11y*"
---

# The accessibility mirror

- **A note or a text box in a cell or a header is patched alone (#216):** `A11yPatch::UpdateRegion { index, id }` names it by
  the id of its region, wherever it stands inside node `index`; the elements around it stay, and with them the reader's
  place. A new field of `A11yTable` / `A11yCell` / `A11yStory` is compared in `only_regions` (destructured whole). What
  else changed in a table goes as its rows (`A11yPatch::Rows`, #1071).

## Rules that stood in CLAUDE.md until 2026-12-24

- **The a11y mirror's list and heading semantics (issues #758 / #628).** `A11yParagraph` carries the facts, the shell builds the structure. `list` (`A11yListItem { num_id, level, marker }`, `engine-wasm/src/a11y_delta.rs` `a11y_list_item`: from `list_item` + `resolved_marker`; a list paragraph that shows no marker is none) becomes REAL nested lists (`<ul role="list">` > `<li role="listitem" aria-level>`: the marker as text, the `<p dir>`, the item's own text box / footnote regions, its nested list) — `ts/src/a11y/lists.ts` `planLists` (pure, unit-tested) decides who nests in whom, `tree.ts` `arrange` moves only what is out of place and keeps the `<li>`s. `aria-posinset` / `aria-setsize` are counted by the SHELL, and only for a numbered list an ordinary paragraph interrupts; never put a count in the bridge node (an Enter would re-send every item). `heading` (`engine::toc::HeadingLevels`, the memoized walk of `outline_heading_level` — the one resolution the TOC, the PDF outline and the HTML export use) becomes `role="heading"` + `aria-level`; a NUMBERED heading is a heading whose text starts with its number, not a list item. `diff_a11y` ignores marker text when it matches paragraphs and sends the new numbers as `A11yPatch::Relabel { index, markers }`, last in the delta with final indices: an Enter at the top of a 200-item list is 1.8 KB, not 56 KB; one keystroke in it is one ~280-byte `Update`. The changed region grows or shrinks at the ONE place that needs the fewest `Update`s (`split_point`), so an Enter above a table does not re-send the paragraphs in between, and what only stands on another block number afterwards (a table, a text box) gets one `A11yPatch::Shift`, first in the delta (#829). A new `A11yParagraph` field must be compared in `same_but_marker` (destructured whole). A list item's paragraph is no direct child of `.a11y-mirror`: e2e specs find it with `.a11y-mirror p`. Specs: `a11y_semantics_tests.rs`, `lists.test.ts`, `ts/e2e/a11y-lists-headings.spec.ts` (Chrome's computed tree through CDP).
