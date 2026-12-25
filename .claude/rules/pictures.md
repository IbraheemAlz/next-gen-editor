---
description: Pictures in the text - put in, crop, turn, size, move, describe.
paths:
  - "crates/engine/src/{picture_edit,object_props}.rs"
  - "crates/engine-wasm/src/picture_*.rs"
  - "crates/format-docx/src/media_plan.rs"
  - "crates/format-docx/src/schema/drawing*.rs"
  - "packages/{core,ui}/src/*icture*"
  - "ts/src/input/picture-*.ts"
  - "ts/src/state/picture-*.ts"
  - "ts/src/input/image*"
  - "ts/src/engine/media*"
  - "crates/engine/src/image*"
  - "crates/engine-wasm/src/image*"
  - "crates/engine-wasm/src/page_pictures*"
  - "crates/engine-wasm/src/{foreign_pictures,played_metafile}*.rs"
  - "crates/layout/src/metafile/*.rs"
  - "packages/ui/src/*Image*"
  - "packages/ui/src/*Picture*"
  - "ts/e2e/image*"
  - "ts/e2e/*picture*"
  - "crates/engine-wasm/src/{text_box,object_selection}*"
  - "crates/format-docx/src/parts/textbox.rs"
  - "ts/src/state/object-*.ts"
  - "ts/src/components/ImageHandlesOverlay.tsx"
  - "ts/e2e/*text-box*"
---

# Picture rules

- **`width_emu` / `height_emu` are the frame BEFORE it is turned** (`<wp:extent>`); mirror first, then turn
  clockwise. What a turned picture covers is computed where it is needed (`render.md`, "Picture frames").
- **One command per look, addressed like `ResizeImage`** (`path` + `at` + `story`): `SetImageFraming` crops, turns,
  mirrors, sizes and places in ONE undo step, `SetImageAltText` describes, `SetImageWrap` lets the text run round it.
  The way in is `resolve_story_image` + `commit_image_edit` (`picture_commands.rs`): body, cells, headers, footers,
  notes, text boxes; nothing changed = no step; no picture there = `NoSuchTarget`. What a crop leaves of a picture
  stays where it was.
