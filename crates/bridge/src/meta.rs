//! Issue #342 — `CommandMeta`: the single source of truth for every
//! [`Command`] variant's dispatch metadata.
//!
//! Before this module the same facts lived in three hand-maintained lists
//! that had already drifted apart (issue #260): the worker's
//! `shouldLogCommand` switch, `EngineClient`'s `READ_ONLY_COMMANDS` set (which
//! listed `GET_IMAGE_RECTS` while the worker logged it) and the engine's
//! `story_gate` match. Nothing at all recorded which variants are real,
//! partial, or `phase3_stub`s.
//!
//! [`command_meta!`] below is a **single list, no wildcard**: it generates
//! [`CommandKind`] (a fieldless mirror of `Command`), the exhaustive
//! `Command::kind()` match, and [`COMMAND_META`] from the same tokens, so a
//! new `Command` variant fails to compile until it is classified here, and
//! a classification can never name a variant that does not exist. The
//! pattern is `fuzz/src/command_gen.rs`'s `classify_variants!` (issue #209).
//!
//! Consumers:
//! - the engine's `story_gate` reads [`CommandMeta::story`];
//! - the TS worker (`isJournalled`, the #268 pinning set) and
//!   `EngineClient.writesInFlight` read the generated
//!   `packages/core/src/commandMeta.generated.ts` ([`render_ts_module`];
//!   `cargo test -p bridge` fails when the committed file is stale —
//!   regenerate with `NGE_UPDATE_COMMAND_META=1 cargo test -p bridge`);
//! - `tools/parity` joins it with the `@nge/core` facade map, the UI's
//!   `data-nge-command` / `data-nge-pending-issue` attributes, the e2e
//!   suite and the fuzz generator into the parity matrix (issue #342).

use std::ops::ControlFlow;

use crate::Command;
use crate::text_fields::{TextClass, TextField, TextSlots, TextVisitor};

/// The sentinel issue number of a [`CommandStatus::Stub`] / `Partial` gap
/// that has no GitHub issue yet. `tools/parity` reports every such row as
/// UNFILED and its floor — like this crate's own test — allows none: file
/// the issue first, then cite its number.
pub const UNFILED: u32 = 0;

/// How far a command's engine behaviour is real.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CommandStatus {
    /// Every input the wire type admits is handled (a rejected input is an
    /// honest, specific `Event::Error`, never a placeholder).
    Implemented,
    /// Real for part of its input space; the rest is tracked by `issue`
    /// and the UI that exposes the gap carries an "Engine pending" badge
    /// (`data-nge-pending-issue`).
    Partial { issue: u32 },
    /// Answers a placeholder error (`phase3_stub`) for every input. Never
    /// exposed on the `@nge/core` facade, never counted as live.
    Stub { issue: u32 },
}

impl CommandStatus {
    /// The tracking issue of a gap; `None` for [`CommandStatus::Implemented`].
    pub const fn issue(self) -> Option<u32> {
        match self {
            CommandStatus::Implemented => None,
            CommandStatus::Partial { issue } | CommandStatus::Stub { issue } => Some(issue),
        }
    }

    /// Whether the command does real work for at least some inputs.
    pub const fn is_live(self) -> bool {
        !matches!(self, CommandStatus::Stub { .. })
    }
}

/// What the engine does with a command while a header/footer, note or
/// text-box story is active (Phase 3 #39 — `Engine::story_gate`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum StoryPolicy {
    /// Handled normally: the handler is story-aware (routes through the
    /// story adapters) or the command is global (paint, view, I/O, …).
    Allowed,
    /// Rejected with an `Event::Error` while any story is active — the UI
    /// disables the control in story mode; the gate is the backstop.
    BodyOnly,
    /// Issue #1113 — page setup: handled in the body and in a header or
    /// footer, whose page says which section it is for; rejected in a note
    /// or a text box. Issue #1302 — a page and a column break too.
    BodyAndBands,
    /// Tears the story's ground away (a document load / close): the
    /// engine exits to the body first, then handles the command.
    ExitsStory,
}

/// Issue #345 — what an enforced `w:documentProtection` lets a command
/// do. The engine's `protection_gate` refuses everything a mode does not
/// admit ([`ProtectionClass::admitted_by`]) with
/// `Event::Error { kind: Protected }`; the conditional classes are
/// refined there (form-field content under `forms`, the direction of a
/// review-mode toggle, only edits the engine can record as revisions
/// under `trackedChanges`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ProtectionClass {
    /// Never refused: changes nothing in the document (queries, view,
    /// selection), replaces the document wholesale (loads, close,
    /// recovery — a new document brings its own protection), replays
    /// history the protection already admitted (undo / redo), or asks for
    /// the password itself (`StopProtection`).
    Exempt,
    /// Comment threads (insert / edit / reply / resolve / delete): admitted
    /// by `comments` and `trackedChanges`.
    Comment,
    /// Caret-relative text edits (typing, deletion, plain and rich paste,
    /// Enter, the IME commit): admitted by `trackedChanges` (recorded as
    /// revisions — issue #366 made pastes and IME commits tracked) and,
    /// inside form-field content only, by `forms`.
    Text,
    /// Run formatting (recorded as a format revision while review mode is
    /// on): admitted by `trackedChanges` only.
    Formatting,
    /// Issue #814 — every other change that review mode records whole
    /// (paragraph formatting, lists, breaks, tables and how they are set,
    /// pictures put in, fields, notes, page setup): admitted by
    /// `trackedChanges` only. A command joins with a row in `engine-wasm`
    /// `recorded_class_tests`, which proves it.
    Recorded,
    /// Toggling review mode: admitted by `trackedChanges`, which forces it
    /// on — only turning it ON passes.
    ReviewToggle,
    /// Every other document change, which nothing records (columns, merged
    /// cells, a drop cap, the size of a picture, style definitions,
    /// bookmarks, settings): refused under every enforced mode.
    Other,
    /// Accepting or rejecting tracked changes: refused under every enforced
    /// mode, but the one thing the Original view lets do
    /// ([`ProtectionClass::admitted_in_original_view`]).
    Resolve,
}

impl ProtectionClass {
    /// Every class, in declaration order.
    pub const ALL: &'static [ProtectionClass] = &[
        ProtectionClass::Exempt,
        ProtectionClass::Comment,
        ProtectionClass::Text,
        ProtectionClass::Formatting,
        ProtectionClass::Recorded,
        ProtectionClass::ReviewToggle,
        ProtectionClass::Other,
        ProtectionClass::Resolve,
    ];

    /// Whether an enforced `mode` can admit this class at all (the engine
    /// refines `Text` / `ReviewToggle` further).
    pub const fn admitted_by(self, mode: crate::ProtectionMode) -> bool {
        use crate::ProtectionMode as P;
        match self {
            ProtectionClass::Exempt => true,
            ProtectionClass::Comment => matches!(mode, P::Comments | P::TrackedChanges),
            ProtectionClass::Text => matches!(mode, P::TrackedChanges | P::Forms),
            ProtectionClass::Formatting
            | ProtectionClass::Recorded
            | ProtectionClass::ReviewToggle => {
                matches!(mode, P::TrackedChanges)
            }
            ProtectionClass::Other | ProtectionClass::Resolve => false,
        }
    }
}

impl ProtectionClass {
    /// Issue #368 — whether an enforced `mode` admits this class while a
    /// header, footer, note or text box is being edited: `trackedChanges`
    /// admits what is recorded there as in the body. A comment is named by its
    /// id, so the open story changes nothing for it (issue #1166); a new one
    /// has the story gate to answer to. Nothing else is admitted: story
    /// content is never form content.
    pub const fn admitted_in_story_by(self, mode: crate::ProtectionMode) -> bool {
        match self {
            ProtectionClass::Exempt | ProtectionClass::Comment => self.admitted_by(mode),
            ProtectionClass::Text
            | ProtectionClass::Formatting
            | ProtectionClass::Recorded
            | ProtectionClass::ReviewToggle => {
                matches!(mode, crate::ProtectionMode::TrackedChanges)
            }
            ProtectionClass::Other | ProtectionClass::Resolve => false,
        }
    }

    /// Issue #47 — whether the class is admitted while the page shows the
    /// Original ([`crate::MarkupView::Original`]). What an edit changes does
    /// not show there, so nobody could see what they type: the text is read,
    /// commented on, and its changes are decided on.
    pub const fn admitted_in_original_view(self) -> bool {
        match self {
            ProtectionClass::Exempt
            | ProtectionClass::Comment
            | ProtectionClass::ReviewToggle
            | ProtectionClass::Resolve => true,
            ProtectionClass::Text
            | ProtectionClass::Formatting
            | ProtectionClass::Recorded
            | ProtectionClass::Other => false,
        }
    }
}

/// Issue #1045 — what of the TEXT a command changes. The lock of a content
/// control asks (`Engine::control_gate`, and the shell's `commandRefusal`):
/// a control's lock holds what is between its edges, whatever changes it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Reach {
    /// Nothing a content control holds: a query, a view, the selection, the
    /// section, the page, the styles, a whole document, comments and the
    /// decisions of a review.
    Outside,
    /// What typing and deleting change, at the caret or over the selection.
    Text,
    /// What a search found, wherever it is.
    Matches,
    /// The characters it formats.
    Characters,
    /// The paragraphs it formats, whole.
    Paragraphs,
    /// The table it names, or rows, columns and cells of it.
    Table,
    /// The picture or shape it names.
    Object,
    /// Puts something in at a place.
    Insertion,
    /// The link the caret touches, or the selected text.
    Link,
}

/// Issue #708 — what the worker's durable event log records for a
/// `logged` command. Recovery replays the journal through `apply` on an
/// engine with NO layout (the layout config is stashed and no font is
/// loaded yet, issue #85), so a command whose effect is resolved against
/// the LAID-OUT document (a pixel point, a line's geometry, the page a
/// band belongs to) cannot be replayed as sent: it would answer
/// `NotReady`, leave the caret where it was, and every caret-relative
/// edit after it would replay at the stale caret.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum JournalForm {
    /// Journalled exactly as sent: its effect never depends on layout.
    AsSent,
    /// Journalled as the engine's RESOLVED effect
    /// (`engine-wasm` `Engine::journal_entry`): the selection session the
    /// command left (`Command::RestoreSelection`), or for a band entry the
    /// command with the band it resolved (`EnterHeaderFooter.slot`, and the
    /// same of the two switches that enter the open band again). The
    /// worker asks the engine right after the reply (the reply goes out
    /// first, D2.8). The resolved form replays without layout:
    /// `RestoreSelection` is [`Self::AsSent`], and a band entry that
    /// carries its `slot` reads no layout. So are the two commands whose
    /// password the journal must not hold (issue #447): what became of it
    /// stands in its place.
    Resolved,
    /// Issue #430 — journalled with the font it picks by the font's name
    /// (`Engine::journal_entry` too): the id a host loaded it under says
    /// nothing while no font is loaded. It needs no layout and replays as sent
    /// as well, the name then guessed from the id: never a reason to stop a
    /// replay.
    Named,
    /// Issue #1428 — an Undo or a Redo: journalled as sent when there was a
    /// step to take, else as the selection it left (`Engine::journal_entry`), or
    /// as the end of the composition it took back (issue #1230).
    /// A recovery snapshot holds a part of the history, so a replay cannot see
    /// which of them did nothing.
    Step,
}

