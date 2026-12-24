---
description: When a document counts as saved, and where a command acts that names no place.
paths:
  - "packages/ui/src/{saveFlow,fileAccess,openFile,FileMenu,leaveDocument,documentRows,documentSaves}*"
  - "ts/src/state/object-selection*"
  - "ts/src/input/**"
  - "ts/src/engine/{engine-client,clean-state}*"
  - "crates/engine-wasm/src/{live_place,object_selection}*"
  - "crates/bridge/src/meta.rs"
---

# Saving

- **Saved = the file is written (#895).** The document is marked as saved in ONE place, behind the writer's `close()` (`packages/ui/src/saveFlow.ts`), up to the last edit those bytes hold: typing during a save leaves it unsaved. A cancelled box, a refused permission, a full disk: not saved, a sentence says why, and New / Close / Open keep the document.
- **The browser's box and its permission question first, the engine second:** both need a click or key a few seconds old at most. The document's file is set in the task of the open's reply, never later.
- A `.doc`, `.txt`, `.html` or encrypted source has no file to write back into: Save asks for a place. So does the first Save after a recovery that lost anything.
- **A download proves nothing (#1022):** it counts as saved, the client remembers the doubt, and the replaced session is set aside so that the banner offers it once.
- One refusal, one voice: a command whose control explains the refusal is in `errorOwners.ts`. A PDF export waits for the fonts the document needs, says so when that takes long (#1025), and names the characters no font has.
- What a pane lists from the document goes through `documentRows.ts`: empty in the task in which another document comes (#960).
- Specs: `useDisk` (`ts/e2e/helpers/disk.ts`) is the File System Access API, which `playwright.config.ts` switches off for every other spec (nothing can drive the real boxes).

# Commands that go where the user is

- **A control never sends a position (#964, #1048).** The shell's selection is one reply behind. `at` / `range` stay out of the command and the engine takes its own place when the command's turn comes: `engine-wasm/src/live_place.rs`, one function per kind of place. The facade does not read the selection. An explicit place is for API callers. Such a command reads no layout and is journalled as sent.
- **Which paragraphs a selection reaches (#901):** one that ends at the very start of a paragraph does not reach it. Ctrl+Space at a bare caret changes nothing (#902).
- **A selected picture, shape, chart or line is a selection of its own kind (#1024, #903):** `SelectionKind::Object`, exactly its U+FFFC, made by `SelectObject` and by the insert itself (`inserted: true`: a paste follows it instead of taking its place). No control asks whether a picture is selected.
  - What puts something in is marked `.inserts()` in `bridge::meta`; the dispatcher (`object_before`) moves the caret behind the object before any gate asks for the place. A new insert needs that mark, a row in `INSERTS` (`ts/e2e/helpers/inserts.ts`) and one in `object_selection_tests.rs`; a bridge test fails without the mark.
  - Everything else is about the object. A rule for "part of a paragraph's text" does not count a picture alone (`is_one_object`): a heading goes to its paragraph.
  - `object_after` keeps it selected through formatting and through a refusal, and Undo selects what it brings back.
- **The page only shows it:** `ts/src/state/object-selection.ts` (no DOM, unit-tested). A click shows at once; a command that moves the selection hides the handles in the task that posts it; an answer to an older command changes nothing. `image-keys.ts` holds the few keys that mean something else on a picture. Every other key goes its ordinary way.
- A spec that reads the text with Ctrl+A (`documentText`, `textWithPictures`) ends a picture selection: read the saved file instead (`helpers/outline.ts`).
