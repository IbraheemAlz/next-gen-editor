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
---

# Picture rules

- **`width_emu` / `height_emu` are the frame BEFORE it is turned** (`<wp:extent>`); mirror first, then turn
  clockwise. What a turned picture covers is computed where it is needed (`render.md`, "Picture frames").
- **One command per look, addressed like `ResizeImage`** (`path` + `at` + `story`): `SetImageFraming` crops, turns,
  mirrors, sizes and places in ONE undo step, `SetImageAltText` describes. The way in is `resolve_story_image` +
  `commit_image_edit` (`picture_commands.rs`): body, cells, headers, footers, notes, text boxes; nothing changed =
  no step; no picture there = `NoSuchTarget`. What a crop leaves of a picture stays where it was.
- **Putting pictures in is typing** (`picture_insert.rs`): `InsertImage` without `at` goes where the ENGINE's caret
  is, in place of a selection, in any story, recorded in review mode; `more` = further ones, one step for all.
  Too many or too heavy: refused as a whole (`MAX_PICTURES`, `MAX_DOCUMENT_PICTURES`).
- **No edit copies a picture's bytes** (#1059): the map is `Shared`, a blob `engine::media::SharedBytes`.
- **A float that finds no rest is held** (a turned picture that moves its own paragraph: `WrapConvergence`), and a
  layout that holds one is made in full, never from the last one (`Reuse::held`).
- **A picture's relationship belongs to the part it stands in** (`media_plan.rs`): the same picture in the body and
  in a header is one file and two rows. An inserted picture nothing shows any more is not written.
- **A drawing is spliced, not rewritten** (`drawing_patch.rs`, `drawing_places.rs`): size, crop, turn, place, wrap,
  in-line <-> floating change only their own elements; the result is re-read before it is used.
- **The description lives in the object's own markup** (`object_props.rs`: `wp:docPr descr`, Word's decorative
  extension) and nowhere else: screen-reader mirror, PDF and HTML read it there.
- **Picture files are read in ONE place, `@nge/core` `readPictures`:** the BYTES say what a file is, every file that
  stays out is named (`reportPasteNotes`), its bounds are the engine's (`the_shell_knows_the_bounds`). Toolbar,
  paste and drop differ only in where the caret goes first. Read first, then post caret and insert in one task.
- **A drop** goes to `<FileMenu onDropPictures>`: a document among the files opens, else pictures go in at the
  pointer (`picture-drop.ts` `wayTo`: a header being edited gives way to the text that was dropped on).
- **Crop mode is the shell's** (`picture-crop-mode.ts`, `CropOverlay`): the engine hears of it once, when it ends.
- **The arrows move a floating picture** (`image-keys.ts` `nudge`); a held key is one undo step (`undo_burst.rs`).
- Roundtrip steps 265 (framing), 267 (description). e2e: `picture-{tools,places,alt-text,drop}`.
