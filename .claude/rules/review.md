---
description: Review mode — the four markup views, going from change to change, what is recorded; the column with changes and comments.
paths:
  - "crates/engine/src/{review_view,change_steps,change_words,changed_places,recorded,section_change,para_change,revision*}*.rs"
  - "crates/engine-wasm/src/{review_*,change_bar*}.rs"
  - "crates/layout/src/change_bars.rs"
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
- A command that reads the page (`CommandMeta::reads_page`: clicks, arrows,
  find, copy) runs whole inside the view; an edit runs on the stored document
  (`decide_on_page`). Caches ask `Engine::page_revision()`, never
  `mutation_seq` alone.
- A view is no edit: no undo step, never in a `.docx`; PDF, print, HTML and text
  exports follow it. Original is read-only (`ErrorKind::OriginalView`);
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
- **A change nobody recorded must not exist, in any story.** Text goes through
  the tracked recorders, a paragraph's properties through
  `settle_paragraph_changes`, a section's through `Engine::commit_page_setup`:
  one record, of how it was at first, gone when it is like that again. So is the
  look a paragraph's mark takes from the first text typed or pasted into it
  (`mark_follows_text`) and from an Enter at the end of a line that is empty
  (#294) or all new (#1158): a rejection leaves nothing but that mark. Backspace
  over one's own Enter takes it back (`delete_own_mark`, #1110). What
  cannot be recorded is refused (`refuse_untracked`) and its control closed
  (`untrackedReason`): a drop cap, a page number's line in a header. Neither
  yet: table, row and cell properties (#660), columns and merged cells (#488),
  a sort and a field update (#1095).
- **What Word does not record, we do not either:** a picture's size, place and
  wrap, which header a section shows, mirrored margins, odd and even headers.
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

- A comment is corrected in its card ("Edit" beside the name, `CommentText.tsx`;
  Ctrl+Enter keeps, Escape gives the old text back), a reply too:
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