/// One `Command` variant's dispatch metadata.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct CommandMeta {
    /// May change the document model (text, structure, formatting,
    /// styles, sections, field results, review state).
    pub mutates_doc: bool,
    /// May move the engine-owned selection / caret / composition or the
    /// active story.
    pub moves_selection: bool,
    /// Belongs in the worker's durable event log: recovery replays the
    /// tail through `apply`, so anything a later logged command depends
    /// on must be kept. Pure read-backs are skipped (`PING` is the one
    /// read-only command that IS logged — the D2.6 exit gate drives the
    /// log with it).
    pub logged: bool,
    /// Issue #708 — for a `logged` command, whether the journal records
    /// it as sent or as the engine's resolved effect (layout-dependent
    /// commands; see [`JournalForm`]).
    pub journal: JournalForm,
    /// Can never change the document, the selection or any engine state
    /// a later command observes (pure read-backs and probes). Everything
    /// else counts toward `EngineClient.writesInFlight` (issue #57).
    pub read_only: bool,
    /// Starts a new document: the snapshot taken after it becomes the
    /// document's pinned event-log base (issue #268).
    pub new_document: bool,
    /// Issues #793 / #751 — evaluates DATE / TIME fields: into the
    /// document (`UpdateFields`, `InsertField`), into the file (the saves,
    /// `ExportPdf`) or for a document's first display (the opens). The
    /// engine core never reads a wall clock, so `EngineClient` stamps such
    /// a command with the time it was issued; the worker installs it
    /// (`SetRenderDate`) right before the command, in the same queue task,
    /// and journals it right before the command's own row — a replay sees
    /// the clock the live command saw.
    pub reads_clock: bool,
    /// Story-mode behaviour (`Engine::story_gate`).
    pub story: StoryPolicy,
    /// How real the engine behaviour is.
    pub status: CommandStatus,
    /// Issue #345 — what an enforced document protection lets through.
    pub protection: ProtectionClass,
    /// Issue #1045 — what of the text it changes: what a locked content
    /// control refuses.
    pub reach: Reach,
    /// Issue #1024 — puts something in at the caret. While a picture is
    /// selected as an object ([`crate::SelectionKind::Object`]) the caret is
    /// the place behind it: the picture stays, as for a typed letter (issue
    /// #780). `Engine::apply` moves it there before anything else looks at
    /// the selection. A command that REPLACES the selection (a paste) or is
    /// ABOUT it (a comment, a caption) is none of these. Engine side only.
    pub inserts: bool,
    /// Issue #387 — the caret this command leaves should be scrolled
    /// into view: keyboard navigation, typing and every other edit or
    /// programmatic move, but never a pointer gesture (the user clicked
    /// where they are looking), a whole-document selection (Word / Docs
    /// keep the view on Ctrl+A) or a pure view / property change. The
    /// engine stamps it onto the reply's `Event::SelectionChanged::
    /// reveal_caret`, which the shell's caret scroller follows. Engine
    /// side only — not mirrored into `commandMeta.generated.ts`
    /// (consumers read the event field).
    pub reveals_caret: bool,
    /// Issue #47 — answered from the document the page SHOWS, which a review
    /// view makes another one than the stored one: the engine takes the
    /// positions of the command and of its reply across (`engine-wasm`
    /// `review_view`). Everything that changes nothing in the document,
    /// except what is about the stored one. Engine side only.
    pub reads_page: bool,
    /// Issue #485 - the command's text-bearing fields and how the input
    /// boundary treats each one (`engine-wasm` `text_input_guard` walks
    /// exactly these, through the macro-generated `Command::
    /// visit_text_mut`). Declared per entry in `command_meta!`
    /// (`; (field: class, ...)`, `()` for no text), so a new variant does
    /// not compile unclassified. Engine side only - not mirrored into
    /// `commandMeta.generated.ts`.
    pub text: &'static [TextField],
}

impl CommandMeta {
    /// Whether the command is handled normally while a story is active.
    pub const fn story_safe(&self) -> bool {
        matches!(self.story, StoryPolicy::Allowed)
    }

    /// Pure read-back: no state change, not logged.
    const QUERY: CommandMeta = CommandMeta {
        mutates_doc: false,
        moves_selection: false,
        logged: false,
        journal: JournalForm::AsSent,
        read_only: true,
        new_document: false,
        reads_clock: false,
        story: StoryPolicy::Allowed,
        status: CommandStatus::Implemented,
        protection: ProtectionClass::Exempt,
        reach: Reach::Outside,
        inserts: false,
        reveals_caret: false,
        reads_page: true,
        text: &[],
    };

    /// View / session state (fonts, zoom, viewport, render clock):
    /// neither the document nor the selection, but replay needs it.
    const VIEW: CommandMeta = CommandMeta {
        read_only: false,
        logged: true,
        ..Self::QUERY
    };

    /// Selection / caret / composition / active-story moves.
    const SELECT: CommandMeta = CommandMeta {
        moves_selection: true,
        reveals_caret: true,
        ..Self::VIEW
    };

    /// Property edits: change the document, leave the selection alone.
    /// Refused under document protection unless reclassified.
    const FORMAT: CommandMeta = CommandMeta {
        mutates_doc: true,
        reads_page: false,
        protection: ProtectionClass::Other,
        ..Self::VIEW
    };

    /// Content edits: change the document and move the caret. Refused
    /// under document protection unless reclassified.
    const EDIT: CommandMeta = CommandMeta {
        mutates_doc: true,
        moves_selection: true,
        reads_page: false,
        protection: ProtectionClass::Other,
        reveals_caret: true,
        ..Self::VIEW
    };

    const fn body_only(self) -> Self {
        CommandMeta {
            story: StoryPolicy::BodyOnly,
            ..self
        }
    }

    const fn body_and_bands(self) -> Self {
        CommandMeta {
            story: StoryPolicy::BodyAndBands,
            ..self
        }
    }

    const fn exits_story(self) -> Self {
        CommandMeta {
            story: StoryPolicy::ExitsStory,
            ..self
        }
    }

    /// A document replacement: never refused by the outgoing document's
    /// protection (the new document brings its own).
    const fn new_document(self) -> Self {
        CommandMeta {
            new_document: true,
            protection: ProtectionClass::Exempt,
            ..self
        }
    }

    const fn protection(self, protection: ProtectionClass) -> Self {
        CommandMeta { protection, ..self }
    }

    /// Issue #1045 — see [`Reach`].
    const fn reach(self, reach: Reach) -> Self {
        CommandMeta { reach, ..self }
    }

    /// Issues #793 / #751 — evaluates DATE / TIME fields (see
    /// [`CommandMeta::reads_clock`]).
    const fn reads_clock(self) -> Self {
        CommandMeta {
            reads_clock: true,
            ..self
        }
    }

    /// Issue #1024 — goes behind a selected picture (see
    /// [`CommandMeta::inserts`]).
    const fn inserts(self) -> Self {
        CommandMeta {
            inserts: true,
            ..self
        }
    }

    /// Issue #387 — the caret it leaves is NOT scrolled into view (a
    /// pointer gesture, a whole-document selection, a view toggle).
    const fn no_reveal(self) -> Self {
        CommandMeta {
            reveals_caret: false,
            ..self
        }
    }

    /// Issue #47 — about the stored document, whatever the page shows
    /// (see [`CommandMeta::reads_page`]).
    const fn stored(self) -> Self {
        CommandMeta {
            reads_page: false,
            ..self
        }
    }

    const fn logged(self) -> Self {
        CommandMeta {
            logged: true,
            ..self
        }
    }

    const fn unlogged(self) -> Self {
        CommandMeta {
            logged: false,
            ..self
        }
    }

    /// Issue #708 — resolved against the laid-out document: the journal
    /// records the engine's resolved effect, never the command as sent.
    const fn journal_resolved(self) -> Self {
        CommandMeta {
            journal: JournalForm::Resolved,
            ..self
        }
    }

    /// Issue #430 — picks a font: the journal records the font's name.
    const fn journal_named(self) -> Self {
        CommandMeta {
            journal: JournalForm::Named,
            ..self
        }
    }

    /// Issue #1428 — a step in the history: the journal records it when there
    /// was one to take.
    const fn journal_step(self) -> Self {
        CommandMeta {
            journal: JournalForm::Step,
            ..self
        }
    }

    /// Issue #485 - attach the entry's text-field declaration (what
    /// `command_meta!` expands `; (field: class, ...)` into).
    const fn with_text(self, text: &'static [TextField]) -> Self {
        CommandMeta { text, ..self }
    }

    /// Every command does all it says now; the next one that does not says so
    /// with this.
    #[allow(dead_code)]
    const fn partial(self, issue: u32) -> Self {
        CommandMeta {
            status: CommandStatus::Partial { issue },
            ..self
        }
    }

    const fn stub(self, issue: u32) -> Self {
        CommandMeta {
            status: CommandStatus::Stub { issue },
            ..self
        }
    }
}

