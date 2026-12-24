//! `bridge` — RPC command/event types shared between the WASM engine and TS.
//!
//! The Phase 2 schema (PHASE_2_BRIDGE_MEMORY.md §4–§5) is layered **additively**
//! on top of the Phase 1 PoC subset: the Phase 1 commands/events are retained
//! and marked `// TODO: Deprecate in Phase 3`, so the visual-diff goldens and
//! test harnesses keep passing until the §4 `RequestPaint` pipeline exists.
//!
//! Module layout:
//! - [`common`] — types shared by both `Command` and `Event`.
//! - [`command`] — the `Command` enum + command-only payload types.
//! - [`event`] — the `Event` enum + event-only payload types.
//! - [`telemetry`] — the D5.7 telemetry schema (§11).
//! - [`finite`] — issue #407 the command-boundary finiteness guard
//!   ([`Command::first_non_finite`]).
//! - [`meta`] — issue #342 per-`Command` metadata (`CommandMeta`), the one
//!   source of truth for logged / read-only / story-safe / status.
//! - [`table`] — issue #864 the table tools' patches and read-back.
//! - [`review`] — issue #47 the views of tracked changes and the way to one.
//! - [`paragraph`] — issue #1214 the settings of paragraphs, for the dialog.
//! - [`password`] — issue #445 the password of the open document's file.
//! - [`shape`] — issue #1304 how a shape is painted, and what changes it.
//!
//! `tsify-next` notes: `Option<T>` renders as `T | undefined` in the generated
//! `.d.ts` — TS callers MUST pass `undefined`, not `null`. Binary `Vec<u8>`
//! fields carry `#[serde(with = "serde_bytes")]` + `#[tsify(type = "Uint8Array")]`
//! so they cross the wasm boundary as a `Uint8Array` instead of a number array.

mod command;
mod common;
mod event;
mod finite;
mod meta;
mod paragraph;
mod password;
mod review;
mod shape;
mod table;
mod telemetry;
mod text_fields;

pub use command::*;
pub use common::*;
pub use event::*;
pub use finite::*;
pub use meta::*;
pub use paragraph::*;
pub use password::*;
pub use review::*;
pub use shape::*;
pub use table::*;
pub use telemetry::*;
pub use text_fields::*;
