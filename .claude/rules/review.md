---
description: Review mode — the four markup views, going from change to change, what is recorded; the column with changes and comments.
paths:
  - "crates/engine/src/{review_view,change_steps,change_words,changed_places,recorded,section_change,para_change,table_change,tracked,revision,joined_look,move_marks}*.rs"
  - "crates/engine-wasm/src/{review_*,change_bar*}.rs"
  - "crates/layout/src/{change_bars,review_pilcrow}.rs"
  - "packages/ui/src/{Markup,Change,change,TrackChanges,Review,review,Comment,comment,card,documentRows}*"
  - "crates/engine/src/comment_*.rs"
  - "ts/e2e/{markup-views,change-steps,tracked-*,review-*,comment*}.spec.ts"
---

# Review mode (issues #47 / #67 / #368 / #830 / #967 / #867 / #1101)

- **A view is another document.** No Markup and Simple Markup lay out the
  document with everything accepted, Original with everything rejected: the ONE
  resolver makes that tree and a position map (`Engine::in_view`), layout is
  told nothing. The page shows the resolved tree; the wire, the session, the
  save, the snapshot and the undo stack are the STORED one. Two views may show
  the same text (No Markup and Simple Markup) and still are two pages: the bars
  beside changed lines belong to one of them (#1126).
- **A page knows how its bars look, not where they stand** (#1389): that is looked
  up by whoever shows the page (`PageBox::change_bars`: the painter, the PDF, the
  event for the pages with a canvas). Two pages are equal whatever their bars look
  like, or the first change of a document would lay all of it out; whether a page
  is painted again (`same_page`) asks `PageBox::same_change_bars` too.
- A command that reads the page (`CommandMeta::reads_page`: clicks, arrows,
  find, copy) runs whole inside the view; an edit runs on the stored document
  (`decide_on_page`). Caches ask `Engine::page_revision()`, never
  `mutation_seq` alone.
- **What an edit has to know about a line it asks the page** in No Markup and
  Simple Markup (`decide_on_page`), where one line can be several stored
  paragraphs: the look typed text takes, where a word typed over ends, whether a
  list item is empty, which paragraphs a command holds, what a key that switches
  (Ctrl+E, the list keys) does. All Markup goes by the stored text. Change Case
  and Clear Formatting do not ask yet (#1336).
- **An indent key in the first item of a list moves that item, not the whole list,
  while changes are recorded:** what a list says of its levels is on no record.
- A view is no edit: no undo step, never in a `.docx`; PDF and print follow it
  (HTML and text exports too, but never with struck text: #1102,
  `clipboard-and-links.md`). Original is read-only (`ErrorKind::OriginalView`);
  deciding, undo and comments work there.
- **Previous / Next go over `Change`s, not over records** (`change_steps.rs`):
  what one decision takes with it is one change, in document order, stories
  after the body, wrapping round, always in All Markup.
- **The review pane has one card per `Change` (#1101)**, in the order Next goes.
  A deletion and the insertion of the same author that touch in one paragraph,
  in either order, are ONE change ("Replaced old with new"); of three the first
  two; an Enter beside a deletion stays a change of its own (`with_replacements`;
  Word and Google Docs alike). The engine says what each record covers
  (`change_words.rs`: text, or a token for what has none; the tokens are pinned
  to `packages/core/src/types.ts`), `changeCards.ts` puts it into words; a card
  decides through `ResolveSelectedChanges.changes`. A new kind of record needs
  its token and its words. Typed over a selection, the new text stands in front
  of the struck text, as in Google Docs (Word: behind it).
- **A card says the page its change begins on, in a table the row too (#1206).**
  Blocks and bytes are ours and nobody else's. `change_pages.rs` reads the page
  off the layout of the view on the screen; a list lays nothing out, so a change
  further down has no page yet, and the pane asks again when more pages are there.
- **A change nobody recorded must not exist, in any story.** One record, of how
  it was at first, gone when it is like that again. Each kind has ONE recorder:
  text the tracked ones, a paragraph's properties `settle_paragraph_changes`, a
  section's `Engine::commit_page_setup`, how a table, a row, a cell and the grid
  are set `Engine::apply_table_format` (`table_change.rs`, #660), a field's code
  and its results `tracked_fields.rs` / `tracked_toc.rs`, sorted rows
  `tracked_sort.rs` (#1095), page numbers `tracked_page_numbers.rs` (#1054).
- **The look of a paragraph's mark is on the record too** where the first text
  typed or pasted gives it one (`mark_follows_text`), and where an Enter at the
  end of a line that is empty (#294) or all new (#1158) takes it away: a
  rejection leaves nothing but that mark. Backspace over one's own Enter takes
  it back (`delete_own_mark`, #1110).
- What cannot be recorded is refused (`refuse_untracked`) and its control closed
  (`untrackedReason`): a drop cap, columns, merged and split cells (#488), the
  code of a table of contents, a row that moves with something that exists once,
  what a row says over its table (`<w:tblPrEx>`, #1308), a sort of paragraphs,
  text made into a table and back (#920).
- **A document protected for tracked changes takes what is recorded, nothing
  else** (`ProtectionClass::Recorded`, #814). A command joins the class with its
  row in `recorded_class_tests`, which proves its whole record. A new command
  left out of it closes every control that asks about it together with others
  (the menu of breaks, #1077). A command of the class that would change what a
  style says is refused by its result (`refuse_restyled`, #1419).
- **A new line behind an old one** ends with the old mark where nothing it could
  join follows or a section ends there: `Paragraph::take_over_mark` (#1216). A
  new paragraph that runs on in an old one takes nothing of its look away:
  `settle_joined_props`, in the join (#1219).
- **A line of the page may be several paragraphs of the file** whose marks are
  struck. What moves or sorts lines takes whole ones (`DocumentTree::whole_lines`,
  `ParagraphRun::accepted`, #1409) and is refused where a struck mark would come
  in front of other text.
- **One command, one time** (`command_clock.rs`, #831): the command's row of the
  journal says it (`recordedAt`), so a replay records at the same time and finds
  again what a decision of the same stretch was about.
- The hidden mark a list of contents put on a heading goes with a rejection as
  long as no file holds it (`without_unnamed_toc_marks`); a `_Ref…` stays.
- **What Word does not record, we do not either:** a picture's size, place and
  wrap, which header a section shows, mirrored margins, odd and even headers. The
  numbers of a chart (#947) and what a style says (#1298, the text put into it is
  recorded) change unrecorded too; not measured in Word.
- **Whoever comes to decide the look of a joined paragraph takes it over (#1110,
  `engine/src/joined_look.rs`).** Struck marks stay, so what is one paragraph
  once accepted stands on the page as several, and the first of them with text
  that stays gives it its look (`Paragraph::concat`). Text in front of struck
  text, both halves of an Enter and what a deletion leaves are therefore set, on
  the record, as the paragraph is at that moment without review mode. The
  resolver cannot do it afterwards: a heading typed over and joined later reads
  the same and stays one. `review_random_tests` holds both ways against each
  other after every edit.
- **A command that asks what a paragraph holds asks the one it will be (#1320):**
  with review mode on, an item with nothing but struck text is empty, so Enter
  ends its list and Backspace at its start takes its number, recorded on every
  line that is one with it (`Engine::struck_goes`, `lines_of_paragraph`). The
  caret itself still walks over struck letters. Enter there is not measured in
  Word.
- **A key over text that is struck already moves the caret and does nothing else
  (#1446):** no undo step, the document stays saved, a key held down stays one
  step (`caret_goes_over`). `Engine::commit_deletion` and the table tools ask
  whether the recorder left the very same blocks (`ptr_eq`): one that writes a
  block it did not change brings the empty step back.
- **A content control (#1120, #1121):** text over a control's first words is the
  control's, in front of what is struck there (`text_in_its_control`); a
  decision that empties a control puts its prompt back in the same step, in
  every story (`Engine::with_prompts_back`). A table put in behind the text of
  a control leaves the control's end where it is without review mode, not
  behind the new empty line (#1373, `keep_ends_with_text`).
- **A change keeps its id** while others that are alike are decided (#383,
  `decided_revision_ids`): a click that comes late decides nothing else.
- **A move is one change at two places (#302, #1312):** a decision about either
  half takes both, with the paragraph marks and the marks of the move itself,
  between blocks, rows and cells too (`engine/src/move_marks.rs`).
- **One harness checks every recorded command**, `review_record_tests::check`:
  Reject All = the package before, byte for byte; Accept All = the command
  without review mode; the same after a reopen; one undo step.

## The column beside the page (#1164 / #1165 / #1168 / #1169)

- **A list is a walk over the whole document**, so `createDocumentRows` asks
  when the edits pause, one question at a time, and for no list in a closed
  column (`ListsShown`). A command of the column itself calls `refresh()`.
- **A card stays the same element while its id is listed** (`createKeptList`),
  with its focus and its open boxes. The command that takes a card away goes
  through `holdPlace`: the keyboard is on the next card then.
- **What somebody writes in a comment box is in `commentDrafts.ts`**, not in the
  box: the document that took it, Cancel and another document end it, never a
  click beside it, a refusal, an undo or a crash.
- **Through a crash the column stays with its cards (#1265)**, so whoever writes an
  answer goes on writing it. There is no engine meanwhile: `EngineUp` locks every
  `protectionGate` in the column; a button without one asks it itself. Only a session
  brought back empties the column (`anotherDocument`): its comments have the same
  numbers. e2e: `answer-through-a-crash.spec.ts`.
- **Going to a comment puts a caret in front of its text and selects nothing:**
  the document has the focus after a click on a card, and the next letter would
  replace a selection. It is sent in the task of the click and names the comment
  (`GoToPlace { Comment }`), so a list that is a key behind does no harm.
- **With the keyboard:** Ctrl+F6 goes round the text, the ribbon and the column
  (`landmarks.ts`; a new part of the window calls `addLandmark`), Up / Down /
  Home / End go over whatever carries `data-nge-card`, Escape goes back to the
  text. e2e: `review-keyboard.spec.ts`.
- **One name** signs comments, answers and recorded changes: `reviewer.ts`.

## Comments (issues #1180 / #1166 / #264 / #692 / #1201 / #465)

- **Ctrl+Enter sends** what stands in the box, a new comment, a reply and a
  correction alike (`commentSendKey.ts`); Enter alone begins a line. A new box
  takes its `onSendKey` and its button the `sendTitle`. e2e:
  `comment-send-key.spec.ts`.
- A comment is corrected in its card ("Edit" beside the name, `CommentText.tsx`;
  Escape gives the old text back), a reply too:
  `Command::EditComment`, one undo step, never a tracked change; the author, the
  date and the thread stay. Anybody may correct any comment, as in Word.
- What names a comment by its id (edit, reply, resolve, delete) works while a
  header, note or text box is open; only `InsertComment` needs the body
  (`CommandMeta::story`): in Word for the web "New Comment" is grey in a story
  (measured 2026-12-24).
- **A file's comments outside the body are listed** behind the body's, with the
  place they are in (`CommentSnapshot.story`, `commentPlace.ts`), have no
  highlight, and Next / Previous pass them by. The ONE way to any comment is
  `GoToPlace { Comment }`: it opens or leaves the story and lays out the page.
- **A comment stands in a paragraph.** Its text deleted, it stays and its card
  says that it is on no text; its last paragraph deleted, it moves to the next
  one, in a story it goes with it. Made with nothing selected it takes the word
  at the caret (`words::text_at_caret`, #1229), between spaces the place.
- **A date is the clock of its author** (`w:date` with "Z", as Word writes it),
  shown as it stands (`reviewDate.ts`); no date shows nothing (#1201 / #1211).
- The card, the highlight and the line follow the caret, `[start, end)`; a click
  on the far half of the last letter counts too (`CommentFocus.pressedId`). The
  line begins at the side the paragraph does (`CommentHighlight.rtl`). A
  comment on a page nobody has reached yet has its card and no highlight.
- A click on the card goes to its text, one on a control in it does not
  (`onControl`: the icon of a button is an `Element`, no `HTMLElement`).