- **In line <-> floating is `SetImageWrap`** (#137). Lifted, it stays where it STANDS: anchor = its place in the text,
  distances from its column and paragraph, measured in the layout (`ImageRect.frame_x / frame_y` are that corner for
  one in the line too) and corrected in the same step when its paragraph moved (`hold_picture_at`: a footer); the
  journal carries them (`place`). Not in a note (as in Word): `ImageRect.can_float`.
- **The tools stand on the ribbon's Picture / Shape tab** (`PictureTabTools.tsx`, no props: `pictureToolsFor`), and
  ONE button stands at the object, "Layout options". Whatever is pressed but `[data-nge-crop]` ends a crop first.
- **Another file in the place of a picture is `ReplacePicture`** (#1237, `engine/src/picture_replace.rs`): what somebody did
  with the picture stays (place, wrap, turn, link, title, border, width), what belongs to the old file goes (proportions,
  crop, description, the file itself). `InlineObject::can_change_picture` / `ImageRect.can_replace` say whose place can be
  taken: a picture's, and the frame's of a linked one. The object keeps its bytes, which name the old file until the
  writer puts the new one there (`schema/picture_swap.rs`): what else those bytes say of a file belongs into its list.
- **Putting pictures in is typing** (`picture_insert.rs`): `InsertImage` without `at` goes where the ENGINE's caret
  is, in place of a selection, in any story, recorded in review mode; `more` = further ones, one step for all.
  Too many or too heavy: refused as a whole (`MAX_PICTURES`, `MAX_DOCUMENT_PICTURES`).
- **No edit copies a picture's bytes** (#1059): the map is `Shared`, a blob `engine::media::SharedBytes`; an opened
  file's package shares them (#410), and a snapshot names them (`session-and-recovery.md`, #1150). But WHILE a file is
  opened the heap grows by four times its size, and never shrinks: `node tools/memory-profile/run.mjs photos` (#410).
- **A deleted picture leaves with the last undo step that shows it** (#299, `engine/unshown_pictures.rs`, at every
  overflow of `UndoStack::push`), never earlier: Undo needs it, and a paste of cut photos over the clipboard's budget
  names them by key alone. A new place that names a picture key joins `shown_apart`, or its picture is lost. Keys of
  an opened file (`word/media/...`) never go.
- **A float that finds no rest is held** (a turned picture that moves its own paragraph: `WrapConvergence`), and a
  layout that holds one is made in full, never from the last one (`Reuse::held`).
- **A picture's relationship belongs to the part it stands in** (`media_plan.rs`): the same picture in the body and
  in a header is one file and two rows. An inserted picture nothing shows any more is not written, nor is one of the
  opened file that was deleted (#299, `gone_parts.rs`; `SourcePackage::rows_named` remembers what the text named,
  for its source is not kept). One that nothing named when the file was read stays.
- **A part is a picture because an IMAGE relationship leads to it** (#223), wherever it lies: an embedded object or a
  film in `word/media/` is none. Its name may be escaped in the relationship or in the archive (`target_candidates`).
- **A picture whose file is not in the document** (#225, `TargetMode="External"`) is a frame that names the file:
  `UnsupportedDrawing::LinkedPicture`, its words from `InlineObject::external_picture()`. The address stays in the
  file's own bytes: nothing opens it, no copy carries it. Linked AND in the file, the copy in the file is shown.
- **A drawing is spliced, not rewritten** (`drawing_patch.rs`, `drawing_places.rs`): size, crop, turn, place, wrap,
  in-line <-> floating change only their own elements; the result is re-read before it is used.
- **The description lives in the object's own markup** (`object_props.rs`: `wp:docPr descr`, Word's decorative
  extension) and nowhere else: screen-reader mirror, PDF and HTML read it there.
- **Picture files are read in ONE place, `@nge/core` `readPictures`:** the BYTES say what a file is, every file that
  stays out is named (`reportPasteNotes`), its bounds are the engine's (`the_shell_knows_the_bounds`). Toolbar,
  paste and drop differ only in where the caret goes first. Read first, then post caret and insert in one task.
- **The size of a picture file comes out of the file (#1368, `pictureSize.ts`), and only of one the browser will
  decode:** whole to its end, a JPEG's tables possible and there, a PNG's checksums right (up to 4 MiB). Anything
  else, and every GIF and WebP, is decoded as before, which is what names a damaged file. A new shortcut is compared
  with `createImageBitmap` on DAMAGED files first: believing whatever looked whole put grey fields into the document.
- **A drop** goes to `<FileMenu onDropPictures>`: a document among the files opens, else pictures go in at the
  pointer (`picture-drop.ts` `wayTo`: a header being edited gives way to the text that was dropped on).
- **A photo stands the way it was held (#1097).** What every part means are the STORED pixels: a browser gets a JPEG
  without its EXIF mark (`engine::stored_pixels`; in HTML `browser_style`), and a file that shows a photo without a
  turn shows it as stored, as Word and the PDF do. A photo that is PUT IN (picker, drop, paste) gets its mark as its
  framing (`upright_framing`, in `insert_inline_image_at` and `parse_img`), sized by what is seen (`natural_frame`).
- **What a picture is painted from is decided once, in `engine-wasm/src/foreign_pictures.rs` (#1082):** its own bitmap, a
  PNG copy (TIFF), what a WMF / EMF draws, else a light frame that names the format. The last two are a
  `layout::DrawingBox`, so page and PDF show the same; the document keeps the file. `bitmaps(key, blob)` names what the
  worker decodes: the key, or `<key>#<n>` for a bitmap inside a metafile; the PDF makes those itself (`bitmap_file`).
- **How a picture looks is what its `<pic:spPr>` says (#1338, #869, #942):** `InlineObject::look`, a `Shape` read by the
  reader of shapes, a read-only view like `drawing`; `None` for a plain picture. `ShapeContext::shown_picture`
  (`engine-wasm/src/picture_look.rs`) is the one door from there to the page: shadow, what lies behind, the picture cut to
  its outline, the border AROUND it (measured: 40 pt and 12 pt of border are 64 pt), as a drawing in the picture's own
  turn. The picture keeps its size; the line of text gives the border the room its file asks for, as in Word (#1276,
  `render.md`), and an outline set HERE on a shape asks for its room (#1447,
  `effect_extent::with_outline`: how much is a guess that fits two files of Word;
  a picture's border asks for none yet). HTML reads the same look
  (`border_of`; `corners_of` for the shapes CSS knows). A new wrap, size or crop leaves the look alone (roundtrip 268d).
  Of VML and of a `.doc` it is the border alone (#1376): the stroke of the shape, only when the shape or its type says
  `stroked` (`shape_vml::picture_look`), else the borders of the four sides, as Word 97 to 2003 put them around a picture
  in the line (`parts/picture_border.rs`, for both formats). The model has ONE line for all four sides: a picture with a
  border on some of them has none, which a `.doc` reports (`LegacyContent::PictureBorders`); a `.docx` keeps its bytes.
  Left of the look: the shadow in HTML, the turned border there, the smooth edge of a cut metafile (#1410).
  An `<a:fillRect>` is read as a crop (`schema::drawing::stretched`); a new crop takes its place. The canvas puts a cut
  picture together beside the page (`canvas2d_cut.rs`): the clip of a worker's canvas has no smooth edge.
- **A metafile is played (`layout::metafile`):** `wmf.rs` and `emf.rs` read the records, `canvas.rs` is the ONE device
  behind both (mapping, pens, clip) and keeps marks in the file's own units; `played_metafile.rs` sizes them and sets the
  words in our faces, as long as the file says. A record that is not understood is skipped, a record's bytes end with the
  record, every count has a bound in `mod.rs`; a file that shows nothing keeps its named frame. Fuzz: `metafile_play`.
- **What a bound leaves out of a page is told (#1406 / #1408).** Where a metafile or a chart has more in it than is drawn
  of one, the reader sets `cut_short` on it, at the place that leaves it out, and the reply to the open names it
  (`ReadWarningKind::CutShort`, `read_report::cut_short_warnings`). A new bound on what a page shows sets it too.
- **A tool changes one part of `ImageRect.framing` and sends all of it back, so the list has the DOCUMENT's framing**
  (`InlineObject::framing`), never that of the page: a picture with a look is laid out without its crop, which its drawing
  holds. What turned text (#1061) adds is in `rotation_deg` alone, the turn as it is SEEN: the overlays stand by that one,
  the turn handle sends the difference. `picture_turned_text_tests.rs`; e2e: `picture-border-crop.spec.ts`.
- **Crop mode is the shell's** (`picture-crop-mode.ts`, `CropOverlay`): the engine hears of it once, when it ends.
- **The arrows move a floating picture** (`image-keys.ts` `nudge`); a held key is one undo step (`undo_burst.rs`).
- Roundtrip steps 265 (framing), 267 (description), 268 (wrap). e2e: `picture-{tools,places,wrap,alt-text,drop}`.
- **A shape, a line and a group are turned and mirrored by `SetImageFraming` too** (#1099): `InlineObject::framing()`
  says how it stands, or `None` for what stays upright (text box #166, chart, canvas, SmartArt, another program's
  drawing); `ImageRect.can_turn` is that answer for every tool. A group's turn lies in the frames of its members
  (`Drawing::turns`), so nothing that paints asks for it; `ShapeFrame::carried` / `uncarried` are the one arithmetic.
  An importer that builds a `Drawing` for a group hands it to `into_group`.
- **How a shape or a box is painted is ONE command (#1304): `SetShapeLook`** (`format-docx/src/shape_look.rs`): fill,
  outline, weight, dashes, the space around the text, "Resize shape to fit text" (#1254). It splices the object's own
  bytes, every branch of an `<mc:AlternateContent>`, and reads the view back from them; an object without bytes gets its
  markup first (`drawing_xml`), so there is no second way to write a shape. `ImageRect.look` is what the Shape tab
  checks; it is absent for what is not one shape (a group, a chart), and the tools say so.
- **A new shape is its markup from the first moment (#1305, `format-docx/src/new_shape.rs`):** Word's `<wps:wsp>` with
  its style, the view read back from it. `engine-wasm/src/shape_insert.rs` puts it in front of the text
  (`DocumentTree::new_anchor_at`: a quarter of an inch beside one that stands there) in the body, a cell, a header or a
  footer. Enter on a shape without words (`SplitParagraph` with no place), or a letter typed on it, makes it a text box
  in the same bytes (`with_text`), a step of its own; not a line, a group, a turned one (#166).

## A text box is an object and a story (#167)

Nothing here is measured in Word for the web; it is Word's documented behaviour.

- **Its border is the object, its inside the text** (`picture-frame.ts` `boxPart`: 4 px on either side of the edge; a
  small box keeps half of itself for the text). The inside also covers what lies under the box, so the LAST hit counts:
  `GET_IMAGE_RECTS` lists in painting order, a box in front of what stands in it.
- **What a picture can, it can by the same commands** (`InlineKind::has_frame`): select, move, size, wrap, describe,
  delete. `ImageRect.text_box` only says that the inside is a text. Never a second command for boxes.
- **Out and in are engine commands** (`text_box_object.rs`), so two fast keys are right: `StepOut` (Escape: text, box,
  text around it), `StepIn` (Enter on a selected box; a letter typed on it goes in too). `SelectObject` leads out of the
  edited box, never into another one: a press there posts `PLACE_CARET_AT_POINT` first, as for a picture.
- **The press that selects a floating object also moves it**, past 4 px of travel (`object-grab.ts`: the canvas hands the
  press to the overlay); a finger's does not, it scrolls (#1137, `canHold`). A selected box is held by border strips
  (`image-body-drag--border`), its inside stays the page's.
- **A box that fits its text (Word's "Resize shape to fit text", #163) has ONE height, `text_box_fit.rs`:** the text with
  its last gap, the insets, what the outline takes, to the nearest twip (the arithmetic of Word's own gallery box). A box
  nobody changed keeps the file's height while its text fits in. The model is not touched for it: layout, handles and
  cache keys ask that module, only a save and a copied piece write it down (`with_fitted_boxes`). So it is no undo step
  and no matter of the journal. The hand sets the width alone. None for text that runs up or down or stands in one of
  several shapes. A field in it counts as it is stored: no page is known where the paragraph is measured.
- **A box of a header or footer belongs to it (#162, `engine-wasm/src/band_boxes.rs`).** It is listed, hit and entered only
  while that part is edited, on the page it is edited on; a press beside it and the second Escape lead back into the part.
  `StoryTarget::TextBox::band` says where the box stands: whoever asks "which header?" (its tools, link to previous, page
  numbers, history) asks `StoryTarget::band()`, never the variant. For the shell `BridgeStoryRef.band` and `ImageRect.band`:
  ask `bandOf` (`@nge/core`), never compare an area; `headerFooterZoneAt` gives a box to the part it is anchored in,
  however far it reaches. A NEW box goes into the text or a cell of a table on the page, nowhere else (#1266); the text of one
  in a note (#1252), or in a table inside a table (#1100), cannot be entered (`find_replace::can_enter`).
- Specs list boxes with `textBoxes(page)`; `images(page)` are the pictures and shapes. e2e:
  `text-box-{object,fit,places}.spec.ts`; native: `text_box_{object,fit,places}_tests.rs`, `band_boxes_tests.rs`.

## An object behind the text (#123)

- **A press on a letter over it is the text's, beside the letters it takes the object.** Where letters stand is ONE
  module, `engine-wasm/src/text_over.rs`: each line from its first letter to its last (the spaces between them too, not
  measured in Word), of the body with its notes, of a box's own text, of the header or footer while it is edited.
- The shell decides on a press at once, so it is told the lines (`ImageRect.text_over`, only for an object behind the
  text): `imageAtPoint` passes the object by there, and the overlay of a selected one has holes there
  (`ts/src/input/text-over.ts`). The way into a text box asks the module itself (`text_box_at_point`).
- e2e: `text-around-objects.spec.ts`; native: `text_over_tests.rs`.

## Rules that stood in CLAUDE.md until 2026-12-24

- **Pictures paint from bitmaps the WORKER decodes: those of the pages with a canvas, as large as they are drawn
  (issues #506 / #1179).** Behind every change and every paint it asks `Engine::wanted_pictures()`
  (`engine-wasm/src/page_pictures.rs`), which reads the painted display lists: no bitmap, one of another file
  (`fingerprint`: the engine gives `nge_img_<n>` again after an undone insert), or one too small since the zoom;
  the page in view first. `PictureLoader` (`ts/src/engine/media-decode.ts`, unit-tested) takes ONE file at a time:
  `picture_file` in a turn of the queue, `createImageBitmap` (`resizeQuality: 'high'`) OUTSIDE it,
  `register_picture` in a later turn, so no key waits for a photo. Never decode inside a command.
- **All bitmaps together stay under `MAX_PIXELS`** (64 million, 256 MB); what no page shows goes first, the farthest
  page's before the others' (`close()`). Before a sharper one is there the old one stays. A crop is decoded at the
  size at which its PART is sharp; a file of at most twice the pixels comes as it is; a header's logo is one bitmap.
  PDF, save and clipboard take the file, never the bitmap.
- **`__paintIdle` waits for `EngineClient.picturesPainted()`**, and so does a test that reads pixels
  (`probePagePixels`: the grey placeholder is opaque, `probePageInk` cannot tell it from a picture). A file that does
  not decode is reported once and keeps the placeholder. Vello draws the placeholder for every picture (issue #1).
  e2e: `many-pictures.spec.ts`, `open-pictures-paint.spec.ts`; the photos are made at run time (`many-photos.ts`).
- **An inserted picture is sized by ONE rule: natural size, scaled DOWN to the text area (issue #720).** `InsertImage` used to scale every picture to a fixed 6 in (`FitPage`: 5 in), blowing small ones up. Now `engine::natural_extent_emu` (`engine/src/image_natural.rs`: pixels at 96 dpi, or the density a PNG `pHYs` / JPEG JFIF header declares — header bytes only, bounded by `MAX_PNG_CHUNKS` / `MAX_JPEG_SEGMENTS`) gives the natural size, `DocumentTree::text_area_at(path)` is the ONE "room at this position" (the section's `column_width_pt`, or the INNERMOST table cell's content width — the same `cell_content_twips` `InsertTable` divides for a nested table, #563; paragraph indents do not narrow it), and `engine::shrink_to_fit` only ever shrinks (`FitPage` = width + the page's content height, what one gets unless one chooses: `PICTURE_FIT`, #1198; `FitWidth` = width; `Original` = no shrink); `fit_extent_within_bound` (#459) still runs last. Never add a second "available width" computation or a fixed picture width. e2e: `image-insert-size.spec.ts` (real file input, `GET_IMAGE_RECTS` `width_emu`); native: `engine-wasm/src/image_fit_tests.rs`.
- **A selected picture is an OBJECT selection that replaces the caret, and the ENGINE holds it (issues #554 / #1024; clean-room memo `onlyoffice-cursor-memo.md` §9).** `Command::SelectObject { path, at }` (a click, Tab) selects exactly its U+FFFC with the kind `Object`, so no button, key, copy or link is told about a picture (`.claude/rules/saving-and-carets.md`): what is typed or put in goes behind it (`CommandMeta::inserts`) and the picture is KEPT, Enter splits behind it so it stays on its line (issue #780: Word for the web, oracle epic #733 K1-K3, verified live; "behind" is the LOGICAL end whatever the paragraph direction, only the arrows are visual); formatting is about its paragraph and leaves it selected; Delete / Backspace take it alone, one undo step, and Undo selects it again. The page shows it: `ts/src/state/object-selection.ts`, `store.selectedImage()`, `CaretOverlay` hidden meanwhile. `ts/src/input/image-keys.ts` (`planImageKey` pure + unit-tested) knows only the keys that do something on the page: the arrows move a FLOATING picture (#853); issue #789 (Word for the web, 2026-12-24): Tab / Shift+Tab select the next / previous picture of the same story in DOCUMENT order and insert nothing (`adjacentPicture` + the store's `stepSelectedImage`: it scrolls the picture into view, stays put at the ends, and grows the lazy layout while `PAINTED.image_count` says pictures are not listed yet), PageUp / PageDown scroll `.editor-viewport` and keep the picture selected. Ctrl+Alt+5 (Word's key, #1453; `edit-shortcuts.ts`) selects the one nearest to the caret, the way to an object that stands in no line (`selectNearestImage`). Every other key that moves is the engine's (#1388, `saving-and-carets.md`: Shift and an arrow select a picture of the line, Left / Right leave it on their side, Escape does nothing in a line of the body, `do_step_out`). A paste REPLACES the selected picture, as one undo step (an empty clipboard changes nothing, nor does a plain paste whose every character the text door drops, over any selection: `do_paste_plain`), and so does Insert > Image, also over a picture that was only just put in (#965, Word for the web, 2026-12-25). Pasted picture files say that they are (`InsertImage.pasted`): over a shape, a chart, a text box or a picture that floats the Insert button puts one behind it, a paste replaces those too. A click on a picture of another text box or of the edited header enters its story first (`pointer.ts` `pressPicture`). Issue #573 — the pictures of the header / footer being EDITED are objects the same way (memo §2: only the active story's drawing layer is hit-tested): `GET_IMAGE_RECTS` lists them only while their part is the active story (anchor page, `ImageRect.story_area` `Header` / `Footer` + `story_rid` = the part, `story` empty, `path` rooted in the part); `RESIZE_IMAGE` / `MOVE_IMAGE` / `SET_IMAGE_WRAP` with an empty `story` address the part (in notes too since #853); `pictureHittable` keeps header pictures inert from the body and body pictures inert from the header, and `pointer.ts` resolves a press on the active part's picture BEFORE the band-zone gate (a header drawing that reaches below the band still selects); a double-click on a body picture from the header exits AND selects it. e2e: `picture-selected-commands.spec.ts`, `text-cursor-matrix.spec.ts` row 11, `image-selection-flows.spec.ts`. `image-insert-keys.spec.ts` parks the caret at the top of the document before clicking the picture (a caret left right after the insert makes Backspace pass by accident); its #780 block is the K1-K3 matrix through real keys plus a click + letter + Enter burst. The text `documentText` reads leaves pictures out (#579), so a spec that asserts WHERE a picture sits uses `textWithPictures` (`ts/e2e/helpers/images.ts`: the sentinel put back from `GET_IMAGE_RECTS` `path` + `at`); both read by Ctrl+A, which ends a picture selection.
- **A formula is an inline object like a picture, set by us and saved as it came (issue #858).** `<m:oMath>` / `<m:oMathPara>` used to show as nothing. `format-docx` `parts::omml` reads it into `engine::math::MathFormula` (`InlineKind::Math`: one U+FFFC, one caret stop on each side), `layout::math` sets it by The TeXbook, MathML Core and the font's OpenType `MATH` table, every painter gets glyph runs and rectangles, and the writer replays the element's bytes. `MathFormula::linear_text` is its plain text, its `role="math"` label (`A11yObjectKind::Math`) and its text in the PDF. The face (`fonts.json` `math`, DejaVu Math TeX Gyre) loads for a document's first formula, never at boot (`Event::MathFontWanted`, ahead of the reply → the font registry, which counts it among the loads an export waits for). Rules: `render.md` and `docx.md`, "Formulas". Typing in it: `equations.md` (#898); finer layout #899. e2e: `formulas.spec.ts`.
- **Shapes, lines, groups and VML are drawings, not grey boxes (issue #856).** `InlineObject::drawing` (`engine::Drawing`, read from DrawingML, VML and a SmartArt's drawing part) is a read-only view beside the source bytes; layout lowers it to one `layout::DrawingBox` of path / picture / text items that all three painters read (`.claude/rules/render.md` "Shapes and vector drawings", reader rules in `docx.md`). For the shell a shape IS a picture without a blob: it is in `GET_IMAGE_RECTS` with an empty media key, so selection, handles, keys, wrap, delete and undo are the picture's. A resize, a drag or a new wrap is saved in the object's own markup, VML included (`docx.md`, #941). A copied shape pastes as one (#968, `.claude/rules/clipboard-and-links.md`). Golden `shapes` (the worker packs the text fixture itself, `ts/src/harness/stored-zip.ts`); e2e: `shapes.spec.ts`.
