---
description: Lists, numerals, dates — one place for each rule, Word's rule.
paths:
  - "crates/engine/src/{numbering,list_*,html_list*,counter_*,date_*,control_date,fields}*"
  - "crates/{layout/src/marker,engine-wasm/src/list_marker}*"
  - "crates/{engine,engine-wasm}/src/check_items*"
  - "crates/format-docx/src/{parts/numbering,writer_numbering}.rs"
  - "packages/ui/src/{controlCalendar,ContentControlDate,FieldButtons}*"
  - "crates/engine/src/numbering*"
  - "crates/engine/src/list*"
  - "crates/engine/src/heading_numbers*"
  - "packages/ui/src/{HeadingNumbers,headingNumbers,listFormats}*"
  - "crates/engine/src/counter*"
  - "ts/src/engine/render-clock*"
  - "packages/ui/src/List*"
  - "ts/e2e/list-*"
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
- **A copied list keeps its levels (#1063): `html_list_level`, both ways.** Format, text around the number, start, bullet
  and its face. Word says them in its sheet (`@list l0:level1`): a list the paste adds gets all nine at once, so a
  number may quote a level no item is on. Word for the web and our own copies say them on the element
  (`data-leveltext`, `data-font`): a level gets its look with its first item. A list of the document keeps its own
  (`NumberingDefinitions::set_level` never touches a definition another list shares).
- **What a list looks like is chosen in ONE place, `engine/src/list_format.rs` (#1221, #1223).** A bare caret changes the
  whole list, a selection its items alone: they leave into a list of their own (Word for the web, measured 2026-12-24).
  A whole list goes to a fresh num over the SAME definition, the changed levels its own: other lists and the count
  stay. Only bullets that become numbers leave a definition they share: the lists made here share one, and the first
  number would go on from another list's. What the menus offer is `packages/ui/src/listFormats.ts`; every sign is drawn by a face
  the editor ships (`ts/src/list-formats.test.ts`), `١.` is the file's `w:format="١, ٢, ٣, ..."` (`ARABIC_DIGITS`).
- **Below the first level of a list its button changes that level (#1478, `list_button_changes_list`),** as if `1.` or `•`
  were chosen from the menu beside it, with the same reach: one level out is then the item above again, not the start of
  another list (Word for the web writes ONE list; measured with a bare caret, a selection is the menu's rule). It still
  makes or joins a list (#689) on the first level, with text among the paragraphs, on the levels of styles, and behind an
  item of another list of that kind. The key and `ToggleList` both ask `Engine::list_button_below`.
- **In an Arabic line the Numbering button begins with `١.`, with `أ.` below it (the owner's choice, 2026-12-25; Word for
  the web writes `1.` there).** `DocumentTree::button_marker` is what the button puts in front of its paragraphs, and the
  first with text decides: it runs from the right, and neither its letters nor its language are another's (Hebrew,
  Persian: `counts_in_arabic`). A list just made goes with its line: the first Arabic letter on an empty page turns the
  line (#731) and in the same step its number (`with_button_lists_turned`, behind `try_change_settings`, the one place
  where a line turns), as long as all its items turned and its levels are still the button's. A format somebody chose
  stays, and so does the list an item joins.
- **The number of a heading is its style's (#1224, `engine/src/heading_numbers.rs`):** the level names the style
  (`LvlDef::style`, `<w:pStyle>`), the style the level (`<w:numPr>`), the heading nothing, so the next one has its number.
  A level key on such an item changes its STYLE (`style_of_level`, never `bind_list`), a format for the whole list goes
  to the styles (`with_list_rebound`), "None" on one heading is `numId` 0. A style belongs to one level: the old one
  lets it go (`unlink_heading_levels`). A style's change is not tracked, what a heading itself loses is. It reaches
  every story at once (`restamp_other_stories`, behind `with_styles_applied`).
- **An item is never put on a level its list does not have (#1250, `engine/src/list_levels.rs`):** nothing would stand in
  front of it. Word's own styles "List Bullet" to "List Bullet 5" and "List Number" are lists of ONE level: a level key
  goes on to the next style of the family that has a mark (found by its English name), and where the document has none the
  item stays on its level and stands one indent step further in. Back the same way, the step first. Not measured.
- **A checklist is a bulleted list, a tick is a strike-through (#1226, `engine/src/check_items.rs`):** Word for the web's
  own file, no extension and no content control in it. The sign of all nine levels is U+F0A8 in Wingdings
  (`LvlDef::is_check_box`, that sign alone); the tick is `<w:strike/>` on the item's runs and its mark, and the MARK
  decides (`HiddenText::ticked`). `HiddenText::marker` answers ☐ or ☑ to whoever asks what stands in front of an item.
  A ticked item is paler on the screen alone (`ParaFlow::ticked`, `scene::paler`), no line goes through its box, and an
  item Enter makes without text is not ticked (measured behind the text, not in front of it). Making and ticking one here
  waits: built on the branch `area-checklist-later`.
- **"Start at…" (#1222)** is a restart with a number, `start_numbering_at`; its box shows `item_number`.
- A new property of a level goes into: the reader, `writer_numbering::level_children`, the layout key, `bounds_repair`.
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
- **A date or a name corrected by hand is on the page and in the file as typed, until F9 or the next opening (#1132).**
  `FieldSource::by_hand` says so (`field_result.rs`: only DATE, TIME, FILENAME, AUTHOR; a page number is always the
  page's); layout and saves ask `Paragraph::self_updating_fields()`, never `live_fields()`. A tracked change over a part
  of a result holds the live value back the same way (#1131): accepted it is by hand, rejected the field is live again.
- **Text typed in a result where one just deleted is the result's (`caret_in_result.rs`),** until a command moves the
  caret, and only up to the first space beyond as many as were deleted: an update must not take the next sentence.
- **The first edit inside such a result starts from the text the page shows (#1350).** `with_what_is_shown`, ahead of
  every command that changes text at the selection, puts it in the place of the stored one in the same undo entry
  (`replace_current`) and moves both ends of the selection. The clock it read stands in the journal in front of that row
  (`Engine::read_clock`, `journal-safe.ts`), or a recovery would write another date.
- **What leaves the document or is read out says what the page says (#854, `engine-wasm/src/shown_fields.rs`).** Copy, a
  text or HTML file, the screen reader's mirror, the words of a moved caret and the tip of a note take their paragraphs
  through `as_shown` / `ShownFields`, never from the document alone: it keeps the date of the last save. A number of the
  page is asked of the laid-out pages (`page_numbers_on`, the one walk, F9's too), and only for the blocks that are
  asked about. Places keep their addresses in the stored text; `Paragraph::offset_after_update` says where they are in
  the shown one. `documentText` of a browser test is a copy: a stored value is read from the saved file.
- **Such a value changes without an edit,** so the mirror remembers what each field said (`a11y_fields.rs`) and reads
  again what holds one that says something else: after midnight, or when a line more moves a page number on. The worker
  asks `mirror_is_behind` after a repaint that is no edit.
- **A paragraph mark inside a result cuts no field (#1133, `cut_fields.rs`):** `split_at` leaves a `Head` and a `Tail`,
  `concat` makes it one again; which halves without their other end become text is `whole_fields.rs` alone. **F9 takes
  the mark out first (#1351, `with_whole_results`),** in its own undo step; not in review mode, and not over a table, a
  section end or a tracked change. A table of contents keeps its paragraphs.
- Browser: `list-formats`, `heading-numbers`, `list-number-look`, `list-numbering-word`, `paste-web-lists`,
  `arabic-dates`, `field-update`.

## Rules that stood in CLAUDE.md until 2026-12-24

- **List keys follow Word (issues #752 / #768 / #744).** A collapsed Backspace at offset 0 of a list item or of a paragraph with a direct start indent is `CollapsedDelete::Outdent` in the ONE planner (`collapsed_delete_plan`): the item first leaves its list keeping its text indent as direct `w:ind`, then the indent steps back to the previous 720-twip stop, and only then does the paragraph join (`engine/src/list_edit.rs`, `DocumentTree::backspace_outdent_at`); each such press is its own undo step, never part of a #774 delete burst (`Engine::burst_for`). `Engine::resolve_tab_key` routes Tab by Word's rule: at an item's START (or over whole items) the level changes — on the list's FIRST item the whole list moves (`Command::ShiftListIndent`, that list alone) — also inside a table cell; elsewhere in a cell Tab walks cells; over whole paragraphs without a list it is the indent step of Ctrl+M (`FormatSelection`, #1109); inside a paragraph's or an item's text Tab is a tab character. `Command::SetListNumbering { Restart | Continue }` (the `@nge/ui` "Numbering options" menu) rebinds the item and every later item of its list. e2e: `list-edit-keys.spec.ts`.
- **A list shows the number Word shows (issues #803 / #765 / #746 / #825).** Word counts per `<w:abstractNum>`, not per `<w:num>`: ONE rule, `engine::numbering::ListCounter`, for the reader and every edit; a new numbered list gets a definition of its own; `numbering.xml` is patched, never regenerated; what nothing uses is not saved; one speller for every counter (`engine::counter_format`). Rules and Word's measured sequences: `.claude/rules/docx.md` "How lists count". A spec that checks saved numbers uses `packageMarkers` (`ts/e2e/helpers/lists.ts`), a Word-rule reader that shares nothing with the engine. e2e: `list-numbering-word.spec.ts`.
- **A command that evaluates DATE / TIME fields says so (issues #793 / #751).** `CommandMeta::reads_clock` (F9, Insert Field, saves, exports, opens): `EngineClient` stamps it with the time it was issued, the worker installs that clock (`SetRenderDate`) right before the command in the same queue task and journals it right before the command's own row, so a replay reads the same time. `ts/src/engine/render-clock.ts` `clockAfter` alone decides whether the clock stays in force: a save, an export or a refused command puts the previous one back, a command that changed nothing repaints. The engine core never reads a wall clock; never send `SET_RENDER_DATE` by hand.
