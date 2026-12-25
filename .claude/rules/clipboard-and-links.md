---
description: What crosses the clipboard and the HTML door, and links.
paths:
  - "crates/engine/src/html*.rs"
  - "crates/engine/src/link*.rs"
  - "crates/engine/src/{section_copy,rtf_pictures}*.rs"
  - "crates/format-docx/src/clipboard/**"
  - "crates/format-html/**"
  - "crates/engine-wasm/src/clipboard_*.rs"
  - "crates/engine-wasm/src/*link*.rs"
  - "crates/engine-wasm/src/pdf_semantics.rs"
  - "packages/ui/src/{Link,link}*"
  - "ts/src/input/{clipboard,clipboard-cache,own-copy,paste-plan,link-follow}.ts"
  - "ts/e2e/{clipboard,paste,links,link-keys,typed-links,a11y-links}*.spec.ts"
  - "crates/engine/src/html*"
  - "crates/engine/src/links*"
  - "ts/src/input/clipboard*"
  - "ts/src/input/paste*"
  - "packages/ui/src/Link*"
  - "ts/e2e/*clipboard*"
  - "ts/e2e/*paste*"
  - "ts/e2e/links*"
---

# Clipboard, HTML and links

- **One writer, one reader, one module per matter** (`engine/src/html*.rs`): `html_css` (the ONE answer to what
  CSS an element gets), `html_text` (white space, `<br>`), `html_run`, `html_para`, `html_list`, `html_table` +
  `html_grid`, `html_field`, `html_bookmark`, `html_object`, `html_note`, `html_hidden`. Whoever adds a property adds it to both directions.
- **HTML that comes in is untrusted.** Every reader has its bounds beside it (sheet, nesting, spans, a field's code
  2048 bytes, objects 500 and 64 MiB of them unpacked) and looks at a byte a fixed number of times. Addresses go
  through `safe_link_target`, a field code through the allow-list `html_field::PASTED`: nothing that reads a file,
  runs, asks or fetches is pasted as a field, only as its text.
- **A budget that is used up ends its loop (#1145):** what waited for it is given up (merges end, a style is not read
  again), never asked for once more. What a paste may add or have read again is ONE amount for its text and all its
  notes (`HtmlTarget::{fill, again}`), and a whole table's merges are read by `Table::merge_owners`, not cell by cell.
  The fuzz target `html_reader` makes such markup.
- **Three audiences, three texts.** Other programs get CSS they know, our reader the same markup plus `data-nge-*`,
  a text field the plain text (a line break is a new line, no U+FFFC). Chrome keeps `data-nge-*`, `mso-*`,
  comments and empty spans on all four clipboard paths; the async ones turn `href="#x"` into an address of the
  page, so a place in the document is also in `data-nge-href`.