/// Defines [`CommandKind`], `Command::kind()` and [`COMMAND_META`] from one
/// list. Each entry names a variant exactly once (`$variant`), with the
/// same `{ .. }` pattern shape the `Command` match needs, and a `const`
/// [`CommandMeta`] expression built from the presets above.
macro_rules! command_meta {
    ( $( $variant:ident $( { $($field:tt)* } )? => $meta:expr ; ( $( $tf:ident : $tc:expr ),* ) ),+ $(,)? ) => {
        /// A fieldless mirror of [`Command`] — one value per variant, in
        /// declaration order (`CommandKind::X as usize` indexes
        /// [`COMMAND_META`]).
        #[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
        pub enum CommandKind {
            $( $variant ),+
        }

        impl CommandKind {
            /// Every kind, in `Command` declaration order.
            pub const ALL: &'static [CommandKind] = &[ $( CommandKind::$variant ),+ ];

            /// The Rust variant identifier, e.g. `"InsertText"`.
            pub const fn name(self) -> &'static str {
                match self {
                    $( CommandKind::$variant => stringify!($variant) ),+
                }
            }
        }

        impl Command {
            /// This command's [`CommandKind`]. **No wildcard arm** — a new
            /// variant does not compile until it is classified in
            /// `crates/bridge/src/meta.rs`.
            pub const fn kind(&self) -> CommandKind {
                match self {
                    $( Command::$variant $( { $($field)* } )? => CommandKind::$variant ),+
                }
            }
        }

        impl Command {
            /// Issue #485 - hand every DECLARED text field of this command
            /// to `f` (a `command_meta!` `; (field: class, ...)` entry).
            /// **No wildcard arm**: a new variant does not compile until
            /// its text fields are classified, and a declared field must
            /// exist on the variant. Returns `Break` as soon as `f` does.
            pub fn visit_text_mut(
                &mut self,
                f: &mut TextVisitor<'_>,
            ) -> ControlFlow<()> {
                match self {
                    $( Command::$variant { $( $tf, )* .. } => {
                        $( TextSlots::visit_text($tf, stringify!($tf), $tc, f)?; )*
                        ControlFlow::Continue(())
                    } ),+
                }
            }
        }

        /// Every variant's metadata, indexed by `CommandKind as usize`.
        pub const COMMAND_META: &[CommandMeta] = &[
            $( $meta.with_text(&[ $( TextField { name: stringify!($tf), class: $tc } ),* ]) ),+
        ];
    };
}

use CommandMeta as M;
use ProtectionClass as P;
use Reach as R;
use TextClass as T;

