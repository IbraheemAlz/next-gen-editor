---
description: What crosses the clipboard and the HTML door, and links.
paths:
  - "crates/engine/src/html*.rs"
  - "crates/engine/src/link*.rs"
  - "crates/format-docx/src/clipboard/**"
  - "crates/format-html/**"
  - "crates/engine-wasm/src/clipboard_*.rs"
  - "crates/engine-wasm/src/*link*.rs"
  - "crates/engine-wasm/src/pdf_semantics.rs"
  - "packages/ui/src/{Link,link}*"
  - "ts/src/input/{clipboard,clipboard-cache,own-copy,paste-plan,link-follow}.ts"
  - "ts/e2e/{clipboard,paste,links,link-keys,typed-links,a11y-links}*.spec.ts"
---

# Clipboard, HTML and links

- **One writer, one reader, one module per matter** (`engine/src/html*.rs`): `html_css` (the ONE answer to what
  CSS an element gets), `html_text` (white space, `<br>`), `html_run`, `html_para`, `html_list`, `html_table` +
  `html_grid`, `html_field`, `html_object`, `html_hidden`. Whoever adds a property adds it to both directions.
- **HTML that comes in is untrusted.** Every reader has its bounds beside it (sheet, nesting, spans, a field's code
  2048 bytes, objects 500 and 64 MiB of them unpacked) and looks at a byte a fixed number of times. Addresses go
  through `safe_link_target`, a field code through the allow-list `html_field::PASTED`: nothing that reads a file,
  runs, asks or fetches is pasted as a field, only as its text.
- **Three audiences, three texts.** Other programs get CSS they know, our reader the same markup plus `data-nge-*`,
  a text field the plain text (a line break is a new line, no U+FFFC). Chrome keeps `data-nge-*`, `mso-*`,
  comments and empty spans on all four clipboard paths; the async ones turn `href="#x"` into an address of the
  page, so a place in the document is also in `data-nge-href`.
- **Hidden text is on no flavour.** The copy that has it (`CLIPBOARD_PAYLOAD.own_html`) stays in the page
  (`own-copy.ts`) and only the paste of that very copy, in that page, gets it. Deleted text is on none.
- **A field** is `data-nge-field` (and Word's `mso-field-code`) around its result; one over several paragraphs is
  written as Word's `supportFields` comments; a `HYPERLINK` is a link. A text form field also has its settings.
- **What a table's style makes of the text in a cell** (`html_cell_text`) stands on one `<span>` per paragraph;
  `data-nge-given` lets our paste drop it where the table gets it from its style again.
- **How a paragraph looks (#1085) is `html_para_look`, both ways.** The CSS says everything it shows; `data-nge-own`
  says which of it is the paragraph's own. A target that knows the style (by id and name, else by name; a Word
  built-in it lacks comes along) takes only the own values, the rest is its style's there. Where the style is
  unknown its look becomes direct formatting and the text's look comes on one span, `data-nge-given="style"`.
  Never store a CSS value as it is: `beyond` keeps what the target's style does not already give.
- **Whose CSS it is decides what counts** (`html_para_look::Origin`): word processors mean every value, a web page
  only its indents and the lines around a paragraph; its gaps and its line height are the page's. Google Docs counts
  lines from 1.2; Word for the web says the line height in `data-ccp-props` only. In a list the indents are the list's.
- **A reviewed paste that ends in the target's own mark records its new look** as a `<w:pPrChange>`
  (`settle_replaced_props`), or a rejected paste would leave the paragraph formatted.
- **An object without HTML of its own** (shape, group, text box, chart, check box, form list) is a small `.docx`
  package in `data-nge-object`, beside the text other programs show. `format_docx::ObjectCopier` / `ObjectPaster`
  write and read it; `clipboard/filter.rs` says what markup may come in. Pasted markup names PART names, never
  relationship ids. Two objects never share a chart or diagram part: a cut one keeps its part, a copied chart
  gets its own, a copy of SmartArt or OLE is refused and told (`PictureSkipReason::Drawing`).
- **A paste goes into the story being edited** (`HtmlTarget::landing_in`), and `PastePlace` is the one list of what
  a story cannot hold: in a note and in a text box everything stands in the line (`clipboard/filter.rs` `in_line`),
  a text box there and a shape in a text box become their text, told as `PictureSkipReason::TextBox` / `Drawing`.
- **The `.docx` flavour** (`include_docx`, for hosts) is `build_clipboard_fragment_docx`: the parts and styles its
  blocks name come along (`opc::brought`), nothing else.
- **A picture's key is a part name or a minted key, never a relationship id** (`media_plan`): the same `rIdN`
  means another picture in another part, so a moved picture stays the picture it was.
- **An opened page says what it lacks:** `HtmlDocument::skipped` -> `DocumentLoaded.warnings`.
- **A typed address** becomes a link when a sign that cannot go on with it follows (`link_typed.rs` is the rule,
  `typed_links.rs` the step): one typed character or Enter asks, a paste never does. The keystroke and the link are
  two undo steps, judged from command and document alone, so a replay makes them again. In review mode only the
  reviewer's own insertion is linked. `openable_url` has the last word.
- **The mirror's links** (`A11yRun.link`) say only what the paragraph itself knows, so one key stays one small
  patch. The browser never follows an `<a>` of the mirror: `AccessibilityTree` does, as Ctrl+click (`followLink`).
- **A link is followed by one rule** (`link-follow.ts`: Ctrl+click, Alt+Enter, the card); card and tip stand where
  `linkPlace.ts` puts them. The PDF's side table (`walk_story_semantics`) holds EVERY story, in the order of
  `para_texts`, and `bookmarks_of` is the one reading of where a bookmark is.
