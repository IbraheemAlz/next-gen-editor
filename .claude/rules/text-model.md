---
description: Text as Word writes and reads it. Its direction, the look of a document that says little, colours of text and behind it.
paths:
  - "crates/engine/**"
  - "crates/engine-wasm/**"
  - "crates/format-docx/**"
  - "crates/engine/src/**"
  - "crates/engine-wasm/src/format_commands*"
  - "crates/engine-wasm/src/text_*"
  - "packages/core/src/formatShortcuts*"
  - "packages/ui/src/Styles*"
  - "packages/ui/src/Font*"
  - "packages/ui/src/Symbol*"
  - "ts/src/input/edit-shortcuts*"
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
  Text an edit only MOVES (the cells behind a new column, sorted rows, a copied header) was there too and keeps its marks
  (#1210, `Held`), and a number in the place of another one reads like it.
- **What a file says stays.** A character whose mark is not the rule's is left alone, new text beside it is marked like it, a
  file that was only opened saves byte for byte, and Arabic without marks shows as in Word: in the Latin size, its signs from
  left to right. A date typed in Arabic turns around its slashes as in Word (`24/12/2026` reads from the right).
- **A document that says little gets Word's look, ONE table, `engine/src/word_defaults.rs` (#932, #1016).** Silent
  `<w:docDefaults>` = Times New Roman 10 pt, single lines, no gaps; no `styles.xml` = 12 pt, 278/240 lines, 8 pt after. It
  fills the defaults below every style at read time. A document made here says the same in Arial, its Arabic in Cairo (the
  owner's choice, 2026-12-25: loaded at the start, `fonts.json` `defaults`), in its own `styles.xml`, never on paragraphs or
  runs. Arial is drawn with Liberation Sans (`fonts.json` `document_font`) and never reported as replaced. The built-in styles
  are added when used (`builtin_styles`). Without a `styles.xml` the look is only ASSUMED (`look_is_assumed`): a font, a size
  or a spacing chosen by hand is written also where it equals it (#1480, `Look::said_of`, `ParagraphPatch::say_assumed`,
  the format painter's `fonts_and_sizes`).
- A list button puts a paragraph of the default style into List Paragraph and takes it out again. A line that holds only a
  picture is not stretched by the line spacing.
- **The colour of text that names none (#1019)** is black on a light ground, white on a dark one:
  `engine::text_ground::automatic_text_color` (luma below 60). The ground is the nearest of run
  shading, paragraph shading, cell, text box, page; a highlight never counts, nor does a gradient (not measured). Layout
  carries it in `StyleContext::ground` (`on(fill)` where a container opens), so every painter and cache key has it; the
  caret asks `text_ground_at` / `text_box_look`. It is read, NEVER written: no colour goes into the model or the file.
- **"Automatic" is a value of its own (#1070):** `w:color auto` and the first row of the colour menu are
  `SpanStyle::color = AUTOMATIC` (transparent, on the wire too), which switches off the colour of every style below it.
  Whoever wants to know the text's colour asks `SpanStyle::{named_color, resolve_color}`, never the field.
- **An edited style is on the page at once, in every story (#966):** `with_styles_applied` folds the new table into body,
  bands, notes and the text of objects (not DrawingML text, `TextBoxStory::unstyled`); a new home of paragraphs joins it. No
  part is marked as changed: only `styles.xml` is written.
- **"Edit style" opens with what the style shows, the styles it is based on included (#1348):** `GetStyleProperties`
  (`style_report.rs`), nothing of its own beside the caret's and the Paragraph dialog's read-back. `styleForm.ts` sends what
  differs from that, both sets of a run, the effects and the paragraph in one `ModifyStyle`; `engine/src/style_change.rs`
  leaves a paragraph setting to the style beneath where that says the same. OK without a change writes nothing. The lines, the
  capitals, the height and the colour behind the text are there too (#1375; paragraph shading and lists not yet): a
  character style that says nothing of one leaves it to the paragraph (`StyleSilence`), and the form shows that as no choice.
  One of Word's own that nothing is in yet is asked and changed the same way (#1262): `with_style_defined` brings its
  definition, in the step of the change.
  - **What a paragraph command has a rule for, a style takes from it:** `edited_as_paragraph` lays the definition over what lies
    beneath it, as a paragraph lies over its style, and runs that rule (tab stops, borders). So what the style beneath gives is
    left to it, and what goes is said (`clear`, `none`). Never a second rule for styles.
  - Of the lines only the edges that look otherwise than at opening are sent (`bordersChange`): a picture border or a 3-D line
    nobody touched stays as the file has it.
  - Each set of a run shows the language of its own text and offers those of its scripts, because a language goes to the text
    of its script whatever patch names it. The one of East Asian text is not shown and stays.
- **Which style a built-in id names has ONE answer, `DocumentTree::style_answering_to` (#844):** the id itself, else the
  style with Word's English name (`heading 1` under `berschrift1`), for `Normal` the default style. A gallery row says it
  (`builtin_id`): a label or a key asks for that, never for the row's id.
- **Two colours lie behind text (#1026):** `SpanStyle::highlight` (`<w:highlight>`) over `bg_color` (`<w:shd>`), each with a
  "none" (`NO_COLOR`, also the "No Color" of cells and paragraphs, #955) that switches off what a style gives. Painters,
  clipboard and exports read `shading(theme)`; a tool sets both through `with_color_behind` (Word's 16 colours are a
  highlight, any other a shading).
- **A font is ONE family, however it is named (#430).** What a command names (an id from the font list, a name) becomes a
  family in `Engine::picked_family`: a loaded face says its own name, `FontFamily::from_id` reads any other text (the
  spelling of the substitution table, else as it stands). The family's id is the slug of its name, before and after a
  save; the shell is answered with the id the face is LOADED under (`Engine::shell_font_id`), so the font list shows the
  entry that was picked. Never store or compare the id a host sent, never build a name from an id beside these.
- **Typed text never takes the look of an object (#898, #1238).** `Paragraph::typing_donor` names the character it goes on
  with: the nearest one in front of the caret that is no object (`is_object`: a note's number, a picture, a text box, a
  formula, a symbol), else the nearest one behind, else the paragraph mark. The ribbon, the typing, the end of a link and
  text typed over an object all ask it; an object's raised number or `noProof` stays its own. Not measured in Word.
- **A run names three languages, a letter speaks that of its script (#1154, `text_language.rs`).** A command names one:
  it goes to the slot of its own script (English for all of a mixed line leaves the Arabic Arabic), and of text without
  such a letter to the slot of the text. `SpanStyle::formatted_with` writes it into the typed copy AND the `<w:lang>`
  of the grab bag; the writer spells none but a style's (`definition_run`). The list (`LanguageList.tsx`) shows what the
  engine says.
- **What a selection does not agree on is one walk, `mixed_look.rs`.** `attrs_mixed` compares what each run SHOWS (the
  toolbar; scale, spacing and position too, #1344), `slot_formats[*].mixed` each script's set over ALL runs, shown or not: a
  write to a slot reaches them all, so the Font dialog leaves such a value empty and sends it only when the user says one,
  the first letter's own too (`fontSlots.ts`, `fontEffects.ts`).
- **One OK is one step to undo (#1345).** Values for both script sets go in ONE `ApplyFormattingPatches`: a list of patches,
  each laid over the ones before it, refused as a whole, one record in review mode. A font named there or in the ribbon is
  the text's at once and its file comes behind (`registry.bringFont`, #1349); only Drop Cap waits for it, to measure.
- **One palette, and the engine knows its colours (#938).** `GetThemeColors` gives the ten columns and six rows of the
  DOCUMENT's theme (`engine/src/theme_palette.rs`: the shades are Word's tint / shade steps, picked by the colour's
  lightness; Office's theme for a document without one). `@nge/ui` `ColorPalette` is the one component that shows them
  (page, text, paragraph shading, border lines; only the highlight has colours of its own), `createThemeColors` asks once
  per document. The shell sends the PLACE picked (`ThemeColor { slot, shade }`), never tint and shade: `SetTextThemeColor`
  and `SetPageColor.theme` store the reference beside the RGB, so a file says `w:themeColor`; without a theme only the RGB
  is stored. A new place for the palette either takes the reference or drops it, as shading and borders do so far (#1217).
- **"Off" is said, and a value taken back leaves nothing (#1143, #1146, #1199).** ONE question for text, paragraphs, lists
  and shading, `engine::direct_format::settled`: what would this show without a value of its own? It shows what was asked for
  already: nothing is written, no undo step. It would show it without: its own value goes (Ctrl+I twice, Centre and back), so
  a style chosen later reaches it and review mode has nothing to decide. Else the value is written, "off" too. How "off" is
  said, property by property, is the table in that module's doc. "Without" counts the style of the table around it too
  (`CellCascades`). A command that sets formatting goes through `Paragraph::set_by_hand` (text; an equation with a size or
  colour in its parts is told in any case) or `ParagraphPatch`, and gets a row in `engine-wasm/src/set_by_hand_tests.rs`.
  Word for the web keeps a `left` (#813), desktop Word does not: we do not.
- **Toggle properties (#913, ECMA-376 §17.7.3):** bold, italic, strike, capitals, hidden and their complex-script twins said by a
  table style, a paragraph style and a character style toggle each other (`char_styles::over_level_below`); an explicit off in a
  style leaves the value below, one `basedOn` chain does not toggle itself, docDefaults' on stays, the run's own is absolute.

- **What is drawn at letters (#1208 / #912) is `SpanStyle::letters`** (`engine/src/letter_look.rs`): the colour of the line under
  them, a double strike, outline / shadow / emboss / imprint, the box, the emphasis mark. The names of every kind of line
  (`w:val`, `.doc`, Word's HTML, the web's) are the one table `KINDS`. Rules that hold in the cascade, not in
  the buttons: one line through text or two, relief or contour, never both; no line, no colour of a line. Kerning and ligatures
  are `SpanStyle::typography`; parts of them nobody can set here (`w14:numForm`, `stylisticSets`, `cntxtAlts`) are laid out and kept.

- **A style of one's own (#1298 / #1299) is made from the LOOK of the text, never from its runs** (`engine/src/own_styles.rs`,
  `NewStyle` / `UpdateStyle`). Property by property (`UNITS`; a test holds the table to `SpanStyle`: a new field gets a row): of
  the characters what all the text a reader sees agrees on, of the paragraph all it says itself. Language, script direction,
  hidden text and the highlight are no look and stay with the text; "Update" leaves the paragraph's direction out too.
  - **The text the look is from looks the same afterwards, to the letter** (`settled`): what the style gives goes from the text,
    what it cannot give here stays (bold in a style of bold text switches it off, a table's style may lie between). All other
    text of an updated style follows it.
  - A style made from a list item owns its LEVEL (`NumberingDefinitions::give_level`, `<w:lvl><w:pStyle>`, #1398): Word reads on
    which level a style stands off the list, never off the style. A level another style has stays its: the new one gets a list
    of its own that looks the same, and the text it was made from stays in the old one, with its number and its indent: it names
    that list itself then, though a style (a numbered heading's) had put it there.
  - Its character half stands on the half of the style beneath (`beneath_half`, #1399), so words in it look like it, and moves
    with another `basedOn`; a style whose text looks like the default one's has no half. What a style without a half says
    is copied into the halves over it, and the copy goes with that style (`renew_halves_over`).
  - The id is the Latin letters and digits of the name, else `Style1`, free over ALL tables, the opened file and what text names;
    a name Word has for a style of its own is taken, whatever its case. The writer marks such a style `w:customStyle`.
  - Only the text's change is recorded in review mode. A definition changed in a header or a note reaches the body
    (`with_story_edit` compares the style tables).
  - The first paragraph a reader sees of the selection is the one the style is made from; a bare caret is its paragraph, for a
    character style its word, and counts what is armed for typing.
  - A paragraph that comes into a style hands it the formatting of ALL its text, so locked content anywhere in it refuses the
    command (`Engine::styled_targets`, asked by `control_gate`); a character style and an update of the style it is in already
    are about the selected text alone.
  - A style goes (`DeleteStyle`, `style_family.rs`, #1300) with everything that names it: text, marks, recorded changes, the
    level of a list, `basedOn`, `next`; each takes the style it was based on, the text keeps what it says itself, and the writer
    cuts out a style the document has no more. Both halves of a linked style go. Word's own stay (`is_own_style`)
    and keep their names, by which Word knows them (`KeepsItsName`, #1400; no `<w:aliases>` yet). Every change
    of a definition passes `settled_change`: no style is based on itself or on one of its heirs, no name is taken twice.
    A recorded change read from a file stands in the model AND as bytes in the bag of its paragraph or run: whoever changes the
    record takes the bytes away (`without_change_fragment`, `drop_format_change_records`), and the writer spells it. Bytes that
    go back as they were read (around a field's result and a control, a run without text, an object) name the style too:
    `rename_in_bytes` changes the name where it stands (#1378).
  - What lists styles asks again when `SelectionChanged.styles_revision` moves (`createEditorState().stylesRevision`, #1377):
    with an edit of a style, its undo and redo. It is a question of two pointers, so a letter costs nothing.
  - In the menu each row has a list of its own (`StyleRow`: "…", right click, forward arrow), opened UNDER the row: the menu
    scrolls and would cut off one beside it. A new thing to do with a style is an item there.

## Rules that stood in CLAUDE.md until 2026-12-24

- **Hidden text (`<w:vanish/>`) is not there for the reader and never lost unseen (issue #857).** WHICH bytes are hidden is ONE rule, `engine::HiddenText` (`engine/src/hidden_text.rs`, over the text-style cascade: a paragraph, character or table style can hide text, a run can show itself again), and the text a reader sees is `VisibleText` (both offset maps). Whoever shows, counts or hands out text goes through it: layout (`.claude/rules/render.md`), the a11y mirror, `to_plain_text` (the word count DOES count hidden words, #788), both clipboard flavours and the HTML export (`DocumentTree::without_hidden_text`), the PDF, the TOC, note numbering. A new reader of `Paragraph::text` whose result a user sees or takes away (Find and Replace: `find::SeenParagraph`) must do the same. In the editor every logical step (arrows, words, Backspace / Delete, selection ends) walks `hidden_view::CaretWalk`, never `p.text`: hidden text beside a character is crossed with it, a wholly hidden paragraph is no stop, a delete removes exactly what was seen (hidden text BETWEEN deleted visible text goes with it, at the selection's edge it stays — Word). Text put beside hidden text shows: a new text door calls `shown_insertion` (in the model `DocumentTree::with_shown_text`; or `shown_split`; `paste_lines` shows its lines itself), else what the user types inherits `vanish` and disappears. Whether a caret stands at the start or end of its paragraph is asked of `VisibleText::{at_start, past_hidden_tail}`, never `offset == 0` or `== text.len()`: an arrow or a click stores it beside the hidden text. HTML from elsewhere (issue #981, `engine/src/html_hidden.rs`, before anything reads the markup): what its page does not display (`display:none`, the `hidden` attribute) stays out as a whole, Word's `display:none;mso-hide:all` comes in as hidden text. The Font dialog's Hidden box is `TextAttrsPatch.effects` (`engine-wasm/src/text_effects.rs`); a selection across hidden text reads `AttrsMixed.hidden`, and clearing the box brings it back. That box is the only tool that reads hidden text: the toolbar's look and its mixed states, the toggles and the Format Painter read what of the selection shows (`Engine::first_shown`, `attrs_mixed_over`, `range_flags`, `copy_formatting`), unless nothing else is selected. Whether a run HAS a toggle is one question for the buttons and for a press, `RangeFlags::of`, over the cascade with the table's style; each button that switches has its own field in `AttrsMixed` (#308). On the screen it can be shown (#910, `formatting-marks.md`): then `hidden_on_screen()` hides nothing, `hidden_text()` as ever. Not built yet: Word's join of a paragraph whose mark alone is hidden with the next one (#911). e2e: `hidden-text.spec.ts`; native: `hidden_text_tests.rs`, `hidden_view_tests.rs`, `text_effects_tests.rs`.
- **Text enters the model clean (issue #467).** XML 1.0 cannot carry C0 controls other than TAB / LF / CR, `U+FFFE` or `U+FFFF`, so ONE table (`engine::text_input`) decides what every text door accepts: C0 controls are dropped, `U+000B` becomes a line break (`U+2028`), `U+000C` stays the model's page break and `U+000E` its column break (issue #871), `U+FFFC` (the inline-object sentinel, issue #580) is dropped — text from a door carries no object, so it would be an orphan — and `U+FFFE` / `U+FFFF` are refused with `Event::Error { kind: InvalidArgument }` (nothing applied). The dispatcher runs it over every text-bearing command argument (`engine-wasm/src/text_input_guard.rs`, right after the #407 finiteness guard). Issue #485 — the guard has NO field list of its own: every `command_meta!` entry ends in `; (field: class, ...)` (`()` for no text; `T::Body` / `T::Line` / `T::Nested` / `T::Exempt("why")`), which the macro turns into `CommandMeta::text` and an exhaustive `Command::visit_text_mut` (payload structs implement `bridge::TextSlots` with an exhaustive destructure). A new variant does not compile unclassified; a new `String` field on an existing variant fails `bridge`'s `every_command_string_field_is_classified` (it reads `command.rs` / `common.rs`); text the user cannot retype (a decoded HTML entity, a `.txt` / `.html` file) is repaired to `U+FFFD` instead of refused. A lone UTF-16 surrogate cannot reach Rust (the wasm string glue substitutes `U+FFFD`), so the worker refuses it first (`ts/src/engine/text-guard.ts`, unlogged). The writer is the last line: `push_escaped` / `push_escaped_attr` write any forbidden character as `U+FFFD` and the save report (`format_docx::save_docx_with_notes`) carries `WriteNote::ForbiddenCharactersReplaced`. **The save report reaches the user (issue #485).** `Engine::save_docx_bytes` answers `Event::DocumentSaved { notes }` (additive `Vec<bridge::SaveNote>`, skipped on the wire when empty; `engine-wasm/src/save_report.rs` lowers `WriteNote`s, one entry per kind, repeats summed — a new `WriteNote` variant does not compile until classified there); `@nge/core` `createEditorState().lastSaveNotes()` mirrors it (replaced by every save, cleared by an open / close / restored session) and `saveNotices()` words it; `@nge/ui` `RecoveryBanner` shows it dismissibly (`data-kinds="save-notes"`, one line per kind), the Dev HUD has a "Last save" row, and a repaired save samples telemetry `DOC_SAVE` (`size_bytes` + per-kind `save_notes` counts; clean saves emit nothing). The e2e (`save-notes.spec.ts`) produces a REAL note through the one door left open: a restored snapshot (`RECOVER` with a hand-patched `SNAPSHOT` whose text holds C0 bytes) — command doors drop them.
- **Text names its character style; the document defines it (issue #801).** A
  run holds the id and its own formatting, never the style's values
  (`.claude/rules/docx.md` "A run NAMES its character style"). The style menu
  (`@nge/ui` `StylesDropdown`, `styleMenuModel` decides, unit-tested) lists
  `STYLE_GALLERY.character_styles` in a section of its own; a row sends
  `cmd.applyCharacterStyle(id)`, "Default Paragraph Font" sends no id
  (clear). `SELECTION_CHANGED.character_style_id` is the typing style's at a
  caret and, over a selection, the one ALL its text is in. Text in the
  character half of a linked style ("Heading 1" on a few words) shows as that
  paragraph style. It is run formatting under document protection, not a
  paragraph style. e2e: `character-styles.spec.ts`.
- **Formatting tools and keys: ONE table, one engine command each (issues #847 / #848).** Every formatting key is a row of `@nge/core` `formatShortcuts.ts` (key + modifiers -> a ready `Command` without a position, or `'font-dialog'`); WHICH key a press is answers `shortcutCode(e)` alone (issue #971: the Latin letter it types, else the physical key), never `e.code` compared with a letter; `ts/src/input/edit-shortcuts.ts` is the one question `HiddenInput` asks, `withShortcut(title, id)` writes the same key into a toolbar tooltip: never a second key list, never a key label typed by hand. A row's `cmd-…` chord is the only one a Mac has (#1380: the Dock owns Cmd+Option+D). The one chord that is no row is Ctrl with a Shift key alone (`directionKeys.ts`, #1267): it counts when it comes up, and only for somebody who writes from right to left. The default is prevented for every row, also when the engine refuses the command. Zoom has no key (the browser's, as in Word for the web); a dialog opened by a key goes through `requestUi` / `onUiRequest`. The commands (`ClearFormatting`, `CopyFormatting` / `PasteFormatting`, `ChangeCase`, `FormatSelection`: `engine-wasm/src/format_commands.rs`) act on the LIVE selection (range, cell rectangle, any story) and end in `Engine::commit_format`: one undo step, or none. The alignment KEYS toggle as in Word for the web (`DocumentTree::align_key_back`, asked once for the whole selection); the buttons' `SetParagraphAlign` never does. The rules live in the model: `engine/src/clear_format.rs` (a paragraph is reset when its mark or whole text is selected; links, language, highlight, direction stay; a bare caret stands for its paragraph's mark and the word it touches, #905), `format_painter.rs` (the target LOOKS like the source, ONE paragraph of the selection, or a bare caret's, #905: the least direct formatting over its own style; a character style goes along by NAME, and clearing drops the name, #801), `change_case.rs` (Unicode's full mapping; spans move with the text, `CaseChange::map` moves the selection), `format_steps.rs` (each paragraph / run steps from what it SHOWS). "No highlight" is a fully transparent `bg_color`: whatever paints, saves or copies the colour behind text reads `SpanStyle::shading()`, never the field, or it comes out black (#1028). The painter's brush is ONE state per engine (`formatPainterFor`: off / once / locked), painted from `pointer.ts`'s `pointerup` behind the press's own selection command; Escape puts it down before it means anything else. Spec: UX_BEHAVIOR_SPEC §IX; e2e: `format-shortcuts.spec.ts` (every key once), `format-tools.spec.ts`.
- **The word count is Word for the web's, from ONE module (issue #788,
  `engine/src/text_count.rs`).** What counts: the body (tables, hidden text,
  tracked insertions) and its footnotes / endnotes; NOT headers, footers, text
  boxes or tracked deletions. A word ends at white space (NBSP included) and at
  an en / em dash, never at a hyphen, apostrophe, slash, comma or full stop;
  every CJK ideograph is one; a sign standing alone is one. The total
  (`EngineStats`, asked once the typing rests, `afterChanges`) and the selection
  (`SELECTION_CHANGED.selection_words`, over `Engine::format_targets_in`; absent
  for a caret, so typing costs no count) use the same counter; `StatusBar` shows
  `3 of 104 words`. e2e: `word-count.spec.ts`.
- **Insert > Symbol offers only what the editor draws (issues #851 / #763).** `packages/ui/src/symbols.json` is the table (hex code points, names, search words, a label for what paints nothing); `tools/harness-fonts/tests/symbols.rs` lays every character out with the boot faces alone, in Latin and in Arabic text and fails on glyph 0 — add a character there, never in the component. `SymbolPicker` inserts through `cmd.insertText` at the engine's caret, stays open, and draws its buttons with `--nge-font-symbols` (the shell's `@font-face` rules over the same files). e2e: `symbol-picker.spec.ts`.
- **Paragraph commands write DIRECT formatting; the shown value is the cascade's
  (issues #630 / #432).** The list a paragraph is in is ONE rule,
  `ParaProperties::list_binding`: its own `<w:numPr>` (`direct_overrides.list_item`)
  else its style chain's — derived by the reader and by `StyleCascade::recompute`
  (ApplyStyle, ModifyStyle, the `w:next` split, every minted paragraph), so a
  list style shows its marker at once; list commands go through
  `StyleCascade::bind_list` (leaving a style's list = Word's `numId` 0), and the
  writer spells only `Paragraph::direct_list_binding`. `SetParagraphBorders` stores
  `direct_overrides.borders` (`StyleCascade::set_direct_borders`). Never set a
  resolved `props` field alone from a command: the next re-cascade drops it.
  Details: `.claude/rules/docx.md` "List bindings" / "Paragraph borders".
- **The settings of a paragraph are ONE module, `engine/src/paragraph_settings.rs`
  (issues #1214 / #1200):** what a paragraph shows (`paragraph_settings`), and a patch
  that leaves the least of its own: nothing where it shows that already, no
  value where its style or its list says the same, else the DIRECT one, "off"
  and zero included. `GET_PARAGRAPH_PROPERTIES` / `SET_PARAGRAPH_PROPERTIES`
  carry it; the Paragraph dialog, the indent and the spacing boxes all send that
  patch, never a command of their own. An absent field: the paragraphs differ,
  or nobody asked. What typed text means is `paragraphForm.ts`. A side of the
  page is not a side of the text: over paragraphs of both directions "Align
  right" names the PAGE's. `requestUi(engine, 'paragraph-dialog')` opens the
  dialog from anywhere.
- **Hyphenation is a setting of the document (issue #1215):** `SetAutoHyphenation`
  changes `settings.xml` at that one element and is never tracked. Patterns exist
  for `en-us` only; Arabic is never divided.