command_meta! {
    // ---- Phase 1 PoC -------------------------------------------------------
    Ping => M::QUERY.logged() ; (), // D2.6: the event-log exit gate replays PING
    LoadFont { .. } => M::VIEW ; (id: T::Exempt("font registry key, never stored")),
    RasterizeGlyph { .. } => M::VIEW.body_only() ; (font_id: T::Exempt("font registry key, never stored"), ch: T::Exempt("one glyph rasterised for the harness, never stored")),
    ShapeAndRasterize { .. } => M::VIEW.body_only() ; (text: T::Exempt("harness input: shaped and rasterised, never stored"), font_id: T::Exempt("font registry key, never stored"), direction: T::Exempt("enum spelling, parsed and never stored")),
    RenderPage { .. } => M::EDIT.new_document().body_only() ; (text: T::Body, font_id: T::Exempt("font registry key, never stored"), base_direction: T::Exempt("enum spelling, parsed and never stored"), align: T::Exempt("enum spelling, parsed and never stored")),
    InsertText { .. } => M::EDIT.protection(P::Text).inserts().reach(R::Text) ; (text: T::Body),
    // Issue #345 — history replays states the protection admitted.
    Undo => M::EDIT.protection(P::Exempt).journal_step() ; (),
    Redo => M::EDIT.protection(P::Exempt).journal_step() ; (),
    LoadDocx { .. } => M::EDIT.new_document().exits_story().reads_clock() ; (),
    SaveDocx => M::QUERY.reads_clock().stored() ; (),
    // ---- Phase 2 §4 ----------------------------------------------------------
    // Issue #397 — lifecycle slots the worker protocol owns (INIT message,
    // worker termination); no client dispatches them.
    Init { .. } => M::VIEW.body_only().stub(397) ; (locale: T::Exempt("lifecycle slot the worker owns (#397), never dispatched")),
    // Issue #85 — recovery primitives are never part of the history they
    // persist / restore.
    Recover { .. } => M::EDIT.unlogged().protection(P::Exempt) ; (log_tail: T::Exempt("replayed through apply: each tail command meets the guard itself"), renderer_downgrade: T::Exempt("backend names echoed on Event::Recovered, never stored")),
    Snapshot { .. } => M::QUERY.stored() ; (known_package_hash: T::Exempt("content key looked up in the shell, never stored")),
    Dispose => M::VIEW.body_only().stub(397) ; (),
    Tick { .. } => M::VIEW.body_only().stub(397) ; (),
    // Issue #339 — Docx, PlainText and Html; Pdf is an export-only format
    // (an honest, specific error).
    OpenDocument { .. } => M::EDIT.new_document().exits_story().reads_clock() ; (name: T::Line),
    SaveDocument { .. } => M::QUERY.reads_clock().stored() ; (),
    ExportPdf { .. } => M::QUERY.reads_clock() ; (),
    // Issue #338 — back to the seeded empty document.
    CloseDocument { .. } => M::EDIT.new_document().exits_story().reads_clock() ; (),
    DeleteRange { .. } => M::EDIT.body_only().protection(P::Text).reach(R::Text) ; (),
    ReplaceRange { .. } => M::EDIT.body_only().protection(P::Text).reach(R::Text) ; (text: T::Body),
    ApplyFormatting { .. } => M::FORMAT.protection(P::Formatting).reach(R::Characters).journal_named() ; (attrs: T::Nested),
    ToggleFormatting { .. } => M::FORMAT.protection(P::Formatting).reach(R::Characters) ; (),
    SplitParagraph { .. } => M::EDIT.protection(P::Text).inserts().reach(R::Text) ; (),
    // Issue #396 — stable paragraph ids do not exist yet; Backspace/Delete
    // across a boundary (`DeleteAtCaret`) is the interactive merge.
    MergeParagraph { .. } => M::EDIT.body_only().stub(396).reach(R::Text) ; (),
    InsertImage { .. } => M::EDIT.inserts().protection(P::Recorded).reach(R::Insertion) ; (image: T::Nested, more: T::Nested),
    // Issues #206 / #573 / #853 — a picture command names the story its
    // picture is in: a text box by the chain from the body, a picture of the
    // header, footer or note being edited by an empty chain.
    ResizeImage { .. } => M::FORMAT.reach(R::Object) ; (),
    MoveImage { .. } => M::FORMAT.reach(R::Object) ; (),
    // Issue #137 — an inline picture has no wrap mode until inline →
    // floating conversion ships (ImageWrapPicker's "Engine pending" badge).
    SetImageWrap { .. } => M::FORMAT.journal_resolved().reach(R::Object) ; (),
    SetSelection { .. } => M::SELECT ; (),
    ExtendSelection { .. } => M::SELECT ; (),
    // Issue #387 — Word / Docs keep the view on Ctrl+A.
    SelectAll => M::SELECT.no_reveal() ; (),
    // Issue #708 - Up / Down / PageUp / PageDown / Home / End and the
    // spatial Left / Right walk the line geometry: journalled resolved.
    // The engine journals a cell step (NextCell / PrevCell, which may
    // append a row, #745) as sent: it reads no layout.
    // Issue #745 - `NextCell` past a table's last cell appends a row: the
    // class is the motion's, the engine holds that one step to `InsertRow`'s
    // protection (`Engine::protection_class`) and its revision moves, which
    // is what the unsaved-changes fold reads.
    MoveCaret { .. } => M::SELECT.journal_resolved() ; (),
    BeginComposition { .. } => M::SELECT.stored().inserts() ; (),
    UpdateComposition { .. } => M::SELECT.stored() ; (text: T::Body),
    EndComposition { .. } => M::EDIT.protection(P::Text).reach(R::Text) ; (),
    SetViewport { .. } => M::VIEW ; (),
    SetZoom { .. } => M::VIEW ; (),
    SetDeviceScale { .. } => M::VIEW ; (),
    // Issue #906 - the boot layout config on a document that is already open.
    SetLayoutConfig { .. } => M::VIEW ; (font_id: T::Exempt("font registry key, never stored"), base_direction: T::Exempt("enum spelling, parsed and never stored"), align: T::Exempt("enum spelling, parsed and never stored")),
    RequestPaint { .. } => M::QUERY ; (),
    ExpandLayout { .. } => M::VIEW ; (),
    // Issue #376 — fonts' bytes are leaked for a `'static` face; unloading
    // needs owned font storage first.
    UnloadFont { .. } => M::VIEW.body_only().stub(376) ; (id: T::Exempt("font registry key, never stored")),
    RequestStats => M::QUERY ; (),
    // ---- Phase 4 §7 ------------------------------------------------------------
    HitTest { .. } => M::QUERY ; (),
    HitTestInPage { .. } => M::QUERY ; (),
    // Issue #387 — pointer gestures land where the user is looking: the
    // caret they leave is never scrolled into view.
    // Issue #708 - a pixel point resolves only against the laid-out
    // document: every pointer selection is journalled resolved.
    PlaceCaretAtPoint { .. } => M::SELECT.no_reveal().journal_resolved() ; (),
    ExtendSelectionToPoint { .. } => M::SELECT.no_reveal().journal_resolved() ; (),
    // Issue #342 — was read-only in EngineClient but logged by the worker.
    GetImageRects => M::QUERY ; (),
    SelectWordAt { .. } => M::SELECT.no_reveal().journal_resolved() ; (),
    SelectParagraphAt { .. } => M::SELECT.no_reveal().journal_resolved() ; (),
    SelectCellAt { .. } => M::SELECT.no_reveal().journal_resolved() ; (),
    DeleteAtCaret { .. } => M::EDIT.protection(P::Text).reach(R::Text) ; (),
    RequestAccessibilityDelta => M::QUERY ; (),
    GetSelectionAsClipboard { .. } => M::QUERY ; (),
    PastePlain { .. } => M::EDIT.protection(P::Text).reach(R::Text) ; (text: T::Body),
    // ---- Backlog sprint 1 ------------------------------------------------------
    SetParagraphAlign { .. } => M::FORMAT.protection(P::Recorded).reach(R::Paragraphs) ; (),
    SetParagraphDirection { .. } => M::FORMAT.protection(P::Recorded).reach(R::Paragraphs) ; (),
    // ---- Backlog sprint 7 ------------------------------------------------------
    PasteHtml { .. } => M::EDIT.protection(P::Text).reach(R::Text) ; (html: T::Exempt("repaired by the HTML parser (engine::html), not here")),
    // ---- Phase 5 PR 3 — tables ------------------------------------------------
    InsertTable { .. } => M::EDIT.protection(P::Recorded).reach(R::Insertion) ; (),
    DeleteTable { .. } => M::EDIT.protection(P::Recorded).reach(R::Table) ; (),
    InsertRow { .. } => M::EDIT.protection(P::Recorded).reach(R::Table) ; (),
    DeleteRow { .. } => M::EDIT.protection(P::Recorded).reach(R::Table) ; (),
    InsertColumn { .. } => M::EDIT.reach(R::Table) ; (),
    DeleteColumn { .. } => M::EDIT.reach(R::Table) ; (),
    MergeCells { .. } => M::EDIT.reach(R::Table) ; (),
    SplitCell { .. } => M::EDIT.reach(R::Table) ; (),
    SetCellShading { .. } => M::FORMAT.protection(P::Recorded).reach(R::Table) ; (),
    SetCellBorders { .. } => M::FORMAT.protection(P::Recorded).reach(R::Table) ; (),
    SetTableProperties { .. } => M::FORMAT.protection(P::Recorded).reach(R::Table) ; (),
    SetColumns { .. } => M::FORMAT.body_and_bands().protection(P::Recorded) ; (),
    InsertPageBreak { .. } => M::EDIT.body_and_bands().inserts().protection(P::Recorded).reach(R::Insertion) ; (),
    InsertSectionBreak { .. } => M::EDIT.body_only().inserts().protection(P::Recorded).reach(R::Insertion) ; (),
    // Issue #505 — reveals: the toolbar's Header / Footer buttons enter
    // a band that may be off screen (a footer below the viewport), and
    // Word scrolls the entry caret into view. A double-click entry parks
    // the caret on the band under the pointer, so its reveal at most
    // nudges the view by the reveal margin.
    // Issue #708 - the page's section and role come from the layout: the
    // journal records the band it resolved (`slot`).
    EnterHeaderFooter { .. } => M::SELECT.journal_resolved() ; (),
    // Issue #510 — leaving a band never scrolls: the shell's body
    // double-click exit places the caret under the pointer right behind
    // it (`PlaceCaretAtPoint`), and revealing the restored body selection
    // first would scroll the view away from where the user clicked (Esc /
    // Close keep the view too; the next keystroke reveals the caret).
    ExitHeaderFooter => M::SELECT.no_reveal() ; (),
    SetHeaderFooterLink { .. } => M::FORMAT ; (),
    // Issue #750 - in an open header they enter the band its page now shows.
    SetTitlePage { .. } => M::FORMAT.journal_resolved().protection(P::Recorded) ; (),
    SetEvenOddHeaders { .. } => M::FORMAT.journal_resolved() ; (),
    InsertField { .. } => M::EDIT.reads_clock().inserts().protection(P::Recorded).reach(R::Insertion) ; (),
    InsertFootnote { .. } => M::EDIT.body_only().inserts().protection(P::Recorded).reach(R::Insertion) ; (),
    InsertEndnote { .. } => M::EDIT.body_only().inserts().protection(P::Recorded).reach(R::Insertion) ; (),
    InsertTextBox { .. } => M::EDIT.body_only().inserts().protection(P::Recorded).reach(R::Insertion) ; (),
    SetRenderDate { .. } => M::VIEW ; (),
    UpdateFields => M::FORMAT.reads_clock().protection(P::Recorded) ; (),
    SetFieldCodeView { .. } => M::SELECT.no_reveal() ; (),
    SetFieldInstruction { .. } => M::EDIT.protection(P::Recorded).reach(R::Insertion) ; (instruction: T::Line),
    // Issues #862 / #448 - form content: `forms` protection admits it.
    SetControlValue { .. } => M::EDIT.no_reveal().protection(P::Text).reach(R::Text) ; (),
    InsertToc { .. } => M::EDIT.body_only().inserts().protection(P::Recorded).reach(R::Insertion) ; (),
    SetParagraphBorders { .. } => M::FORMAT.protection(P::Recorded).reach(R::Paragraphs) ; (),
    SetPageMargins { .. } => M::FORMAT.body_and_bands().protection(P::Recorded) ; (),
    SetPageOrientation { .. } => M::FORMAT.body_and_bands().protection(P::Recorded) ; (),
    SetSectionDirection { .. } => M::FORMAT.body_and_bands().protection(P::Recorded) ; (),
    // Issue #865 - Layout > Page Borders and Line Numbers.
    SetPageBorders { .. } => M::FORMAT.body_and_bands().protection(P::Recorded) ; (),
    SetLineNumbering { .. } => M::FORMAT.body_and_bands().protection(P::Recorded) ; (),
    SuppressLineNumbers { .. } => M::FORMAT.body_only().protection(P::Recorded).reach(R::Paragraphs) ; (),
    // The letter's size reads the loaded fonts: journalled with it.
    SetDropCap { .. } => M::EDIT.body_only().no_reveal().journal_resolved().reach(R::Paragraphs) ; (drop_cap: T::Nested),
    SetPageSetup { .. } => M::FORMAT.body_and_bands().protection(P::Recorded) ; (),
    ToggleList { .. } => M::FORMAT.protection(P::Recorded).reach(R::Paragraphs) ; (),
    ChangeListLevel { .. } => M::FORMAT.protection(P::Recorded).reach(R::Paragraphs) ; (),
    // Issue #768 - Tab on a list's first item (through TabKey).
    ShiftListIndent { .. } => M::FORMAT.reach(R::Paragraphs) ; (),
    // Issue #744 - Restart at 1 / Continue numbering.
    SetListNumbering { .. } => M::FORMAT.protection(P::Recorded).reach(R::Paragraphs) ; (),
    SetParagraphIndent { .. } => M::FORMAT.protection(P::Recorded).reach(R::Paragraphs) ; (),
    SetLineSpacing { .. } => M::FORMAT.protection(P::Recorded).reach(R::Paragraphs) ; (),
    SetParagraphSpacing { .. } => M::FORMAT.protection(P::Recorded).reach(R::Paragraphs) ; (),
    SetParagraphShading { .. } => M::FORMAT.protection(P::Recorded).reach(R::Paragraphs) ; (),
    // Issue #368 - review mode covers every story: a header, footer, note
    // or text box records like the body, and a decision reaches any story
    // from any other.
    ToggleTrackChanges { .. } => M::FORMAT.protection(P::ReviewToggle) ; (),
    AcceptRevision { .. } => M::EDIT.protection(P::Resolve) ; (),
    RejectRevision { .. } => M::EDIT.protection(P::Resolve) ; (),
    AcceptAllRevisions => M::EDIT.protection(P::Resolve) ; (),
    RejectAllRevisions => M::EDIT.protection(P::Resolve) ; (),
    InsertComment { .. } => M::FORMAT.body_only().protection(P::Comment) ; (text: T::Body, author: T::Line),
    // Issue #1166 - these name a comment by its id and touch no text, so an
    // open header, note or text box does not stand in their way.
    DeleteComment { .. } => M::FORMAT.protection(P::Comment) ; (),
    SetTabStops { .. } => M::FORMAT.protection(P::Recorded).reach(R::Paragraphs) ; (),
    SetReviewIdentity { .. } => M::VIEW ; (author: T::Line, date: T::Line),
    ApplyStyle { .. } => M::FORMAT.protection(P::Recorded).reach(R::Paragraphs) ; (style_id: T::Line),
    ResolveComment { .. } => M::FORMAT.protection(P::Comment) ; (),
    ReplyToComment { .. } => M::FORMAT.protection(P::Comment) ; (text: T::Body, author: T::Line),
    ModifyStyle { .. } => M::FORMAT.journal_named() ; (style_id: T::Line, properties: T::Nested),
    // Issue #472 - font setup, classified like LoadFont (replay needs it;
    // the shell also re-sends it after every boot / recovery).
    SetFontPriority { .. } => M::VIEW ; (priorities: T::Exempt("font registry ids, looked up and never stored")),
    // Epic #555 row 22 - the double / triple press and the drag after it.
    SelectUnitsInPage { .. } => M::SELECT.no_reveal().journal_resolved() ; (),
    // Issue #708 - the journal form of every resolved selection move: put
    // back the selection session the engine encoded. Layout-free (it IS
    // the resolved form), never on the facade.
    RestoreSelection { .. } => M::SELECT.no_reveal().stored() ; (),
    // Issue #664 - resolved into MoveCaret / ChangeListLevel / InsertText
    // (issue #768: or ShiftListIndent)
    // before any gate (the resolved command meets the story / protection
    // gates); the class applies only to the unresolved form, the no-op
    // Shift+Tab in body text, which the engine answers before the gates.
    TabKey { .. } => M::EDIT.protection(P::Text).reach(R::Text) ; (),
    // Issue #658 — the style menu's list (read-only).
    GetStyleGallery => M::QUERY ; (),
    // Issue #600 - InsertTable at the engine's live caret (the toolbar's).
    InsertTableAtCaret { .. } => M::EDIT.inserts().protection(P::Recorded).reach(R::Insertion) ; (),
    // Issue #864 - the Table Properties read-back (read-only).
    GetTableProperties => M::QUERY ; (),
    ApplyTableStyle { .. } => M::FORMAT.protection(P::Recorded).reach(R::Table) ;
        (style_id: T::Exempt("a style id the gallery lists")),
    GetTableStyleGallery { .. } => M::QUERY ; (),
    DistributeTable { .. } => M::FORMAT.journal_resolved().protection(P::Recorded).reach(R::Table) ; (),
    AutoFitTable { .. } => M::FORMAT.journal_resolved().protection(P::Recorded).reach(R::Table) ; (),
    SortTable { .. } => M::EDIT.protection(P::Recorded).reach(R::Table) ; (),
    // Issue #801 - run formatting, like ApplyFormatting.
    ApplyCharacterStyle { .. } => M::FORMAT.protection(P::Formatting).reach(R::Characters) ; (style_id: T::Line),
    // Issue #847 - the engine refines the class of these two: what touches
    // characters only is `Formatting` (`protection_gate`).
    ClearFormatting { .. } => M::FORMAT.protection(P::Recorded).reach(R::Paragraphs) ; (),
    // Session state a later command reads: logged, no document change.
    CopyFormatting => M::VIEW ; (),
    PasteFormatting => M::FORMAT.protection(P::Recorded).reach(R::Paragraphs) ; (),
    ChangeCase { .. } => M::FORMAT.protection(P::Text).reach(R::Characters) ; (),
    // Issue #848 - a font-size step is `Formatting`, refined like the above.
    FormatSelection { .. } => M::FORMAT.protection(P::Recorded).reach(R::Paragraphs) ; (),
    // Issue #866 - bookmarks. Going to one may enter a header, whose page
    // comes from the layout: the journal records the selection it left.
    GetCaptionContext { .. } => M::QUERY ; (),
    InsertCaption { .. } => M::EDIT.body_only().protection(P::Recorded).reach(R::Insertion) ; (label: T::Line, text: T::Line),
    InsertTableOfFigures { .. } => M::EDIT.body_only().inserts().protection(P::Recorded).reach(R::Insertion) ; (label: T::Line),
    GetReferenceTargets => M::QUERY ; (),
    InsertReference { .. } => M::EDIT.inserts().protection(P::Recorded).reach(R::Insertion) ; (bookmark: T::Exempt("compared with the document's bookmarks, never stored")),
    AddBookmark { .. } => M::FORMAT ; (name: T::Line),
    DeleteBookmark { .. } => M::FORMAT ; (name: T::Exempt("compared with the document's bookmarks, never stored")),
    // Issue #850 - Go to page. Which position starts page N is a fact of the
    // laid-out document, so the journal keeps the resolved selection; a
    // refused page leaves the story open (the command exits it, not the gate).
    GoToPage { .. } => M::SELECT.exits_story().journal_resolved() ; (),
    // Issues #850 / #846 - headings + bookmarks, in document order.
    GetDocumentOutline => M::QUERY ; (),

    /* Issue #845 — find and replace. A match is reached through the layout
    (the page a header is shown on), so the journal keeps the selection it
    left; a replacement reads only the document and the selection. */
    GetFindSeed => M::QUERY ; (),
    Find { .. } => M::QUERY ; (query: T::Exempt("compared with the document, never stored")),
    GetFindHighlights { .. } => M::QUERY ; (query: T::Exempt("compared with the document, never stored")),
    GoToMatch { .. } => M::SELECT.journal_resolved() ; (query: T::Exempt("compared with the document, never stored")),
    ReplaceMatch { .. } => M::EDIT.protection(P::Text).reach(R::Matches) ; (query: T::Exempt("compared with the document, never stored"), replacement: T::Body),
    ReplaceAllMatches { .. } => M::EDIT.protection(P::Text).reach(R::Matches) ; (query: T::Exempt("compared with the document, never stored"), replacement: T::Body),
    // Issue #846 - a link is formatting to the document's protection:
    // recorded under `trackedChanges`, refused under every other mode.
    SetLink { .. } => M::EDIT.protection(P::Formatting).reach(R::Link) ; (target: T::Nested, text: T::Line),
    RemoveLink => M::EDIT.protection(P::Formatting).reach(R::Link) ; (),
    GetLinkContext => M::QUERY ; (),
    ResolveLinkAtPoint { .. } => M::QUERY ; (),
    // Issues #149 / #850 / #866 - a header is entered on a page that shows
    // it, so the journal keeps the resolved selection.
    GoToPlace { .. } => M::SELECT.journal_resolved() ; (place: T::Exempt("compared with the document's bookmarks, never stored")),
    // Issue #860 - the page decorations of the whole document.
    SetPageColor { .. } => M::FORMAT ; (),
    SetWatermark { .. } => M::FORMAT ; (watermark: T::Nested),
    InsertHorizontalLine => M::EDIT.inserts().protection(P::Recorded).reach(R::Insertion) ; (),
    // Issues #1024 / #903 - an address of the document tree: no layout read.
    SelectObject { .. } => M::SELECT.no_reveal().stored() ; (story_rid: T::Exempt("compared with the story being edited, never stored")),
    // Issue #1050 - which kind of page the caret is on needs the layout, so
    // the journal keeps the answer.
    InsertPageNumbers { .. } => M::FORMAT.journal_resolved().protection(P::Recorded) ; (),
    RemovePageNumbers => M::FORMAT.protection(P::Recorded) ; (),
    SetPageNumbering { .. } => M::FORMAT.protection(P::Recorded) ; (format: T::Exempt("a w:fmt value, looked up in the table of formats")),
    // Issue #871 - where the page break goes.
    InsertColumnBreak => M::EDIT.body_and_bands().inserts().protection(P::Recorded).reach(R::Insertion) ; (),
    // Issue #47 - a view: no undo step, nothing a save writes. The page
    // changes under the reader, who looks at the page, not at the caret.
    SetMarkupView { .. } => M::SELECT.stored().no_reveal() ; (),
    // A header is entered on a page that shows it (as for `GoToMatch`), and
    // the view may change: the journal keeps the session it left.
    GoToChange { .. } => M::SELECT.stored().journal_resolved() ; (),
    ResolveSelectedChanges { .. } => M::EDIT.protection(P::Resolve).journal_resolved() ; (),
    // Issue #853 - crop, turn, mirror, size and place of a picture in one step.
    SetImageFraming { .. } => M::FORMAT.reach(R::Object) ; (),
    GetPictureDetails { .. } => M::QUERY.stored() ; (),
    // Issue #896 - the description may have several lines; the engine writes
    // them as character references (`engine::object_props`).
    SetImageAltText { .. } => M::FORMAT.reach(R::Object) ; (text: T::Body),
    // Issue #898.
    InsertEquation { .. } => M::EDIT.inserts().protection(P::Recorded).reach(R::Insertion) ; (linear: T::Line),
    SetEquationLayout { .. } => M::FORMAT.protection(P::Recorded).reach(R::Characters) ; (),
    // Issue #1064 - DeleteRow / DeleteColumn over the engine's live selection.
    DeleteTableSelection { .. } => M::EDIT.protection(P::Recorded).reach(R::Table) ; (),
    // Issue #921 - over the live selection, like the row sort.
    SortParagraphs { .. } => M::EDIT.reach(R::Paragraphs) ; (),
    GetTextFields { .. } => M::QUERY ; (),
    // Issue #133 - the page of the note is the layout's: as for `GoToMatch`.
    GoToNote => M::SELECT.journal_resolved() ; (),
    StepOut => M::SELECT.no_reveal().stored() ; (),
    StepIn => M::SELECT.stored() ; (),
    // Issue #938 - the palettes, and run formatting like ApplyFormatting.
    GetThemeColors => M::QUERY ; (),
    SetTextThemeColor { .. } => M::FORMAT.protection(P::Formatting).reach(R::Characters) ; (),
    // Issue #1180 - the text of one comment, named by its id.
    EditComment { .. } => M::FORMAT.protection(P::Comment) ; (text: T::Body),
    // Issue #1214 - the Paragraph dialog: read, and set over the selection.
    GetParagraphProperties => M::QUERY ; (),
    SetParagraphProperties { .. } => M::FORMAT.protection(P::Recorded).reach(R::Paragraphs) ; (),
    // Issue #1215 - a setting of the document, like the page colour.
    SetAutoHyphenation { .. } => M::FORMAT ; (),
    // Issue #445 - about the file, not the document: no undo step, and no
    // protection of the text keeps it from being set. The journal keeps it
    // without the password (`ts/src/engine/journal-safe.ts`).
    SetDocumentPassword { .. } => M::VIEW.stored() ; (),
    SetPictureWatermark { .. } => M::FORMAT ; (image: T::Nested),
    // Issue #1221 - over the live selection, like the list buttons.
    SetListFormat { .. } => M::FORMAT.protection(P::Recorded).reach(R::Paragraphs) ; (format: T::Nested),
    GetNumbering => M::QUERY ; (),
    // Issue #1224 - the styles, like ModifyStyle.
    SetHeadingNumbers { .. } => M::FORMAT ; (numbers: T::Nested),
    // Issue #1261 - paint; the page tells every engine anew (`TOLD_ANEW`).
    SetFormattingMarks { .. } => M::VIEW ; (names: T::Nested),
    ConvertTextToTable { .. } => M::EDIT.reach(R::Paragraphs) ; (),
    ConvertTableToText { .. } => M::EDIT.reach(R::Table) ; (),
    // Issue #1304 - like every picture command: the story is named.
    SetShapeLook { .. } => M::FORMAT.reach(R::Object) ; (),
    InsertShape { .. } => M::EDIT.inserts().protection(P::Recorded).reach(R::Insertion) ; (),
    // Issues #1298 / #1299 - like ApplyStyle and ModifyStyle.
    NewStyle { .. } => M::FORMAT.reach(R::Paragraphs) ; (name: T::Line, based_on: T::Line, next: T::Line),
    UpdateStyle { .. } => M::FORMAT.reach(R::Paragraphs) ; (style_id: T::Line),
    // Issue #1077 - goes wherever text does.
    InsertTextWrappingBreak => M::EDIT.inserts().protection(P::Recorded).reach(R::Insertion) ; (),
    // Issues #447 / #1343 - the journal keeps both without the password: that
    // it was right, and the hash the file has.
    StopProtection { .. } => M::FORMAT.protection(P::Exempt).journal_resolved() ; (),
    ProtectDocument { .. } => M::FORMAT.journal_resolved() ; (),
    // Issue #947.
    GetChart { .. } => M::QUERY.stored() ; (),
    SetChart { .. } => M::FORMAT.reach(R::Object) ; (data: T::Nested),
    // Issue #1339 - from an open note too, like the other section commands.
    SetNoteNumbering { .. } => M::FORMAT.protection(P::Recorded) ; (numbering: T::Nested),
    // Issue #1322 - a choice of this browser: the shell sends it again to
    // every new engine, so the journal does not keep it.
    SetCaretReading { .. } => M::VIEW.stored().unlogged() ; (),
    // Issue #947 - like InsertImage.
    InsertChart { .. } => M::EDIT.inserts().protection(P::Recorded).reach(R::Insertion) ; (data: T::Nested),
    GetTableFrames { .. } => M::QUERY ; (),
    MoveTableLine { .. } => M::FORMAT.journal_resolved().protection(P::Recorded).reach(R::Table) ; (),
    SelectTableLines { .. } => M::SELECT.no_reveal().stored() ; (),
    // Issue #1345 - ApplyFormatting, over the live selection.
    ApplyFormattingPatches { .. } => M::FORMAT.protection(P::Formatting).reach(R::Characters).journal_named() ; (patches: T::Nested),
    // Issue #1340 - about notes, not about the text the caret is in: the
    // handler asks the locks at each reference.
    ConvertNotes { .. } => M::EDIT.protection(P::Recorded) ; (),
    // Issue #1240 - rows are recorded, paragraphs refused, in review mode.
    MoveParagraphs { .. } => M::EDIT.protection(P::Recorded).reach(R::Paragraphs) ; (),
    // Issue #1237 - like the other picture tools: nothing is recorded.
    ReplacePicture { .. } => M::FORMAT.reach(R::Object) ; (image: T::Nested),
    // Issue #1348 - the dialog that edits a style.
    GetStyleProperties { .. } => M::QUERY ; (style_id: T::Line),
    // Issue #1300 - the styles, like ModifyStyle.
    DeleteStyle { .. } => M::FORMAT ; (style_id: T::Line),
    // Issue #1356.
    SplitTable => M::EDIT.reach(R::Table) ; (),
    // Issue #1355.
    SplitCells { .. } => M::EDIT.reach(R::Table) ; (),
    // Issue #1239 - a cut and a paste, let go where the user is looking. The
    // handler asks the locks at both places.
    DropSelection { .. } => M::EDIT.protection(P::Recorded).reach(R::Text).no_reveal().journal_resolved() ; (),
}

