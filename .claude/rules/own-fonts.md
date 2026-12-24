---
description: Fonts inside a document, font files of one's own and those of the computer serve only the text that names them.
paths:
  - "crates/text-pipeline/src/named_face*.rs"
  - "crates/engine-wasm/src/document_fonts*.rs"
  - "crates/format-docx/src/parts/embedded_fonts*.rs"
  - "packages/core/src/{createFontRegistry,ownFonts,ownFontStore,localFonts}.ts"
---

# Fonts that are not the editor's (issues #1306 / #1307 / #907)

- **They draw the text that names them, nothing else** (ids `doc:`, `own:`, `local:`; `text_pipeline::serves_its_name`), last in every
  walk of the stack, or a page would differ on a computer that lacks them. A letter one lacks (a document often brings only
  the letters it uses) is another face's of that name, then the family's substitute's (`resolve_cluster_for`).
- **The document's have one door, `Engine::take_document_fonts` in `install_undo_stack`:** opened, restored and closed
  alike, before the first layout and without a journal row (the package is in the snapshot). `DOCUMENT_FONTS` tells the shell.
  What the font table says of a font nobody has comes the same way and chooses its stand-in (issue #1288, `render.md`).
- **Foreign bytes:** the reader bounds number and size, the rows of the table and the names of a row (issue #1395),
  `LoadedFont::parse` says whether it is a font (one cut short lists tables it does not hold). A panic in a font ends the
  engine and the recovery repeats it: `named_face_tests` damages fonts at random (`NGE_FONT_ROUNDS`).
- **How large a letter is, its font says, not its size (issue #1394):** `rasterize_glyph` measures the outline before it
  allocates a mask; `SizeOutOfRange` means "fill the outline" to every painter. A colour face with a picture larger than
  `MAX_PICTURE_PX` is not taken (`pictures_fit`, asked when the font is parsed, so that the user hears of it). A check of a
  whole font looks at each letter once: ttf-parser searches the index of `CBDT` from the front for every letter. So does
  `composite::letters_end` (issue #1435): a letter made of letters is counted with all of them, or it is read 2^33 times.
- **A variable font is drawn in the style it opens with;** bold is thickened (the axis would have to reach shaping, outlines, PDF).
- **The user's files** (`ownFonts.ts`) are in a database of the browser, never in the event log, and load with the first fonts
  (16 MB; larger ones when a text names them or no other font has a letter). `LOAD_FONT` without bytes takes a font away.
  Neither names nor files go into telemetry, warnings or a saved document; the ids are random. A list row has the engine's
  id, a command gets the NAME (`nameOf`).
- **The computer's** (`localFonts.ts`): the browser asks once, after a click on "Use this computer's fonts" (the bar, the box
  "Your fonts"). Only names are listed; a face is read, out of a `.ttc` by its PostScript name, when a text names it, has
  letters no font here has (`systemFamilies.ts`) or somebody picks it. For one name: the user's file, the editor's, the
  computer's. The bar speaks of the fonts a document was OPENED with, never of typed text or a stand-in of the same widths.
  Playwright starts Chrome without the API; `computer-fonts.spec.ts` brings a stand-in.
- **PDF:** `rights()` (`fsType`) decides: in part, whole, or laid out in the substitute with a `FontNotEmbeddable` note
  (`Engine::export_pdf`); so does `format_pdf::can_embed` (no `glyf`, no `CFF `).
