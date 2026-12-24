---
description: Lists, numerals, dates — one place for each rule, Word's rule.
paths:
  - "crates/engine/src/{numbering,list_*,html_list*,counter_*,date_*,control_date,fields}*"
  - "crates/{layout/src/marker,engine-wasm/src/list_marker}*"
  - "crates/format-docx/src/{parts/numbering,writer_numbering}.rs"
  - "packages/ui/src/{controlCalendar,ContentControlDate,FieldButtons}*"
---
# Lists, numerals, dates

- **A list number is the first thing ON the item's first line (#885).** `layout::marker` is the one model: placed by
  `<w:lvlJc>`, followed by what `<w:suff>` says; its tab is a tab like any other (`tabs.rs`, rule 8), the hanging
  indent one of its stops. The text's line builder shapes it; no byte of the paragraph is in it. Everything that lays a
  paragraph out takes it through engine-wasm `list_marker`, which the layout key hashes too.
- **It looks like the paragraph MARK, never like the text (#886);** the level's own `<w:rPr>` wins:
  `StyleCascade::marker_style`. A hidden mark or level hides it, the item still counts (`HiddenText::marker`, #916).
- **Ask `NumberingDefinitions::level_of(p)` for an item's level (#887):** it follows a `<w:numStyleLink>`. Only the
  levels come from there: the COUNT belongs to the definition the item's own num names, an edit goes into that num.
- **`counter_format::spell(format, n, language)` spells every counter (#889):** lists, pages, notes, captions. A script
  or a series is a table (`counter_sets`), words are rules (`number_words.txt`: CLDR's, cut). Past the largest number
  Word writes in a format, and for a token nobody knows, it is decimal.
- **HTML counts by element, a document by list (#888):** `html_list_read` makes the outermost `<ol>` / `<ul>` a list,
  the ones inside it its levels, and restarts the list wherever its count would differ from the page's. The marker is
  the merged CSS's, or what the page draws in its place (`li:before`, `html_css::DRAWN_MARKER`: Google Docs' pages).
- A new property of a level goes into: the reader, `writer_numbering::level_xml`, the layout key, `bounds_repair`.
  roundtrip 260-262 hold `numbering.xml` to "changes only where it must".
- **A day is KEPT Gregorian; `DateCalendar::date` alone says which day of another calendar it is (#827).** `\h` is the
  calculated calendar with the 15th year leap (the standard's own examples), `\u` Microsoft's published table
  1318-1500 AH and never arithmetic, `\s` India's. Never use `Intl`'s Hijri dates: they are a day off in some years.
  The shell's table is written by `NGE_UPDATE_UMM_AL_QURA=1 cargo test -p engine umm_al_qura`.
- **`render_date_time_picture` writes every date,** a field's and a date control's. `None` (a calendar, era or name we
  do not know) keeps the stored result; never write half a date or a day of the wrong calendar. Digits are ASCII.
- Names come in the language of the RESULT's run (`field_language`): `date_language.rs`, `date_names.txt` (CLDR). A
  field made or changed in right-to-left text gets `<w:rtl/>` on its code (`with_field_code_spelled`).
- A right-to-left paragraph is offered a Gregorian and a Hijri date (`FieldButtons`), any other the one date.
- Browser: `list-number-look`, `list-numbering-word`, `paste-web-lists`, `arabic-dates`, `field-update`.