impl CommandKind {
    /// This kind's metadata.
    pub const fn meta(self) -> &'static CommandMeta {
        &COMMAND_META[self as usize]
    }

    /// The serde wire tag (`#[serde(rename_all = "SCREAMING_SNAKE_CASE")]`
    /// on `Command`), e.g. `"INSERT_TEXT"` — the TS `Command['type']`.
    pub fn wire_name(self) -> String {
        screaming_snake(self.name())
    }

    /// Look a kind up by its wire tag.
    pub fn from_wire_name(wire: &str) -> Option<CommandKind> {
        CommandKind::ALL
            .iter()
            .copied()
            .find(|k| k.wire_name() == wire)
    }
}

impl Command {
    /// This command's [`CommandMeta`].
    pub const fn meta(&self) -> &'static CommandMeta {
        self.kind().meta()
    }
}

/// serde's `SCREAMING_SNAKE_CASE` for a `PascalCase` variant identifier:
/// an underscore before every interior uppercase letter, then uppercase.
fn screaming_snake(ident: &str) -> String {
    let mut out = String::with_capacity(ident.len() + 8);
    for (i, ch) in ident.char_indices() {
        if i > 0 && ch.is_uppercase() {
            out.push('_');
        }
        out.push(ch.to_ascii_uppercase());
    }
    out
}

