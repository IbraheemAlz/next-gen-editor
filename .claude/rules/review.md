---
description: Review mode — the four markup views, going from change to change, what is recorded.
paths:
  - "crates/engine/src/{review_view,change_steps,change_words,changed_places,recorded,section_change,para_change,revision*}*.rs"
  - "crates/engine-wasm/src/{review_*,change_bar*}.rs"
  - "crates/layout/src/change_bars.rs"
  - "packages/ui/src/{Markup,Change,change,TrackChanges,Review}*"
  - "ts/e2e/{markup-views,change-steps,tracked-*}.spec.ts"
---

# Review mode (issues #47 / #67 / #368 / #830 / #967 / #867 / #1101)

- **A view is another document.** No Markup and Simple Markup lay out the
  document with everything accepted, Original with everything rejected: the ONE
  resolver makes that tree and a position map (`Engine::in_view`), layout is
  told nothing. The page shows the resolved tree; the wire, the session, the
  save, the snapshot and the undo stack are the STORED one.
- A command that reads the page (`CommandMeta::reads_page`: clicks, arrows,
  find, copy) runs whole inside the view; an edit runs on the stored document
  (`decide_on_page`). Caches ask `Engine::page_revision()`, never
  `mutation_seq` alone.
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
- **A change nobody recorded must not exist, in any story.** Text goes through
  the tracked recorders, a paragraph's properties through
  `settle_paragraph_changes`, a section's through `Engine::commit_page_setup`:
  one record, of how it was at first, gone when it is like that again. What
  cannot be recorded is refused (`refuse_untracked`) and its control closed
  (`untrackedReason`): a drop cap, a page number's line in a header. Neither
  yet: table, row and cell properties (#660), columns and merged cells (#488),
  a sort and a field update (#1095).
- **What Word does not record, we do not either:** a picture's size, place and
  wrap, which header a section shows, mirrored margins, odd and even headers.
- **Whoever comes to decide the look of a joined paragraph takes it over (#1110,
  `engine/src/joined_look.rs`).** Struck marks stay, so what is one paragraph
  once accepted stands on the page as several, and the first of them with text
  that stays gives it its look (`Paragraph::concat`). Text in front of struck
  text, both halves of an Enter and what a deletion leaves are therefore set, on
  the record, as the paragraph is at that moment without review mode. The
  resolver cannot do it afterwards: a heading typed over and joined later reads
  the same and stays one. `review_random_tests` holds both ways against each
  other after every edit.
- **A content control (#1121):** text typed over the text of one stands BEHIND
  what is struck, inside it (`content_controls::place_beside_struck`);
  everywhere else in front. A decision that empties a control puts its prompt
  back in the same step, in every story (`Engine::with_prompts_back`).
- **A change keeps its id** while others that are alike are decided (#383,
  `decided_revision_ids`): a click that comes late decides nothing else. The
  marks of a move between two paragraphs go with the decision
  (`engine/src/move_marks.rs`).
- **One harness checks every recorded command**, `review_record_tests::check`:
  Reject All = the package before, byte for byte; Accept All = the command
  without review mode; the same after a reopen; one undo step.