- **Hidden text is on no flavour.** The copy that has it (`CLIPBOARD_PAYLOAD.own_html`) stays in the page
  (`own-copy.ts`) and only the paste of that very copy, in that page, gets it. A cut of whole paragraphs keeps
  `cut_html` there instead (`asCut`, #1195): it ends with the mark the cut took.
- **What leaves the document holds no struck text (#1102, `engine-wasm/src/taken_away.rs`).** A copy on every flavour,
  the Word fragment included, a cut, a web page and a text file are made of the document with every change accepted, so
  the resolver says what that means for a row, a paragraph mark, a note or a move. A new way out asks `taken_from` or
  `taken_whole`. Original goes along as it is shown; a selection of nothing but struck text leaves the clipboard alone.
- **A field** is `data-nge-field` (and Word's `mso-field-code`, `mso-field-lock`) around its result; one over several
  paragraphs is written as Word's `supportFields` comments; a `HYPERLINK` is a link. A text form field also has its
  settings.
- **What a table's style makes of the text in a cell** (`html_cell_text`) stands on one `<span>` per paragraph;
  `data-nge-given` lets our paste drop it where the table gets it from its style again. "Not bold"
  in such a cell stays said while any part of the table's style is bold (`settle`): which part it is in shows at its end.
- **How a paragraph looks (#1085) is `html_para_look`, both ways.** The CSS says everything it shows; `data-nge-own`
  says which of it is the paragraph's own. A target that knows the style (the next rule) takes only the own values,
  the rest is its style's there. Where the style is
  unknown its look becomes direct formatting and the text's look comes on one span, `data-nge-given="style"`.
  Never store a CSS value as it is: `beyond` keeps what the target's style does not already give.
- **A copy brings the styles its text is in (#1301, `html_styles.rs`),** with those they lean on (`basedOn`, `next`,
  `link`) and their lists: a small package in `data-nge-styles` on its first element, written and read through the
  filter of the objects (`format-docx/src/clipboard/styles.rs`). A style that says what Word says stays behind, and so
  does the default one of each kind. A paste goes by the NAME: the target's style of that name, whatever it looks like;
  in a document that comes from no file, Word's; else the one that came, under an id that is free there. Text, tables
  and the text of objects ask `HtmlTarget::{paragraph_style, character_style, table_style}`, nobody else looks one up.
  What nothing is in afterwards goes again (`without_idle_styles`). Its definition stays as its file wrote it
  (`ParagraphStyle::source_xml`) and is saved like that, with what was changed since. A number that the style gave is the
  style's matter here too: `data-nge-own` says `list:style`, and the paragraph has the list its style has here, or none.
  Not measured in Word: the id.
- **Whose CSS it is decides what counts** (`html_para_look::Origin`): word processors mean every value, a web page
  only its indents and the lines around a paragraph; its gaps and its line height are the page's. Google Docs counts
  lines from 1.2; Word for the web says the line height in `data-ccp-props` only. In a list the indents are the list's.
- **The mark says how a paragraph looks, and a paste brings none for the text it ends in** (`paste_seam.rs`, #1114 /
  #373 / #1107): text of the target that its mark still ends keeps the target's look, whatever was put in front of it. A
  paragraph that says nothing (empty, or only struck text) takes the whole look of what comes in, its mark's formatting
  too; review mode records that (`settle_replaced_look`), or a rejected paste would leave the paragraph formatted.
  Behind whole lines (the copy ends with a mark: its last paragraph is empty) nothing comes into it, so it keeps its look,
  empty or not (#1462: an empty Arabic line turned left-to-right).
- **Items pasted into an item of another list of the document are items of that list** (`paste_list.rs`, #1244: Word's
  "Merge pasted lists with existing lists"; not measured): the paragraph at the caret decides, the outermost of the
  pasted items stand on its level, the others keep their distance. Between lines of text a list stays its own, so does
  one from another document (#970); a numbered heading neither joins nor is joined.
- **A pasted line of plain text is typed text** (`paste_lines.rs`, #1094 / #309 / #1124): every line is a paragraph like
  the one it goes into, all in the ONE look typing has at that place (the first replaced character's, armed formatting,
  a link's without the link). One line goes the way of typing itself (`plain_paste.rs`). The blocks are made first and
  put in at once (`put_in`): a paste never inserts in a loop. So a line costs what an HTML paragraph does, and both have
  one bound (`MAX_PASTE_PIECES`, `paste-plan.ts`).
- **A paste goes into the content control it is pasted into** (`control_text.rs`, #1120), in the place of its prompt.
  Several paragraphs go through one of the line as Enter does (`paste_seam.rs` `through_a_control`, #1296): it is in the
  first and in the last of them, or around them all where it is all of the line; nothing that was in it stands outside,
  and one that is left with nothing shows its prompt (`with_prompt_at`; the caret is behind the paste).
  A control that holds text alone gets the text of it in its own look, its lines joined by a line break where it takes
  several, else by a space; what is no text stays out and is told (`PictureSkipReason::TextOnly`).
- **A content control is copied where a cut would take it away** (`control_copy.rs`, #1088): the selection reaches past
  it, or its prompt, its box is all that is selected. Of any other the text is copied, and so it is of one around rows
  or cells. In HTML it is a `<span>` or, around paragraphs, a `<div>` with its markup in `data-nge-control`
  (`html_control.rs`), written and read through the filter of the objects: its properties by a list of names, never what
  is in it. What it names in other parts (its data, the entry of its prompt) stays only where the target has the very
  same parts; the prompt goes along as text. The id stays when it is free (a move), else the copy gets one of its own,
  always the same one. In review mode the text is pasted: a control cannot be recorded as inserted yet (#1088).
- **A comment goes with its text (#1277, `comment_copy.rs`).** The copy that stays in the page names, at both ends, the
  comments all of whose text it has: number and fingerprint, never the words. The document pasted into looks its OWN
  comment up, so nothing a clipboard says becomes a comment, and another document brings none. A comment whose text is
  gone comes along, thread and all; any other stays, and the pasted text gets a copy of it. In review mode it is there
  twice until that is decided (`without_doubled_comments`). A header, a note and a text box take none. The Word fragment
  for hosts has no mark of any comment (`name_no_comments`): it would refer to comments that are not in it. A file
  has marks between blocks, rows and cells too: `Marks::drop_in` is the one walk that takes them away (#1401).
- **A line break says what it clears** as `<br clear>`, in sides of the page (#1352). What a run says itself beside its
  character style is `html_char_style::own_words`, an exhaustive destructuring of `SpanStyle` (#1284).
- **Kerning and ligatures have Word's words only** (#1485, `html_letters::push_typography`): `mso-font-kerning`,
  `mso-ligatures`, written where the run says them. `0pt` and `none` switch them off: `html_run::settle` drops these where
  the place has neither.
- **An object without HTML of its own** (shape, group, text box, chart, check box, form list) is a small `.docx`
  package in `data-nge-object`, beside the text other programs show. `format_docx::ObjectCopier` / `ObjectPaster`
  write and read it; `clipboard/filter.rs` says what markup may come in. Pasted markup names PART names, never
  relationship ids. Two objects never share a chart or diagram part: a cut one keeps its part, a copied chart
  gets its own, a copy of SmartArt or OLE is refused and told (`PictureSkipReason::Drawing`).
- **The address of a linked picture stays in the page (#225, #1236).** Only `own_html` has it, and a paste looks for the
  SAME address among the rows of its own document (`Package::linked_pictures`) and names that row
  (`/word/document.xml#rId7`), which a save turns into a row of the part the picture stands in (`PlannedRow::external`).
  No such row: it stays out, told as `LinkedFile`. So nothing a page writes becomes an address for Word to open.
- **A paste goes into the story being edited** (`HtmlTarget::landing_in`), and `PastePlace` is the one list of what
  a story cannot hold: in a note and in a text box everything stands in the line (`clipboard/filter.rs` `in_line`),
  a text box there and a shape in a text box become their text, told as `PictureSkipReason::TextBox` / `Drawing`.
- **A note goes with its reference** (`html_note`, #1086), written as Word writes it: the reference is an `<a>` with
  `mso-footnote-id`, the notes stand behind the copied text in `mso-element:footnote-list`. `copied_notes` says which
  go along, in the `.docx` flavour too. Each reference pasted into the body or a cell of it gets a story of its own
  (`HtmlAdoption::notes` -> `with_pasted_notes`, new text in review mode); in a header, a note or a text box the number
  stays text and the notes stay out.
- **The `.docx` flavour** (`include_docx`, for hosts) is `build_clipboard_fragment_docx`: the parts and styles its
  blocks name come along (`opc::brought`), nothing else.
- **A picture's key is a part name or a minted key, never a relationship id** (`media_plan`): the same `rIdN`
  means another picture in another part, so a moved picture stays the picture it was.
- **A picture the clipboard has no room for stays in this browser (#837).** Its `<img>` names the copy; `copy-store.ts`
  (IndexedDB `nge-clipboard`) keeps one copy, 112 MiB and a day at most. The paste brings the bytes in the worker, in
  its own turn (`large-paste.ts`), so what is typed next stays behind it and the event log has the bytes, not a name.
- **A picture beside the HTML is `PASTE_HTML.media` (#1125, `html_brought.rs`),** found by its key and fingerprint (a copy
  of ours) or by the `src` of its `<img>`. The document's own picture goes first, under that key or byte for byte under
  another one. 64 MiB one, 112 MiB the document, `data:` pictures counted too; what is over that stays out (`NoRoom`).
- **Word's pictures come out of the RTF of the same copy (#806, `rtf_pictures.rs`),** and nothing else of it. Its HTML names
  files no page can read; the shell has the worker read them (`RTF_PICTURES`, in pieces) before it sends the paste, so the
  event log has pictures, not RTF, and keys typed meanwhile wait (`post-order.ts`). As many as there are places: one by one;
  else the sizes decide, and only where there is one way to see it. Not there: a turned picture's turn, a drawing. Only a
  `paste` event has the RTF: the Paste button says which keys to press (`BY_KEY`).
- **An opened page says what it lacks:** `HtmlDocument::skipped` -> `DocumentLoaded.warnings`.
- **A typed address** becomes a link when a sign that cannot go on with it follows (`link_typed.rs` is the rule,
  `typed_links.rs` the step): one typed character or Enter asks, a paste never does. The keystroke and the link are
  two undo steps, judged from command and document alone, so a replay makes them again. In review mode only the
  reviewer's own insertion is linked. `openable_url` has the last word.
- **The mirror's links** (`A11yRun.link`) say only what the paragraph itself knows, so one key stays one small
  patch. The browser never follows an `<a>` of the mirror: `AccessibilityTree` does, as Ctrl+click (`followLink`).
- **A link is followed by one rule** (`link-follow.ts`: Ctrl+click, Alt+Enter, the card); the card stands where
  `linkPlace.ts` puts it. No tip comes up over a link (#1092, measured in Word for the web and Google Docs): the card says
  the document's own tip, the mirror's link too (`A11yLink.tip`). `NoteTip` is for the number of a note alone.
  A jump to a place shows it near the top (`goToPlace`, `sdk-architecture.md`). The PDF's side table (`walk_story_semantics`) holds EVERY story, in the order of
  `para_texts`, and `bookmarks_of` is the one reading of where a bookmark is, for an exported HTML file too: it asks
  once per story and gives a name one `id` (`Media::story`).
- **Two readings of links (#1035):** `Paragraph::links()` is what an edit may touch, `followed_links()` adds the
  cross-references, for whoever follows, shows or exports. A reference has the card without its tools.
- **The link of a picture (#894)** is `Hyperlink::in_drawing`, over exactly its U+FFFC: Word writes it into the object's
  own `<wp:docPr>` (`object_props.rs` alone edits that), its row belongs to the part the picture stands in. A
  `<w:hyperlink>` around the picture wins, and is what a NEW link on one becomes. A floating picture is found at its
  turned frame, before the text under it, one behind the text after it (`links.rs` `link_under`); its card and its
  mirror are the picture's. In review mode the link changes in place: no text does.

## An exported page (issues #1173 / #279)

- **Its look is `engine::html::PageLook` (`html_page.rs`), not the clipboard's writer:** only browsers read it, so a
  paragraph has no `mso-*`, and nothing in the file is a `data-nge-*`. The sheet says how the default paragraph looks,
  for every element one can be; an element says what differs there, the text of its style and its table's style
  included; a run what differs from its element (`WrittenText`). Lines under and through text, a colour behind it and
  raised text are the runs' alone: nothing inside an element takes them back.
- It keeps the page's rules: the larger of two gaps (a browser's margins do that), contextual spacing, one box for equal
  neighbours, lines and shading outside the text. `format-html` hands in the neighbours (`PagePlace::around`).
- **A paragraph with a block in it** (a text box, a shape with text, a line) is `<div role="paragraph" class="p">`: a
  browser ends a `<p>` there. A bookmark is a `<span id>`: an `<a>` would end the link around it.
- **Headers and footers: `DocumentTree::banded_sections`,** by the pages' own rule. What none of them parts goes to
  `emit_blocks` in one piece, or lists start again and boxes fall apart.
- **A picture's place and border have one writer for a copy and a file, `engine::html::picture_place`.** Only a paste of
  ours gets the rest: `data-nge-object` on the `<img>` (#1089) is the picture's markup without the picture. A note with
  its fingerprint stands in for it (`shown_picture`), and `ObjectReader::picture` dresses the bytes the `<img>` brought
  if they are the ones. A link of its own (#894) is not in that markup: it is the `<a>` around the `<img>`.

## Rules that stood in CLAUDE.md until 2026-12-24

- **A picture crosses the clipboard by its BYTES, never by its media key alone (issue #579).** A key (`nge_img_<n>`) means something only in the document that minted it — every document counts from one, so in another tab it names nothing or ANOTHER picture. `GetSelectionAsClipboard` writes each picture as `<img src="data:…">` (`engine::html::to_clipboard_html`; the `data-rel-id` / `data-media-key` pointer rides along) plus the additive `ClipboardPayload.media` blobs, and leaves pictures out of `plain` (`DocumentTree::targets_plain_text`, the #561 walk: no U+FFFC — a picture-only copy has an EMPTY `plain`, so the shell's "nothing to copy" test is `isEmptyPayload`, never `plain === ''`). The payload embeds at most `engine::media::MAX_CLIPBOARD_MEDIA_BYTES` (16 MiB) of pictures in all; past it (or for a format outside png / jpeg / gif / webp) a picture travels by key only, marked `data-nge-media="too-large"` / `"unsupported"` with its `data-nge-media-fp` fingerprint. `PasteHtml` (and a `.html` open) resolves every `<img>` through `engine::html::HtmlTarget` (its picture half): a `data:` picture (decoded by `engine::media::decode_image_data_uri` — allow-listed type, matching file signature, size-bounded before decoding) is registered under a key minted in the TARGET (`engine::media::mint_media_key`, the ONE minting rule `insert_inline_image_at` uses too) unless its own key still names those very bytes there (same-document paste keeps the pointer); a key-only picture whose key names no blob here, or another blob than its fingerprint says, is dropped — never a bytes-less picture (it would save as an `r:embed` no relationship resolves) or the wrong one. The worker's #506 decode pass paints the new blob. The shell also writes a lone PNG picture as `image/png` (`pictureFlavour`). `engine::base64` is the ONE base64 codec (format-html / format-docx use it). e2e: `clipboard-picture-cross-document.spec.ts` (two pages; B's own picture owns the source's key).
- **A copy carries what a paragraph and a table ARE, and a paste reads it back (issues #714 / #716 / #713).** `engine::html::to_clipboard_html(blocks, source_doc)` writes a paragraph as `<p>` / `<hN>` (`outline_heading_level` 1–6) with `dir`, `style="text-align:start|end|center|justify"` (logical; `distribute` and the Kashida ones in Word's words, `text-justify:kashida;text-kashida:10%`, #1271) and `data-nge-style="<style id>"`; consecutive list paragraphs as nested `<ul>` / `<ol>` (the level's number format) with `data-nge-list="<numId>"`, one list element per level, so the NESTING depth is the level (a skipped level opens an unmarked `<li style="list-style-type:none">`); a link as `<a href>` (`safe_link_target`: `#anchor`, relative, or http / https / mailto / ftp / tel — a control character anywhere (a browser drops tabs / newlines, `java\nscript:`) refuses it, anything else is no link, on both sides); a table with `<colgroup>` (exact `pt` widths), `colspan` (`gridSpan`), `rowspan` and no cell where a merge covers one — `engine::Table::row_spans()` is the ONE reading of a vertical merge (by GRID column; the clipboard, `format-html`, the a11y mirror and PDF tagging all use it). `PasteHtml` / a `.html` open adopt the fragment through `engine::html::HtmlTarget::new(doc)` → `from_html_blocks_into` → `finish()` (`HtmlAdoption { media, numbering }`): `BlockFrame`s (every block container is pushed, so its end tag pops exactly it; implied `</p>` / `</li>`) give each paragraph its innermost declared `dir` / alignment (physical `left` / `right` read against the declared direction, else the first strong letter) / style (`data-nge-style`, else `<hN>` → `HeadingN`), an `<li>` its list at the nesting depth (the fragment's `numId` kept where the target defines that level with the same kind — a paste back continues its list — else `synth_list_definition` of the item's kind, once per fragment list), the target's style cascade re-derives `props` (#560) and the list is bound through `StyleCascade::bind_list` (#630: the MARKUP decides membership — a non-item paragraph whose style binds a list records the explicit removal); `<td>` / `<th>` are placed on the HTML grid (`rowspan` → `Restart` + covered `Continue` cells, `rowspan="0"` to the end, spans bounded by 63 columns), nested tables stay in their cell. Issue #617 — a table's OWN formatting crosses in `engine/src/html_table.rs` (both directions): each cell's CSS carries the borders / shading it PAINTS (`DocumentTree::table_format`, for other applications), and `data-nge-table-style` / `data-nge-table` / `data-nge-row` / `data-nge-cell` lists carry style id, `<w:tblLook>`, table borders, widths, alignment, indent, margins, row height / header / cantSplit and which cell values are only `inherited` — dropped again where the target defines the style (or the table names none), kept as direct formatting where it does not (then the id is dropped). A new table / row / cell property that should survive a copy is added there, bounded on read. Issue #801 — text in a character style crosses the same way in `engine/src/html_char_style.rs`: the markup shows its whole look, the run's `<span>` names the style (`data-nge-character-style`) and which of those values are the run's own (`data-nge-own`); a target that knows the style takes just these (a Word built-in it lacks comes along, `HtmlAdoption::styled`), any other keeps the look as direct formatting. Every attribute value the writers take from the document goes through ONE escaper, `engine::html::escape_attr_into` (`&` `<` `>` `"` `'`; `format-html` uses it too), and `extract_attr` decodes character references. e2e: `clipboard-structure.spec.ts`, `clipboard-tables.spec.ts`; native: `clipboard_fidelity_tests.rs`, `clipboard_range_tests.rs`.
- **Links have ONE reading and ONE edit (issues #846 / #149 / #285).** `Paragraph::links()` is every link of a paragraph, a `<w:hyperlink>` or a `HYPERLINK` field, with `Hyperlink::address()` (the clipboard writer and the PDF and the HTML export read it too, #890 / #918); `DocumentTree::link_scope` decides what a link command is about (the link touched, the selected text, a new link at the caret) for the dialog and the command alike, `try_set_link` / `try_remove_links` (`engine/src/links.rs`) do it in any story, one undo step, recorded in review mode as deletion + insertion. Typed text stays OUTSIDE a link at both ends and never takes its look (`Paragraph::typing_style_beside_links`): deliberately not Word's rule at the end, Google Docs agrees with us. An address is data: `engine::openable_url` is the ONE rule for what may be opened (absolute + `safe_link_target`'s schemes), asked when a link is made, again when it is resolved (`LinkDestination::{Url, Place, Missing, Blocked}`) and by the PDF export before it makes one clickable; `normalizeLinkAddress` (`@nge/core`) only turns typing into a target and words the refusal. Commands: `SetLink`, `RemoveLink`, `GetLinkContext`, `ResolveLinkAtPoint` (read-only, in the story under the point), `GoToPlace { Bookmark | Heading }` (enters the story the place is in as a search does, lays the document out as far as the place needs; the navigation pane and the Bookmark dialog use it too), `GetDocumentOutline` (every heading and every bookmark, #866); `SELECTION_CHANGED.link_at_caret`. Shell: one `LinkDialog` per engine (`linkDialogFor`; Insert waits for `GET_LINK_CONTEXT`, else a quick Enter replaces the selected text), one `LinkCard` (full stored address, nothing is ever fetched for it), `ts/src/input/link-follow.ts` (Ctrl/Cmd+click, the hand), new tab only (`openExternalLink`); an address on screen goes through `shownAddress` (an override character in it would draw another host). Specs: `link_tests.rs` (engine, engine-wasm), `writer_link_tests.rs`, roundtrip step 115, `ts/e2e/links.spec.ts`; UX_BEHAVIOR_SPEC §XI.
- **One paste has a bound (`paste-plan.ts`, issue #653):** characters, tags, lines. HTML beyond it goes in as its
  text, text beyond it not at all, and both are said.
- **A paste reads every flavour and never drops a picture in silence
  (issues #613 / #614 / #616 / #749 / #781).** `HiddenInput.onPaste` hands
  the event's own `clipboardData` to `input/clipboard.ts` `paste()` (the raw
  HTML — Word's `<style>` `@list` rules survive only there — and a
  screenshot's picture file), else the async clipboard; ONE pure decision,
  `ts/src/input/paste-plan.ts` `planPaste`, picks picture / HTML / plain. A
  picture alone goes in through `INSERT_IMAGE` (`PICTURE_FIT`), several files
  copied in the file manager together (#1179), and an insert
  aimed at the live selection REPLACES it (`do_insert_image` → `paste_base`).
  `PASTE_HTML` answers `SELECTION_CHANGED.pictures_not_pasted` (per
  `PictureSkipReason`: too large, unsupported format, web address — never
  fetched, COEP and privacy, decision #614 —, linked file, no data); the
  shell's own refusals ride `EngineClient.reportPasteNotes`; both land in
  `@nge/core` `lastPasteNotes()` → `RecoveryBanner` `paste-notes`. The CSS
  readers in `engine::html` (`css_color_value`: alpha 0 / `transparent` paints
  nothing, translucent is composited on white; `css_font_size_pt`: every
  unit in POINTS — the writers emit `pt`; `css_font_family`: Word for the
  web's `*_MSFontService` / `*_EmbeddedFont` aliases are their base family,
  generic families are none) are ONE each: run styles, cell shading and
  border colours share them. Spec: UX_BEHAVIOR_SPEC §V.2 / §V.2a.
