---
description: When a document counts as saved, and where a command acts that names no place.
paths:
  - "packages/ui/src/{saveFlow,fileAccess,openFile,FileMenu,FilePasswordDialog,filePassword,leaveDocument,documentRows,documentSaves}*"
  - "ts/src/state/object-selection*"
  - "ts/src/input/**"
  - "ts/src/engine/{engine-client,clean-state}*"
  - "crates/engine-wasm/src/{live_place,object_selection}*"
  - "crates/bridge/src/meta.rs"
  - "ts/src/components/**"
  - "crates/engine-wasm/src/**"
  - "crates/engine/src/range_*"
  - "packages/core/src/caret*"
  - "packages/core/src/createCaretReveal*"
---

# Saving

- **Saved = the file is written (#895).** The document is marked as saved in ONE place, behind the writer's `close()` (`packages/ui/src/saveFlow.ts`), up to the last edit those bytes hold: typing during a save leaves it unsaved. A cancelled box, a refused permission, a full disk: not saved, a sentence says why, and New / Close / Open keep the document.
- **The browser's box and its permission question first, the engine second:** both need a click or key a few seconds old at most. The document's file is set in the task of the open's reply, never later.
- **Save never replaces, unasked, a file somebody else changed (#1058).** `saveFlow.ts` compares it with the version this window last read or wrote, before the engine is asked and again right before `close()`; `fileVersion.ts` says what a change is (size, stamp, and the content where a stamp proves nothing). "Replace" is an answer about the version that was seen: a later change asks again. A new way into a file goes through that flow, never through a handle of its own.
- Tabs with one file tell each other over a `BroadcastChannel` (`openFiles.ts`, notice `open-elsewhere`). They compare the browser's handles: a name proves nothing.
- A question a save asks hides the one it was asked from (`leaveReason` in `FileMenu.tsx`; the box for a password as well): two open `Dialog`s share Escape and the title's id.
- A `.doc`, `.txt` or `.html` source has no file to write back into: Save asks for a place. So does the first Save after a recovery that lost anything.
- **A file with a password keeps it (#445, #582).** The engine holds the password (`engine-wasm/src/file_password.rs`) from the command that opened the file or set it. Every `.docx` it hands out is encrypted then (AES-256, SHA-512, new keys each time: `format-docx/src/opc/encrypt.rs`) and goes back into its own file; when nobody knows the password any more the save is refused and asks for it. File > "Encrypt with password" sets, changes and removes it, for the file from the next save on. Exports (PDF, HTML, text) have none. No password in a log, an error, a sample or a test's output.
- **A download proves nothing (#1022):** it counts as saved, the client remembers the doubt, and the replaced session is set aside so that the banner offers it once.
- One refusal, one voice: a command whose control explains the refusal is in `errorOwners.ts`. A PDF export waits for the fonts the document needs, says so when that takes long (#1025), and names the characters no font has.
- What a pane lists from the document goes through `documentRows.ts`: empty in the task in which another document comes (#960).
- Specs: `useDisk` (`ts/e2e/helpers/disk.ts`) is the File System Access API, which `playwright.config.ts` switches off for every other spec (nothing can drive the real boxes). `useRealFiles` (`helpers/real-files.ts`) has the browser's own handles instead, for what Chrome itself does: stamps, a file that is gone, one file in two tabs.

# Commands that go where the user is

- **A control never sends a position (#964, #1048).** The shell's selection is one reply behind. `at` / `range` stay out of the command and the engine takes its own place when the command's turn comes: `engine-wasm/src/live_place.rs`, one function per kind of place. The facade does not read the selection. An explicit place is for API callers. Such a command reads no layout and is journalled as sent.
- **Which paragraphs a selection reaches (#901):** one that ends at the very start of a paragraph does not reach it. Ctrl+Space at a bare caret changes nothing (#902).
- **A selected picture, shape, chart or line is a selection of its own kind (#1024, #903):** `SelectionKind::Object`, exactly its U+FFFC, made by `SelectObject` and by the insert itself (`inserted: true`: a paste follows it instead of taking its place). No control asks whether a picture is selected.
  - What puts something in is marked `.inserts()` in `bridge::meta`; the dispatcher (`object_before`) moves the caret behind the object before any gate asks for the place. A new insert needs that mark, a row in `INSERTS` (`ts/e2e/helpers/inserts.ts`) and one in `object_selection_tests.rs`; a bridge test fails without the mark.
  - Everything else is about the object. A rule for "part of a paragraph's text" does not count a picture alone (`is_one_object`): a heading goes to its paragraph.
  - `object_after` keeps it selected through formatting and through a refusal, and Undo selects what it brings back.
- **The page only shows it:** `ts/src/state/object-selection.ts` (no DOM, unit-tested). A click shows at once; a command that moves the selection hides the handles in the task that posts it; an answer to an older command changes nothing. `image-keys.ts` holds the few keys that mean something else on a picture. Every other key goes its ordinary way.
- A spec that reads the text with Ctrl+A (`documentText`, `textWithPictures`) ends a picture selection: read the saved file instead (`helpers/outline.ts`).

## Rules that stood in CLAUDE.md until 2026-12-24

- **A click resolves its CELL first, then its line by HIT BAND (issues #568 / #572, clean-room memo §2).** `nearest_line` — the ONE resolution behind `HitTest`, `PlaceCaretAtPoint`, `ExtendSelectionToPoint`, `SelectWordAt` / `SelectParagraphAt` / `SelectCellAt` — first keeps only the lines of the innermost table cell whose border box holds the point (`LineGeom::cells`, outermost first, one per `Cell` path step; a vMerge restart cell spans its merge, a `<w:bidiVisual>` table is already mirrored), so a click in the empty part of a short cell never lands in its taller neighbour; then it ranks by the line's vertical HIT band (`band_top..band_bottom`): a paragraph owns its applied space-before / space-after, a cell's first / last line the cell space above / below its text (`block_hit_claims`: claims never cross the column neighbour's box, the upper block's space-after served first), then x over the line's hit rectangle — a body paragraph's is its COLUMN (its box), not the page width. Never add a second click resolver in `pointer.ts` or beside it. Specs: `click_hit_tests.rs`, `ts/e2e/click-hit-test.spec.ts`.
- **A point past a line's ink is its LOGICAL end, never the nearest slot (issue #553).** In a mixed-direction line the visually outermost caret slot is not an end of the text (an LTR paragraph ending in an RTL run has that run's logical START at its right edge), so `hit_test_geom` resolves an `x` at or beyond the outermost slots through `line_edge_at` from the paragraph's base direction alone (`LineGeom::rtl`): right of an LTR line / left of an RTL one = `end_byte`, the other side = `start_byte`; single-direction lines are unchanged. `SelectWordAt` does not probe the nearest SLOT either (a slot sits between two characters, so the right half of a word's last letter selected the space after it): `word_target_geom` picks the CHARACTER under the pointer (`char_start_under_x`, adjacent stops of one run, smaller byte) and, past a line's end, that line's last word (`word_probe_offset` skips trailing whitespace). The boundary itself is still the whitespace classifier `Paragraph::word_bounds` (offset = the character to its right; not yet UAX #29, see `UX_BEHAVIOR_SPEC.md`). Word motion (`step_word_left/right`) was already purely logical. Specs: `word_select_tests.rs`, `ts/e2e/word-select-bidi.spec.ts`.
- **The caret's line is ONE resolution (epic #555, memo §1/§4).** A caret at a wrap point (line k's `end_byte` == line k+1's `start_byte`) lies on two lines; `caret_line(geom, pos, hint)` picks one with the engine's `caret_line_hint` (`LineHint::Following` = the start of the next line, the default; `Preceding` = the end of its own line). Only geometry sets it: `PlaceCaretAtPoint` / `ExtendSelectionToPoint` from the line hit, Up / Down / PageUp / PageDown from the line landed on, End (`Preceding`), Home (`Following`); `apply` resets it for every other `moves_selection` command. The caret rect, the vertical walk, `line_home` / `line_end` and `page_step` resolve the current line through it — never a bare `.find(start..=end)`. Vertical moves land only on lines `reachable_at_x(geom, ideal_x)` (inside a table: the cell of each row nearest to the sticky x, at every nesting level), so a taller neighbour cell is never "the next line" (a click needs no x-only probe: it resolves the cell under the POINT by its border box, #568, see the click bullet above). With a selection, Left / Right only collapse it (to its end when the press is logically forward after the RTL flip). Undo / Redo restore the selection around the step (`Engine::undo_carets`, keyed by `UndoStack::current_step()` ids, recorded by `apply`); Enter in an empty list item outdents / leaves the list (`empty_list_item_exit`). Specs: `nav_cursor_tests.rs`, `ts/e2e/nav-cursor-matrix.spec.ts`.
- **Up and Down follow the text through the columns of a page (epic #555 row 40).** Every body line knows its column (`LineGeom::column`, from `PageBox::column_of`), and the order of the text is page, section on the page, column: `line_columns::next_line` takes the caret's own column first, at its end the next one, and keeps the sticky x as far from the column's leading edge. A page step stays in the column under the caret. Native: `line_columns_tests.rs`; e2e: `column-arrow-keys.spec.ts`.
- **As many PageUp as PageDown end where they began (#1032).** A step lands on a LINE, so steps counted from line to line drift. `lazy_nav::PageRun` counts them from the depth the run began at; `apply` ends the run at every other command that moves the selection, and it starts anew at the ends of the text. Native: `page_run_tests.rs`; e2e: `page-keys-cancel.spec.ts`.
- **`HiddenInput`** (`components/HiddenInput.tsx`): the `<textarea>` is the OS text-input citizen. `beforeinput` → engine commands; IME via `Begin`/`Update`/`EndComposition`, committed on end, with an inline underlined on-canvas preview during composition (shipped in Phase 5, see below); native `copy`/`cut`/`paste` events → the async `navigator.clipboard`. It tracks the caret so IME popups anchor, and refocuses on `pointerup` — a canvas click blurs focus to `<body>` first. Issue #650 — the async cut deletes what it COPIED, never the live selection after the awaited clipboard write: `planCutDelete` compares `EngineClient.sentWrites` (selection-moving / document-changing commands POSTED, + generation) at the copy and at the delete — nothing posted → `DELETE_AT_CARET`; only the selection moved → `DELETE_RANGE` of `CLIPBOARD_PAYLOAD.range` (the copied linear BODY range; absent for a story / cell rectangle); otherwise nothing is deleted (`CutNotDeletedError`, a UI message). e2e: `cut-selection-race.spec.ts` (the `'CUT'` burst step).
- **What the browser asks of the text input is done or refused in words (issues #673 / #675).** `input/input-types.ts` `planInput` maps every `beforeinput` type; one the engine cannot do gets a sentence, never silence. Every command of a key is posted through `input/post-order.ts`: a paste takes its place in the order with the key and posts there when its data is read, what is typed meanwhile comes behind it (2 s at most). Ctrl+V and Ctrl+Shift+V stay the browser's: its `paste` event brings the data along and asks for no permission.
- **An IME commit belongs to the story it was composed in (issues #663 / #727 / #728, clean-room memo §10).** A click ends a composition by blurring the textarea, so the click's command reaches the engine BEFORE the `EndComposition` the browser's `compositionend` posts. `CompositionOrigin` records the selection / story the composition started from and `Engine::commit_composition_with` commits there (the live selection stays where the click put it). Every command that switches `active_story` (the `PlaceCaretAtPoint` text-box / note routers, `EnterHeaderFooter`, `ExitHeaderFooter`, `InsertFootnote` / `InsertEndnote` / `InsertTextBox`) first calls `Engine::flush_composition_for_story_switch` — right before the switch, after everything that can refuse the command: the composition commits in its own story (protection gate included, one undo step) and `composition_flushed` makes the trailing `UpdateComposition` / `EndComposition` no-ops. A new story-switch path must call it too. Every end of a composition goes through `Engine::take_composition` (the handler, the protection gate's refusal and the form-field edits the gate performs itself, `perform_form_edit`), never a bare `composition.take()`. Specs: `text_cursor_tests.rs`, `ts/e2e/text-cursor-matrix.spec.ts` row 37.
- **Undo / Redo keep the open story, never another one (issues #715 / #787).** The undo stack is shared with the body, so a step can move the section of the open header or the anchor of the open text box. `Engine::story_history` reads what is needed off the tree the step LEAVES, and `story_validity_guard` maps the story to the one it goes to: `engine::section_after_history_step`, `engine::text_box_after_history_step` (the step is one change of the block list; a box inside it is found by its content, #787). What cannot be mapped goes back to the body. A new story addressed by a body position needs its arm there. Specs: `hf_story_history_tests.rs`, `text_box_history_tests.rs`; e2e: `hf-undo-section.spec.ts`, `text-box-undo.spec.ts`.
- **A composition looks like its commit (issue #1008).** The composed text has the formatting it is about to get (`composition_style`: the replaced text's, else what typing there produces, with formatting armed for typing on top) through the one style fold; never read the run's own attributes for it. Outside tables the paragraph's layout splices it in (`composition_preview`); a table is laid out from its content, so for a cell the layout runs on the document the commit would make (`Engine::with_cell_composition`). `Engine::typed_over` is the one edit behind typing, the commit and that preview. Specs: `composition_style_tests.rs` (every line and glyph before the commit = after it).
- **The caret is the TEXT's height, not the line box's (issue #557, clean-room memo §11).** `caret_rect_geom` hangs it off the line's baseline (`LineGeom::baseline`): top = baseline − the caret run's ascent (raised by its sub / superscript shift), height = that run's ascent + descent (`RunGeom::caret`, measured in the geometry walk from the face the line pitch uses — `metrics_font`, else the run's face — via `LineMetrics::caret_extents`, no line gap); at a same-x style seam the run on the LEFT wins (`caret_slot`). A runless line (empty paragraph, doubled soft break) takes the paragraph MARK's extent (`Engine::caret_mark_extents` → `mark_line_metrics`, the one resolution `mark_line_extents` also sizes that line with). Selection rects keep the full line box. `CaretOverlay` only converts to page-local CSS px, draws in `attrs_at_caret.color` and restarts its blink on every caret update; the reveal (`createCaretReveal`) fires only when the caret MOVED (`caretMoved`: another rect or story, or an edit — a no-move key keeps a scrolled view). A new document answers `DOCUMENT_LOADED`, not `SELECTION_CHANGED`, so the worker broadcasts `Engine::selection_event()` after one (else the overlay keeps the previous document's caret). e2e: `caret-extent.spec.ts`.
- **No caret is drawn inside what is selected** (Google Docs, Word for the web, measured 2026-12-24): the overlay keeps the caret's place and hides it while the selection has rectangles (`caret--selecting`). A selection that shows nothing (the end of an empty paragraph) keeps it.
- **The overlay draws ONE caret write per frame; a vertical move writes at once (issue #559, memo §11).** The engine store owns the only scheduler (`ts/src/components/caret-frame.ts`, `createCaretFrameScheduler`, unit-tested with a hand-driven clock) between `SELECTION_CHANGED` and what the `CaretOverlay`s draw: `store.caret` stays the engine's latest rect (IME anchoring, the reveal, the toolbar), `store.overlayCaret` is the rect applied by the newest rAF callback — a burst of replies is one `.caret` style write and one blink restart per frame, a hidden tab is served by a 100 ms timer (`createCaretReveal`'s fallback), and `applyCaretAtOnce` (the ONE policy, `caret-frame.ts`) applies a reply in the task that delivers it — superseding any waiting value — when it answers a vertical `MOVE_CARET` (Up / Down / PageUp / PageDown, flagged by `client.onCommandReply` which runs before the fan-out), when no caret is drawn (a picture is object-selected or a #506 hold is pending: its release is a microtask AFTER the fan-out and must not reveal the previous rect), or when the caret entered / left a story (the band overlay switches in that task). The e2e helper `settle()` therefore also waits two animation frames: a spec that reads `.caret` after a worker round-trip sees the applied rect. A new path that moves the caret must go through `store.overlayCaret`, never restyle `.caret` itself. e2e: `caret-frame-coalesce.spec.ts` (an in-page `MutationObserver` + rAF frame counter; shown to fail with every push immediate, and with vertical pushes deferred).
- **A collapsed Backspace / Delete has ONE planner for the body and every story (issue #565).** `Engine::collapsed_delete_plan(doc, caret, forward, by_word, tracking)` resolves the step over whichever tree it is handed (`delete_target_in` — the caret's own paragraph, the `doc_paragraph_neighbor` document-order walk, the row 20 word classes, field widening) and answers `Nothing` / `Range` / `SelectField` (#570: a step reaching into a field selects it first) / `EnterNextTable` / `RemoveAboveTable` (#555 row 28, Word for the web 2026-12-23: a step that leaves the caret's container deletes nothing; Delete at the end of a non-empty paragraph before a table moves the caret to the start of its first cell, no edit and no undo step; only an EMPTY paragraph there is removed — recorded in review mode, never across a section break — and the caret goes to the END of the paragraph above it, else to the first cell: #756, `DocumentTree::remove_empty_paragraph_above_table`); `do_delete_at_caret` applies it to `undo.current()` and `story_delete_at_caret` to the story's synthetic tree (it used to address `bpos_top(top_idx, …)`, the TABLE for a caret in a header / footer cell, so the range straddled two containers and nothing was removed). Issue #776 — Backspace is finer than the caret: it takes ONE combining mark (`Mn` / `Me`: a haraka, a Hebrew point, a combining accent) and leaves the letter; a ZWNJ, or a ZWJ that joins no two emoji, goes alone the same way (#811) (`engine::Paragraph::backspace_offset`, module `backspace`, which also lists what stays whole: emoji sequences, variation selectors, the U+FFFC sentinel); arrows, forward Delete and Ctrl+Backspace keep whole clusters / words (`prev_offset` / `next_offset`). Tracked text edits work the same in every story (#368, `.claude/rules/docx.md` "Tracked changes in every story"), and so does paragraph formatting. e2e: `story-table-delete.spec.ts`, `backspace-combining-mark.spec.ts`; native: `story_delete_tests.rs`, `backspace_mark_tests.rs`.
- **A caret reveal placed by estimate is repeated (issue #845).** A jump past the laid-out pages is answered before the new page cards are mounted, and every card's rounding (~0.45 px) makes the extrapolated place wrong (34 px at page 76, a page in a long book). The host's `caretBox` sets `ViewBox.estimated` while the caret's own card is missing (`shellCaretBox`), and `createCaretReveal` looks again after each paint until it is not, standing down for a later user scroll as always.
- **An undo step is a BURST, not a keystroke (issue #774, oracle H1).** Consecutive `InsertText` at the advancing caret (and, separately, consecutive collapsed `DeleteAtCaret` of one direction / unit) in the same story amend the step the burst's first keystroke pushed (`UndoStack::coalesce_next_push`), so one Ctrl+Z takes the burst (caret back at its start, Redo at its end — `Engine::undo_carets`) and the depth bound counts steps. ONE rule, `engine-wasm/src/undo_burst.rs`, decided in `apply`: any other logged command that changes the document or moves the selection ends the burst (a click, arrows, Enter, paste, formatting, an IME composition, undo / redo); view commands and read-backs do not. No word / pause split (the oracle showed none), and no clock: grouping is a pure function of the logged commands and is judged by what the command did to the undo stack, not by its reply (a replayed command answers `NotReady`), so `Command::Recover` rebuilds the same steps; the snapshot persists the undo window's carets with the open burst (`EngineSnapshotV1::undo_carets`). `SELECTION_CHANGED.undo_depth` therefore no longer moves per keystroke — "the document changed" is `document_revision`. e2e: `undo-typing-burst.spec.ts`.
- **A range command reaches every paragraph of the range (issue #509).** Character
  and paragraph formatting over a logical range resolve the range ONCE, through
  `DocumentTree::range_targets` (document order, any depth: cells row by row,
  nested tables, a body -> table boundary; vMerge-continue cells skipped; the
  first paragraph from the start offset, the last up to the end offset, the rest
  whole; wire block indices clipped to what exists, #422) or, for a
  `TABLE_CELLS` selection, `cell_rect_targets` (the RECTANGLE, never the
  document-order range between the corners). `apply_style` / `tracked_format_change`
  and the eleven paragraph-level range commands (alignment, direction, indent,
  style, tab stops, line spacing, shading, borders, list toggle / level / clear) all
  go through it and `mutate_changed_paragraphs_in_top` (each top-level block cloned
  once, so a 5 000-cell table is not 5 000 table clones; issue #783 — through
  `mutate_format_in_top`, which keeps only the paragraphs whose formatting
  changed (`same_format`) and puts the others back source bytes included, so a
  command that sets what is already there answers `None` from its
  `try_*` form: no undo step, no `mutation_seq` move, nothing dirtied); never grow a new
  `same_parent` / first-paragraph-only fallback. engine-wasm owns the rectangle:
  `Engine::format_targets_in` (character formatting, `attrs_mixed_over`, the
  `ToggleFormatting` state `range_flags`: all on -> clear, else set) and
  `format_pieces` / `fold_pieces` (a paragraph-level command folded over one range
  per selected cell, in every story: `format_story_paragraphs`, #904); a range that is not the live selection's
  stays linear.
  **A covered paragraph MARK takes character formatting too (issue #489,
  `RangeTarget::mark`).** A mark is covered when the range runs PAST its paragraph's
  end (every paragraph but the last of a linear range), and for every paragraph of
  a rectangle. The last paragraph's mark is covered too when the selection includes
  it: Select All, a triple-click or a drag by paragraphs (`SelectParagraphAt`,
  `SelectUnitsInPage { unit: Paragraph }` — both through `select_unit_range`), a
  cell selection (`SelectCellAt`), and, over a paragraph from its first letter on, a
  drag or Shift+click that ends behind the text, Shift+End and Ctrl+Shift+End (#608,
  `mark_selection.rs`: half a mark's width, not measured in Word). The model has no
  caret position after a mark,
  so those commands record it (`Engine::mark_selection`, dropped by `apply` once the selection
  changes) and `format_targets_in` asks `range_targets_with_end_mark`. A range
  that stops at the last character leaves the mark. A mark selected ALONE (Select All in
  an empty document, a triple-click on an empty line: start == end) takes formatting at
  once; only at a bare caret does it wait for the text: a command that arms at a caret asks
  `Engine::holds_mark_alone` first. The mark's face sizes the last
  line (`mark_line_metrics`), so "Ctrl+A -> 8 pt" shrinks every line, and an
  emptied paragraph types with it (#293). Readers (`attrs_mixed_over`,
  `range_flags`) still sample a mark only for a paragraph with no text. Review
  mode records the mark's change too (issue #372: one `FormatChange` per mark in
  `mark_revisions`, written as the mark's `<w:rPrChange>` — see `docx.md`). The
  writer adds the mark's `<w:rPr>` as a pure insertion (`tools/roundtrip` step 66).
  e2e: `mark-format.spec.ts` and `mark-selection.spec.ts` read line heights off the
  selection overlay. List
  markers are stamped over the same deep walk (`visit_rendered_paragraphs` /
  `rendered_paragraphs_mut`, also the `.docx` reader's `resolve_markers_blocks`):
  a numId counts in document order through cells; a marker stamp is derived state
  and never dirties a table. Stories resolve the same way
  (`format_story_paragraphs`).
- **Deleting / copying a range reaches every paragraph too (issue #561).** Every
  untracked selection delete (Delete / Backspace, typing / pasting / Enter / IME
  over a selection, `DeleteRange`, `ReplaceRange`, body and stories) goes through
  `Engine::delete_range_in` -> `DocumentTree::delete_range_at`
  (`engine/src/range_delete.rs`): no paragraph merges across a cell boundary
  (memo §7); a range whose ends lie in different containers snaps to WHOLE ROWS
  of every table it enters (#615, `DocumentTree::snap_range_to_rows`;
  `Engine::store_selection` is the one normalisation and keeps the placed ends for
  Shift-extension) — Delete and every replace (typing, a paste, Enter,
  an IME commit: #756) CLEAR those rows (cells keep one paragraph, rows
  stay), Backspace / Cut REMOVE them (`RowDelete`, chosen in
  `row_delete_for_key`; every replace starts from `Engine::replace_base`), and
  a body paragraph covered from its start goes with its mark; a reached cell stays and loses the covered text, a row / table the
  range covers WHOLE is removed (memo §6), and the replacement is inserted where
  the range's START landed (it may have been inside a removed nested table — never
  reuse the old `start`). A live `TABLE_CELLS` rectangle clears its cells
  (`clear_cell_rect`) unless it is a Tab / `SelectCellAt` cell span
  (`is_cell_content_span`). Issue #757 — a rectangle over EVERY cell is the table:
  the Backspace key (and Cut, sent as one) deletes it (`Engine::delete_selection_in`
  -> `DocumentTree::delete_whole_table`, tracked: `tracked_delete_whole_table`);
  Delete and a replace still clear it, a whole row is cleared by both keys. The rectangle is
  GRID columns in every walk (`clear_cell_rect` like `cell_rect_targets`, #810).
  **The three clipboard flavours read ONE target list (issue #617).**
  `do_get_selection_as_clipboard` resolves `Engine::format_targets_in` once:
  `text/plain` is `targets_plain_text` over it (cells `\t`, rows `\n`), and both
  rich flavours are written from `DocumentTree::slice_targets`
  (`engine/src/range_slice.rs`): the innermost container's covered blocks, a table
  entered from outside by its WHOLE rows (every grid column), a range inside one
  table by the rows x grid columns it reaches, unreached and merge-covered cells
  empty, cut merges settled. The `.docx` fragment is `DocumentTree::clipboard_fragment`
  of that slice (pictures, list definitions, root bindings). Never add a second
  slicing walk or a `same_parent` branch. A paste that opens with a table at the
  start of a paragraph goes ABOVE it (`paste_goes_above`: no empty head, unless a
  table is right in front), so a table cut and pasted back is where it was.
  Copied cells pasted into a table's cells take their places (#833, `tables.md`).
  Review mode keeps #365 for Backspace; Delete and a replace mark the entered rows' cell text
  (`try_tracked_delete_range_rows`). A rectangle that is not the whole table marks
  only its own cells' text, whichever key (#618, `tracked_delete_cell_rect`).
  Spec: UX_BEHAVIOR_SPEC §IV.3 / §IV.10 / §IV.11.
- **Whole paragraphs, selected as such, go with the last one's mark (#1195).** `MarkSelection::by_paragraphs` (a triple-click, a drag by paragraphs; kept through undo, snapshot, journal and page views) is what tells them from text that only reaches the mark (Home, Shift+End; Select All). ONE rule, `Engine::last_mark` (`paragraph_delete.rs`), behind `delete_selection_or_mark`: Delete, Backspace and Cut in the body and every story. What REPLACES a selection goes through `replace_base` and keeps the mark. The cut's own HTML is `CLIPBOARD_PAYLOAD.cut_html`. Native: `paragraph_delete_tests.rs`; e2e: `paragraph-delete.spec.ts`.
- **A floating object is stepped over like hidden text (issue #987).** `CaretWalk::steps` is the text of a paragraph without the places of its floating objects; the arrows, Backspace / Delete (`collapsed_delete_plan`), whole words and the ends of a selection inside one paragraph read it. The caret rests in FRONT of such an object (`before_floats`), so Home and an arrow leave it at one place. Native: `floating_steps_tests.rs`; e2e: `floating-object-keys.spec.ts`.
- **Deleted letters leave the floating object between them (issue #1105, measured in Word for the web).** It goes when it is selected itself, or with its WHOLE paragraph, start to mark. `floating_delete::pieces` cuts a selection around the objects that stay, and every deletion of one asks it (`delete_range_in`, `tracked_delete_rows`, text typed over the edge of a control): Delete, Backspace, Cut, typing, a paste, Enter, body and stories, review mode. The copy is made of the same letters (`without_staying`), or a cut word pasted back would bring the object a second time. Native: `floating_delete_tests.rs`; e2e: `floating-object-delete.spec.ts`.

# A finger on the page (issue #1137)

- **A touch means nothing yet when it comes down:** the browser may take it for scrolling (`pointercancel`, never a `pointerup`). `pointer.ts` acts on the browser's `click` (a tap, the code of a mouse press) and `input/finger.ts` on a finger that rests half a second: it takes the word and sends the `contextmenu` event itself, because iOS and Linux have none and Windows sends it on release. A pen is a mouse.
- **A drag belongs to one pointer** and ends with its `pointerup`, `pointercancel` or `lostpointercapture`, or at a move without the button. The mouse events behind a tap are the browser's imitation: `mousedown` there is prevented, or it takes the keys from the text.
- **A place is counted from the page it is on (#1178).** Pages are centred over each other, a landscape one begins further left. The page a drag began on holds the pointer, so `dragPlace` looks up the page under it and names that one; inside a header, a note or a text box it stays on the page of the press.
- Specs: `fingerOf(page)` (`ts/e2e/helpers/finger.ts`) sends real touches; the spec needs `test.use({ hasTouch: true })`.