/// Repository path (from the workspace root) of the generated TS module.
pub const TS_MODULE_PATH: &str = "packages/core/src/commandMeta.generated.ts";

fn ts_status(status: CommandStatus) -> String {
    match status {
        CommandStatus::Implemented => "{ kind: 'implemented' }".to_string(),
        CommandStatus::Partial { issue } => format!("{{ kind: 'partial', issue: {issue} }}"),
        CommandStatus::Stub { issue } => format!("{{ kind: 'stub', issue: {issue} }}"),
    }
}

fn ts_story(story: StoryPolicy) -> &'static str {
    match story {
        StoryPolicy::Allowed => "allowed",
        StoryPolicy::BodyOnly => "body_only",
        StoryPolicy::BodyAndBands => "body_and_bands",
        StoryPolicy::ExitsStory => "exits_story",
    }
}

fn ts_journal(form: JournalForm) -> &'static str {
    match form {
        JournalForm::AsSent => "as_sent",
        JournalForm::Resolved => "resolved",
        JournalForm::Named => "named",
        JournalForm::Step => "step",
    }
}

fn ts_protection(class: ProtectionClass) -> &'static str {
    match class {
        ProtectionClass::Exempt => "exempt",
        ProtectionClass::Comment => "comment",
        ProtectionClass::Text => "text",
        ProtectionClass::Formatting => "formatting",
        ProtectionClass::Recorded => "recorded",
        ProtectionClass::ReviewToggle => "review_toggle",
        ProtectionClass::Other => "other",
        ProtectionClass::Resolve => "resolve",
    }
}

fn ts_reach(reach: Reach) -> &'static str {
    match reach {
        Reach::Outside => "outside",
        Reach::Text => "text",
        Reach::Matches => "matches",
        Reach::Characters => "characters",
        Reach::Paragraphs => "paragraphs",
        Reach::Table => "table",
        Reach::Object => "object",
        Reach::Insertion => "insertion",
        Reach::Link => "link",
    }
}

fn ts_union(kinds: impl Iterator<Item = CommandKind>) -> String {
    let names: Vec<String> = kinds.map(|k| format!("'{}'", k.wire_name())).collect();
    if names.is_empty() {
        "never".to_string()
    } else {
        names.join(" | ")
    }
}

