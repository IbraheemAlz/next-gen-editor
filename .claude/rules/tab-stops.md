---
description: Tab stops add up over the styles; each level says only its own.
paths:
  - "crates/engine/src/tab_stops*.rs"
  - "crates/format-docx/src/schema/ct_tabs.rs"
  - "crates/format-doc/src/props.rs"
  - "crates/engine-wasm/src/style_tabs_tests.rs"
  - "packages/ui/src/Ruler.tsx"
---

# Tab stops of a style and of a paragraph (issue #1073)

Where text stands at a stop is `render.md` "Tab stops have ONE model".

- **`<w:tabs>` ADDS (ECMA-376 §17.3.1.38).** Each level (document defaults,
  the `basedOn` chain, a table style's part, the paragraph) holds the stops it
  says itself, `TabKind::Clear` among them; `engine::tab_stops::over` is the one
  fold, called by `ParaProperties::merged_with`. A position the upper level names
  is the upper level's, whatever kind it gives it. The Header style's centre and
  right stop, a contents entry's dots come this way.
- `Paragraph::props.tab_stops` keeps the `Clear` entries: they still decide
  against the stops of a list level (`Paragraph::tab_stops_with`). Whoever
  SHOWS stops reads `tab_stops::shown`; layout drops them where it lowers.
- **A command says what the paragraph is to show** (`SetTabStops`, the ruler
  sends its whole list). `tab_stops::own_for` turns that into the paragraph's own
  list: what it had and still means, a stop the styles do not give, a `Clear` for
  one of theirs that goes. Asked for what it shows already, nothing changes and
  there is no undo step. "Edit style" says it of a style by the same rule
  (`ModifyStyle`'s `tab_stops`, #1375; the wire is `engine-wasm/src/tab_wire.rs`,
  the dialog's rows `tabStopForm.ts`).
- **The file says each stop where it was said.** `schema::ct_tabs::TabsReader`
  reads every `<w:tabs>` (body, styles, numbering levels, at most 64 stops);
  `writer::own_tab_stops` leaves out what the paragraph only inherits. A `.doc`
  says the same through `sprmPChgTabs` / `sprmPChgTabsPapx`: `props::level_stops`.
- A change of a style reaches notes and text boxes too
  (`DocumentTree::with_styles_applied`). A session saved before styles had stops
  gets them from its file (`complete_style_tab_stops`).
- **The ruler shows the text area the caret's line stands in (issue #1142):** the
  section's, the column, the inside of a cell, a note, a text box.
  `SelectionChanged.section.caret_area` says it (left edge and width in points,
  `text_area_at`); `Ruler.tsx` never works out a cell or a column itself. Its numbers count from
  where the lines begin (`rulerTicks.ts`): from the right edge in a right-to-left paragraph (#1313).
- Harness: `tools/roundtrip` step 323 (`style_tab_stops_docx`); e2e
  `style-tab-stops.spec.ts`, `ruler-area.spec.ts`. The rules are ECMA-376's; Word's print was not
  measured for them.