/// Render `packages/core/src/commandMeta.generated.ts` — the TS view of
/// [`COMMAND_META`] the worker, `EngineClient` and the `@nge/core` facade
/// map consume. A plain module with a type-only import, so the worker can
/// import it without loading the wasm package or Solid.
pub fn render_ts_module() -> String {
    let mut out = String::new();
    out.push_str(
        "/* GENERATED by crates/bridge/src/meta.rs (`render_ts_module`) — DO NOT EDIT.\n\
         \x20* Regenerate: NGE_UPDATE_COMMAND_META=1 cargo test -p bridge\n\
         \x20* `cargo test -p bridge` fails while this file is stale (issue #342). */\n\
         import type { Command } from './types';\n\
         \n\
         export type CommandType = Command['type'];\n\
         \n\
         /** How far a command's engine behaviour is real (`bridge::CommandStatus`). */\n\
         export type CommandStatus =\n\
         \x20   | { readonly kind: 'implemented' }\n\
         \x20   | { readonly kind: 'partial'; readonly issue: number }\n\
         \x20   | { readonly kind: 'stub'; readonly issue: number };\n\
         \n\
         /** Story-mode behaviour (`bridge::StoryPolicy`, `Engine::story_gate`). */\n\
         export type StoryPolicy = 'allowed' | 'body_only' | 'body_and_bands' | 'exits_story';\n\
         \n\
         /** What the event log records for a logged command (`bridge::JournalForm`,\n\
         \x20*  issue #708): the command as sent, or the engine's resolved effect\n\
         \x20*  (`Engine.journal_entry`) for a command resolved against the layout, or\n\
         \x20*  the command with the font it picks by name (issue #430, also from\n\
         \x20*  there; as sent it replays too), or an Undo / Redo, which is the\n\
         \x20*  selection it left when it had no step to take (issue #1428). */\n\
         export type JournalForm = 'as_sent' | 'resolved' | 'named' | 'step';\n\
         \n\
         /** What an enforced document protection lets through\n\
         \x20*  (`bridge::ProtectionClass`, issue #345). */\n\
         export type ProtectionClass =\n\
         \x20   | 'exempt'\n\
         \x20   | 'comment'\n\
         \x20   | 'text'\n\
         \x20   | 'formatting'\n\
         \x20   | 'recorded'\n\
         \x20   | 'review_toggle'\n\
         \x20   | 'other'\n\
         \x20   | 'resolve';\n\
         \n\
         /** What of the text a command changes (`bridge::Reach`, issue #1045). */\n\
         export type Reach =\n\
         \x20   | 'outside'\n\
         \x20   | 'text'\n\
         \x20   | 'matches'\n\
         \x20   | 'characters'\n\
         \x20   | 'paragraphs'\n\
         \x20   | 'table'\n\
         \x20   | 'object'\n\
         \x20   | 'insertion'\n\
         \x20   | 'link';\n\
         \n\
         /** One command's dispatch metadata (`bridge::CommandMeta`). */\n\
         export interface CommandMeta {\n\
         \x20   /** The Rust `Command` variant identifier. */\n\
         \x20   readonly variant: string;\n\
         \x20   readonly mutates_doc: boolean;\n\
         \x20   readonly moves_selection: boolean;\n\
         \x20   /** Kept in the worker's durable event log (replayed on recovery). */\n\
         \x20   readonly logged: boolean;\n\
         \x20   /** Issue #708 — journalled as sent or as the engine's resolved effect. */\n\
         \x20   readonly journal: JournalForm;\n\
         \x20   /** Never changes engine state; excluded from `writesInFlight`. */\n\
         \x20   readonly read_only: boolean;\n\
         \x20   /** The next snapshot is the new document's pinned base (#268). */\n\
         \x20   readonly new_document: boolean;\n\
         \x20   readonly story: StoryPolicy;\n\
         \x20   readonly status: CommandStatus;\n\
         \x20   /** Issue #345 — what document protection lets through. */\n\
         \x20   readonly protection: ProtectionClass;\n\
         \x20   /** Issue #1045 — what a locked content control refuses. */\n\
         \x20   readonly reach: Reach;\n\
         \x20   /** Issues #793 / #751 — evaluates DATE / TIME fields: posted with\n\
         \x20    *  the time it was issued (`render-clock.ts`). */\n\
         \x20   readonly reads_clock: boolean;\n\
         }\n\n",
    );
    let stubs = CommandKind::ALL
        .iter()
        .copied()
        .filter(|k| matches!(k.meta().status, CommandStatus::Stub { .. }));
    let partials = CommandKind::ALL
        .iter()
        .copied()
        .filter(|k| matches!(k.meta().status, CommandStatus::Partial { .. }));
    out.push_str(&format!(
        "/** Commands that answer a placeholder error for every input. The\n\
         \x20*  `@nge/core` facade map types these as `'stub'` only, so no facade\n\
         \x20*  method can dispatch one (issue #338). */\n\
         export type StubCommandType = {};\n\n",
        ts_union(stubs)
    ));
    out.push_str(&format!(
        "/** Commands real for only part of their input space. */\n\
         export type PartialCommandType = {};\n\n",
        ts_union(partials)
    ));
    out.push_str("export const COMMAND_META: { readonly [K in CommandType]: CommandMeta } = {\n");
    for kind in CommandKind::ALL {
        let m = kind.meta();
        out.push_str(&format!(
            "    {}: {{ variant: '{}', mutates_doc: {}, moves_selection: {}, logged: {}, \
             journal: '{}', read_only: {}, new_document: {}, story: '{}', status: {}, \
             protection: '{}', reach: '{}', reads_clock: {} }},\n",
            kind.wire_name(),
            kind.name(),
            m.mutates_doc,
            m.moves_selection,
            m.logged,
            ts_journal(m.journal),
            m.read_only,
            m.new_document,
            ts_story(m.story),
            ts_status(m.status),
            ts_protection(m.protection),
            ts_reach(m.reach),
            m.reads_clock,
        ));
    }
    out.push_str("};\n\n");
    /* Issue #345 — the admission table, so a UI can gate controls the
    open document's protection will refuse. */
    out.push_str(
        "/** Issue #345 — the protection classes each enforced mode admits\n\
         \x20*  (`bridge::ProtectionClass::admitted_by`); the engine refines\n\
         \x20*  `text` (form-field content only under `forms`, recordable edits\n\
         \x20*  only under `trackedChanges`) and `review_toggle` (only ON). */\n\
         export const PROTECTION_ADMITS: { readonly [mode: string]: readonly ProtectionClass[] } = {\n",
    );
    let admits = |out: &mut String,
                  admitted: fn(ProtectionClass, crate::ProtectionMode) -> bool| {
        for mode in crate::ProtectionMode::ALL {
            let classes: Vec<String> = ProtectionClass::ALL
                .iter()
                .filter(|c| admitted(**c, *mode))
                .map(|c| format!("'{}'", ts_protection(*c)))
                .collect();
            out.push_str(&format!(
                "    {}: [{}],\n",
                mode.wire_name(),
                classes.join(", ")
            ));
        }
        out.push_str("};\n\n");
    };
    admits(&mut out, ProtectionClass::admitted_by);
    out.push_str(
        "/** Issue #368 — the same while a header, footer, note or text box is\n\
         \x20*  being edited (`bridge::ProtectionClass::admitted_in_story_by`). */\n\
         export const PROTECTION_ADMITS_IN_STORY: { readonly [mode: string]: readonly ProtectionClass[] } = {\n",
    );
    admits(&mut out, ProtectionClass::admitted_in_story_by);
    let original: Vec<String> = ProtectionClass::ALL
        .iter()
        .filter(|c| c.admitted_in_original_view())
        .map(|c| format!("'{}'", ts_protection(*c)))
        .collect();
    out.push_str(&format!(
        "/** Issue #47 — the classes the Original view admits\n\
         \x20*  (`bridge::ProtectionClass::admitted_in_original_view`). */\n\
         export const ORIGINAL_VIEW_ADMITS: readonly ProtectionClass[] = [{}];\n\n",
        original.join(", ")
    ));
    out.push_str(
        "/** A conservative stand-in for a type the table does not know (a\n\
         \x20*  newer/older wire message): logged, counted as a write. */\n\
         const UNKNOWN_COMMAND_META: CommandMeta = {\n\
         \x20   variant: 'Unknown',\n\
         \x20   mutates_doc: true,\n\
         \x20   moves_selection: true,\n\
         \x20   logged: true,\n\
         \x20   journal: 'as_sent',\n\
         \x20   read_only: false,\n\
         \x20   new_document: false,\n\
         \x20   story: 'body_only',\n\
         \x20   status: { kind: 'implemented' },\n\
         \x20   protection: 'other',\n\
         \x20   reach: 'text',\n\
         \x20   reads_clock: false,\n\
         };\n\
         \n\
         /** Metadata for a runtime command type — `UNKNOWN_COMMAND_META` when\n\
         \x20*  the string is not a known `Command['type']`. */\n\
         export function commandMeta(type: string): CommandMeta {\n\
         \x20   return Object.prototype.hasOwnProperty.call(COMMAND_META, type)\n\
         \x20       ? COMMAND_META[type as CommandType]\n\
         \x20       : UNKNOWN_COMMAND_META;\n\
         }\n\
         \n\
         /** Issue #345 — whether an enforced protection `mode` (the\n\
         \x20*  `SELECTION_CHANGED.protection` value) can admit command `type` at\n\
         \x20*  all (`inStory`: while a header, footer, note or text box is being\n\
         \x20*  edited); `true` for an unprotected document. A `true` for a `text` /\n\
         \x20*  `review_toggle` command is not a promise: the engine refines it. */\n\
         export function protectionAdmits(\n\
         \x20   mode: string | undefined,\n\
         \x20   type: string,\n\
         \x20   inStory = false,\n\
         ): boolean {\n\
         \x20   if (mode === undefined) return true;\n\
         \x20   const admitted = (inStory ? PROTECTION_ADMITS_IN_STORY : PROTECTION_ADMITS)[mode];\n\
         \x20   return admitted === undefined || admitted.includes(commandMeta(type).protection);\n\
         }\n",
    );
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::BTreeSet;

    /// Issue #342 — the same pin as `fuzz/src/command_gen.rs`'s
    /// `all_variant_names_equals_classifier_coverage`: `Command::kind()`'s
    /// match has no wildcard, so `CommandKind::ALL` is the full variant
    /// list; update this when `Command` gains or loses a variant (and
    /// classify the new variant above).
    const EXPECTED_VARIANT_COUNT: usize = 216;

    #[test]
    fn command_meta_is_exhaustive() {
        assert_eq!(
            CommandKind::ALL.len(),
            EXPECTED_VARIANT_COUNT,
            "CommandKind mirrors every Command variant (crates/bridge/src/command.rs)"
        );
        assert_eq!(COMMAND_META.len(), CommandKind::ALL.len());
        let mut seen = BTreeSet::new();
        for (i, kind) in CommandKind::ALL.iter().enumerate() {
            assert_eq!(*kind as usize, i, "ALL is in declaration order");
            assert!(
                seen.insert(kind.wire_name()),
                "duplicate wire name {kind:?}"
            );
            assert_eq!(CommandKind::from_wire_name(&kind.wire_name()), Some(*kind));
        }
    }

    /// Issue #387 — the caret scroller follows keyboard navigation, typing
    /// and edits, never a pointer gesture, Ctrl+A or a view change; and
    /// only a command that can move the caret can ask for a reveal.
    #[test]
    fn caret_reveal_follows_keyboard_and_edits_not_pointer_or_view() {
        use CommandKind as K;
        for k in [
            K::MoveCaret,
            K::InsertText,
            K::DeleteAtCaret,
            K::SplitParagraph,
            K::PastePlain,
            K::PasteHtml,
            K::Undo,
            K::Redo,
            K::EndComposition,
            K::SetSelection,
            K::EnterHeaderFooter,
            K::GoToPage,
            K::GoToMatch,
            K::ReplaceMatch,
        ] {
            assert!(k.meta().reveals_caret, "{k:?} reveals the caret");
        }
        for k in [
            K::PlaceCaretAtPoint,
            K::ExtendSelectionToPoint,
            K::SelectWordAt,
            K::SelectParagraphAt,
            K::SelectUnitsInPage,
            K::SelectCellAt,
            K::SelectObject,
            K::SelectTableLines,
            K::MoveTableLine,
            K::ExitHeaderFooter,
            K::SelectAll,
            K::SetZoom,
            K::SetDeviceScale,
            K::SetLayoutConfig,
            K::ExpandLayout,
            K::RequestPaint,
            K::ToggleFormatting,
            K::HitTest,
        ] {
            assert!(!k.meta().reveals_caret, "{k:?} leaves the view alone");
        }
        for k in CommandKind::ALL {
            assert!(
                !k.meta().reveals_caret || k.meta().moves_selection,
                "{k:?} reveals a caret it cannot move"
            );
        }
    }

    /// The wire names match serde's own rename for every unit variant we
    /// can construct without payload (struct variants share the rule; the
    /// generated TS table is additionally checked against the tsify union
    /// by `tsc`, whose mapped type rejects a misspelt key).
    #[test]
    fn wire_names_match_serde() {
        for (cmd, kind) in [
            (Command::Ping, CommandKind::Ping),
            (Command::SaveDocx, CommandKind::SaveDocx),
            (Command::GetImageRects, CommandKind::GetImageRects),
            (
                Command::RequestAccessibilityDelta,
                CommandKind::RequestAccessibilityDelta,
            ),
            (Command::AcceptAllRevisions, CommandKind::AcceptAllRevisions),
            (Command::ExitHeaderFooter, CommandKind::ExitHeaderFooter),
        ] {
            assert_eq!(cmd.kind(), kind);
            let json = serde_json::to_value(&cmd).unwrap();
            assert_eq!(json["type"], kind.wire_name());
        }
        assert_eq!(CommandKind::HitTestInPage.wire_name(), "HIT_TEST_IN_PAGE");
        assert_eq!(CommandKind::ExportPdf.wire_name(), "EXPORT_PDF");
        assert_eq!(CommandKind::InsertToc.wire_name(), "INSERT_TOC");
    }

    /// Internal consistency of the flags.
    #[test]
    fn command_meta_flags_are_consistent() {
        for kind in CommandKind::ALL {
            let m = kind.meta();
            if m.read_only {
                assert!(
                    !m.mutates_doc && !m.moves_selection && !m.new_document,
                    "{kind:?}: read-only commands change nothing"
                );
            }
            /* Recovery replays the log tail: anything that changes state a
            later command depends on must be logged — except the recovery
            primitive itself (issue #85). */
            if (m.mutates_doc || m.moves_selection) && *kind != CommandKind::Recover {
                assert!(
                    m.logged,
                    "{kind:?}: a state-changing command must be logged"
                );
            }
            if m.logged && m.read_only {
                assert_eq!(
                    *kind,
                    CommandKind::Ping,
                    "only PING is logged while read-only"
                );
            }
            if m.new_document {
                assert!(m.mutates_doc && m.moves_selection && m.logged, "{kind:?}");
            }
            /* Issue #345 — protection classes. */
            if !m.mutates_doc {
                assert_eq!(
                    m.protection,
                    ProtectionClass::Exempt,
                    "{kind:?}: a command that cannot change the document is never refused"
                );
            }
            if m.new_document {
                assert_eq!(m.protection, ProtectionClass::Exempt, "{kind:?}");
            }
            if m.mutates_doc && m.protection == ProtectionClass::Exempt {
                assert!(
                    m.new_document
                        || matches!(
                            kind,
                            CommandKind::Undo
                                | CommandKind::Redo
                                | CommandKind::Recover
                                | CommandKind::StopProtection
                        ),
                    "{kind:?}: only document replacements, history and the end of the \
                     protection are exempt"
                );
            }
        }
    }

    /// Issue #1024 — a command named "insert" says whether it goes behind a
    /// selected picture, or why the picture is its subject.
    #[test]
    fn every_insert_says_where_it_goes_with_a_picture_selected() {
        use CommandKind as K;
        let otherwise = [
            // A place of their own: a block index, the table of the selection,
            // the header or footer.
            K::InsertTable,
            K::InsertRow,
            K::InsertColumn,
            K::InsertPageNumbers,
            // About what is selected.
            K::InsertComment,
            K::InsertCaption,
        ];
        for kind in CommandKind::ALL {
            let m = kind.meta();
            if kind.name().starts_with("Insert") {
                assert_eq!(
                    m.inserts,
                    !otherwise.contains(kind),
                    "{kind:?}: `.inserts()`, or a line here that says why not"
                );
            }
            assert!(
                !m.inserts || (m.moves_selection && m.logged && !m.new_document),
                "{kind:?}: what is put in leaves the caret behind it"
            );
        }
        for kind in [K::SplitParagraph, K::BeginComposition] {
            assert!(kind.meta().inserts, "{kind:?} is typing");
        }
        for kind in [K::PastePlain, K::PasteHtml, K::ReplaceRange] {
            assert!(!kind.meta().inserts, "{kind:?} replaces what is selected");
        }
    }

    /// Issue #1045 — a command that changes the document says what of the text
    /// it changes ([`Reach`]), or stands here because no content control can
    /// hold it.
    #[test]
    fn what_changes_the_document_says_what_of_the_text() {
        use CommandKind as K;
        let outside: Vec<CommandKind> = CommandKind::ALL
            .iter()
            .copied()
            .filter(|k| k.meta().mutates_doc && k.meta().protection != ProtectionClass::Exempt)
            .filter(|k| k.meta().reach == Reach::Outside)
            .collect();
        assert_eq!(
            outside,
            [
                K::SetColumns,
                K::SetHeaderFooterLink,
                K::SetTitlePage,
                K::SetEvenOddHeaders,
                K::UpdateFields,
                K::SetPageMargins,
                K::SetPageOrientation,
                K::SetSectionDirection,
                K::SetPageBorders,
                K::SetLineNumbering,
                K::SetPageSetup,
                K::ToggleTrackChanges,
                K::AcceptRevision,
                K::RejectRevision,
                K::AcceptAllRevisions,
                K::RejectAllRevisions,
                K::InsertComment,
                K::DeleteComment,
                K::ResolveComment,
                K::ReplyToComment,
                K::ModifyStyle,
                K::AddBookmark,
                K::DeleteBookmark,
                K::SetPageColor,
                K::SetWatermark,
                K::InsertPageNumbers,
                K::RemovePageNumbers,
                K::SetPageNumbering,
                K::ResolveSelectedChanges,
                K::EditComment,
                K::SetAutoHyphenation,
                K::SetPictureWatermark,
                K::SetHeadingNumbers,
                K::ProtectDocument,
                K::SetNoteNumbering,
                K::ConvertNotes,
                K::DeleteStyle,
            ],
            "`.reach(..)`, or a line here"
        );
        for k in CommandKind::ALL {
            let m = k.meta();
            assert!(
                m.mutates_doc || m.reach == Reach::Outside,
                "{k:?} changes nothing"
            );
            /* Run formatting is what the characters-only refusal is about. */
            if m.protection == ProtectionClass::Formatting {
                assert!(matches!(m.reach, Reach::Characters | Reach::Link), "{k:?}");
            }
        }
    }

    /// Issues #793 / #751 — exactly the commands that evaluate DATE /
    /// TIME fields are posted with a clock. The clock itself is a logged
    /// command, so the journal can hold it in front of the command that
    /// read it.
    #[test]
    fn clock_reading_commands_are_the_ones_that_evaluate_fields() {
        use CommandKind as K;
        let readers: Vec<CommandKind> = CommandKind::ALL
            .iter()
            .copied()
            .filter(|k| k.meta().reads_clock)
            .collect();
        assert_eq!(
            readers,
            [
                K::LoadDocx,
                K::SaveDocx,
                K::OpenDocument,
                K::SaveDocument,
                K::ExportPdf,
                K::CloseDocument,
                K::InsertField,
                K::UpdateFields,
            ],
            "a command that starts (or stops) evaluating DATE / TIME fields is reclassified here"
        );
        let clock = K::SetRenderDate.meta();
        assert!(clock.logged && !clock.reads_clock && !clock.mutates_doc);
    }

    /// Issue #708 — the journal classification: exactly the commands
    /// whose effect resolves against the laid-out document (a pixel
    /// point, the line geometry, the page a band belongs to) are
    /// journalled as the engine's resolved effect; that form
    /// (`RestoreSelection`) is itself journalled as sent, never resolved
    /// again; and only a logged, selection-moving command can be resolved
    /// (the resolved form restores a selection session).
    #[test]
    fn layout_dependent_commands_are_journalled_resolved() {
        use CommandKind as K;
        let resolved: Vec<CommandKind> = CommandKind::ALL
            .iter()
            .copied()
            .filter(|k| k.meta().journal == JournalForm::Resolved)
            .collect();
        assert_eq!(
            resolved,
            [
                K::SetImageWrap,
                K::MoveCaret,
                K::PlaceCaretAtPoint,
                K::ExtendSelectionToPoint,
                K::SelectWordAt,
                K::SelectParagraphAt,
                K::SelectCellAt,
                K::EnterHeaderFooter,
                K::SetTitlePage,
                K::SetEvenOddHeaders,
                K::SetDropCap,
                K::SelectUnitsInPage,
                K::DistributeTable,
                K::AutoFitTable,
                K::GoToPage,
                K::GoToMatch,
                K::GoToPlace,
                K::InsertPageNumbers,
                K::GoToChange,
                K::ResolveSelectedChanges,
                K::GoToNote,
                K::StopProtection,
                K::ProtectDocument,
                K::MoveTableLine,
                K::DropSelection,
            ],
            "a new layout-dependent command is journalled resolved (and the engine's \
             `journal_entry` knows its resolved form)"
        );
        for k in &resolved {
            let m = k.meta();
            /* Issues #864 / #1050 / #137 / #750 — these carry what they read
            off the layout; issue #47 — a decision the change it was about;
            issue #447 — what became of a password. */
            let carries = matches!(
                k,
                K::SetImageWrap
                    | K::SetTitlePage
                    | K::SetEvenOddHeaders
                    | K::DistributeTable
                    | K::AutoFitTable
                    | K::MoveTableLine
                    | K::InsertPageNumbers
                    | K::ResolveSelectedChanges
                    | K::StopProtection
                    | K::ProtectDocument
            );
            assert!(m.logged && (m.moves_selection || carries), "{k:?}");
        }
        /* Issue #430 — these pick a font, and need no layout for it. */
        let named: Vec<CommandKind> = CommandKind::ALL
            .iter()
            .copied()
            .filter(|k| k.meta().journal == JournalForm::Named)
            .collect();
        assert_eq!(
            named,
            [
                K::ApplyFormatting,
                K::ModifyStyle,
                K::ApplyFormattingPatches
            ]
        );
        /* Issue #1428 — these are steps only when they took one. */
        for k in CommandKind::ALL {
            let steps = matches!(k, K::Undo | K::Redo);
            assert_eq!(k.meta().journal == JournalForm::Step, steps, "{k:?}");
        }
        let restore = K::RestoreSelection.meta();
        assert_eq!(restore.journal, JournalForm::AsSent);
        assert!(restore.logged && restore.moves_selection && !restore.mutates_doc);
        /* The point-less selection commands replay as sent: they are
        logical (a position, a whole document, a story). */
        for k in [
            K::SetSelection,
            K::ExtendSelection,
            K::SelectAll,
            K::ExitHeaderFooter,
            K::BeginComposition,
            K::UpdateComposition,
        ] {
            assert_eq!(k.meta().journal, JournalForm::AsSent, "{k:?}");
        }
        /* Unlogged commands are never journalled: their form is moot. */
        for k in CommandKind::ALL {
            if !k.meta().logged {
                assert_eq!(k.meta().journal, JournalForm::AsSent, "{k:?}");
            }
        }
    }

    /// Issue #345 — what each enforced mode admits.
    #[test]
    fn protection_admission_table() {
        use crate::ProtectionMode as Mode;
        use ProtectionClass as C;
        let admitted = |mode: Mode| -> Vec<ProtectionClass> {
            [
                C::Exempt,
                C::Comment,
                C::Text,
                C::Formatting,
                C::Recorded,
                C::ReviewToggle,
                C::Resolve,
                C::Other,
            ]
            .into_iter()
            .filter(|c| c.admitted_by(mode))
            .collect()
        };
        assert_eq!(admitted(Mode::ReadOnly), [C::Exempt]);
        assert_eq!(admitted(Mode::Comments), [C::Exempt, C::Comment]);
        assert_eq!(admitted(Mode::Forms), [C::Exempt, C::Text]);
        assert_eq!(
            admitted(Mode::TrackedChanges),
            [
                C::Exempt,
                C::Comment,
                C::Text,
                C::Formatting,
                C::Recorded,
                C::ReviewToggle
            ]
        );
        /* The comment commands are exactly the Comment class. */
        let comments: Vec<_> = CommandKind::ALL
            .iter()
            .filter(|k| k.meta().protection == C::Comment)
            .map(|k| k.name())
            .collect();
        assert_eq!(
            comments,
            [
                "InsertComment",
                "DeleteComment",
                "ResolveComment",
                "ReplyToComment",
                "EditComment"
            ]
        );
        assert_eq!(CommandKind::InsertText.meta().protection, C::Text);
        assert_eq!(
            CommandKind::ToggleTrackChanges.meta().protection,
            C::ReviewToggle
        );
        let resolves: Vec<_> = CommandKind::ALL
            .iter()
            .filter(|k| k.meta().protection == C::Resolve)
            .map(|k| k.name())
            .collect();
        assert_eq!(
            resolves,
            [
                "AcceptRevision",
                "RejectRevision",
                "AcceptAllRevisions",
                "RejectAllRevisions",
                "ResolveSelectedChanges"
            ]
        );
    }

    /// Issue #47 — the page of the Original view has no place to type to;
    /// what does not put anything on it goes on.
    #[test]
    fn the_original_view_admits_what_edits_nothing_on_its_page() {
        use CommandKind as K;
        for k in [
            K::InsertText,
            K::DeleteAtCaret,
            K::SplitParagraph,
            K::ToggleFormatting,
            K::InsertTableAtCaret,
            K::SetPageSetup,
            K::ReplaceMatch,
            K::EndComposition,
        ] {
            let class = k.meta().protection;
            assert!(!class.admitted_in_original_view(), "{k:?}");
        }
        for k in [
            K::SetSelection,
            K::Undo,
            K::Redo,
            K::SaveDocument,
            K::ExportPdf,
            K::InsertComment,
            K::ToggleTrackChanges,
            K::AcceptRevision,
            K::ResolveSelectedChanges,
            K::SetMarkupView,
            K::GoToChange,
            K::Find,
        ] {
            let class = k.meta().protection;
            assert!(class.admitted_in_original_view(), "{k:?}");
        }
    }

    /// Floor (issue #342): every gap names its tracking issue — the
    /// UNFILED sentinel is not allowed (#396 / #397 filed the last ones).
    #[test]
    fn every_gap_cites_an_issue() {
        let mut unfiled = Vec::new();
        for kind in CommandKind::ALL {
            if let Some(issue) = kind.meta().status.issue()
                && issue == UNFILED
            {
                unfiled.push(kind.name());
            }
        }
        assert!(
            unfiled.is_empty(),
            "UNFILED gaps {unfiled:?} — file a GitHub issue and cite its number"
        );
    }

    /// The committed TS module is the rendering of this table. Set
    /// `NGE_UPDATE_COMMAND_META=1` to rewrite it.
    #[test]
    fn generated_ts_module_is_current() {
        let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../..")
            .join(TS_MODULE_PATH);
        let want = render_ts_module();
        if std::env::var_os("NGE_UPDATE_COMMAND_META").is_some() {
            std::fs::write(&path, &want).expect("write the generated TS module");
            return;
        }
        let have = std::fs::read_to_string(&path).unwrap_or_default();
        assert!(
            have == want,
            "{TS_MODULE_PATH} is stale — regenerate with \
             `NGE_UPDATE_COMMAND_META=1 cargo test -p bridge`"
        );
    }
}
