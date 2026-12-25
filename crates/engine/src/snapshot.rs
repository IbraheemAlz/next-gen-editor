//! Issue #85 — versioned crash-recovery snapshot envelope.
//!
//! Recovery doctrine (plans/PRD.md §4 track 4): recovery = **base snapshot +
//! replayed change log, persisted continuously**. This module owns the base
//! snapshot's *wire format*; what goes into the payload is the engine
//! shell's business (`engine-wasm` assembles its `EngineSnapshotV1` from the
//! document tree, the undo window, the selection and the story state and
//! hands it to [`encode`]).
//!
//! ## Envelope
//!
//! ```text
//! offset 0..4   MAGIC  b"NGES"
//! offset 4      FORMAT_VERSION (u8)
//! offset 5..    MessagePack payload, structs as NAMED maps (self-describing)
//! ```
//!
//! ## Versioning discipline — per-version defaults, no migration tool
//!
//! * The payload is MessagePack with **named** struct fields, so a reader
//!   can skip fields it does not know and fill fields it does not find.
//!   Every model struct carries `#[serde(default)]`; *adding* a field is
//!   therefore backwards compatible within a format version — an older
//!   snapshot simply reads the new field as its `Default`.
//! * When a field's historical *implicit* value differs from its `Default`,
//!   or a field changes meaning, bump [`FORMAT_VERSION`] and teach the
//!   reader's per-version defaults hook (`engine-wasm`
//!   `EngineSnapshotV1::apply_version_defaults`) what the older version
//!   implied. [`decode`] hands the version back next to the payload for
//!   exactly that purpose.
//! * There is no migration tool: a snapshot outside
//!   `MIN_SUPPORTED_VERSION..=FORMAT_VERSION` is refused
//!   ([`SnapshotError::UnsupportedVersion`]) and recovery falls back to the
//!   replay log alone.
//! * Never rename or repurpose a field; retire one by leaving it unread.
//!
//! ## Version history / migration notes
//!
//! * **v1** (issue #85) — the original envelope. Content keys were
//!   length + FNV-1a 64: the detached-package key `pkg-<len>-<fnv>`
//!   (`EngineSnapshotV1::package_hash`, #212) and `MediaRef::hash` (#134).
//! * **v2** (issue #269) — content keys are SHA-256: the package key is
//!   `sha256-<64 hex>` ([`crate::package::package_key`]) and a
//!   [`crate::MediaRef`] carries `sha256` (its `hash` field is retired —
//!   written as absent, read as `0`). No field changed meaning, so there
//!   is no per-version default: the v1 forms are recognised by SHAPE (the
//!   `pkg-` prefix, a `MediaRef` without `sha256`) and verified with the
//!   legacy FNV check, which is what keeps a snapshot persisted by the
//!   previous build recoverable. **One release only:** issue #316
//!   raises [`MIN_SUPPORTED_VERSION`] to 2 and deletes the FNV path
//!   (`package::legacy_*`, `MediaRef::hash`).
//! * **v3** (issue #860) — the page colour became part of the model
//!   (`DocumentSettings::page_color` / `display_background`) and the writer
//!   compares it with the source. A v1 / v2 snapshot has neither field, but
//!   its build carried both elements through byte for byte: absent meant "as
//!   the file says", never "none". The restore reads them back from the
//!   source (`format_docx::complete_restored_settings`), else the next save
//!   deletes the page colour. A setting NO command changes needs no version:
//!   that function fills it in at every restore. Once a command can take the
//!   value away, its absence is an answer in every version whose builds all
//!   knew it (issues #1426 / #1424: the protection since v3, the levels of the
//!   lists and the styles since v9).
//! * **v4** (issue #967) — a tracked change of a section became part of the
//!   model (`SectionProps::change`). An older snapshot keeps it in the bytes
//!   of the section alone, and the writer would take it for one accepted
//!   since: the same function reads it back from them.
//! * **v5** (issue #1080) — so did the vertical alignment of a section
//!   (`SectionProps::v_align`), in the same way and for the same reason: an
//!   older snapshot without it means "as the section's bytes say".
//! * **v6** (issue #1115) — the mark of a note looks as its run says. Older
//!   builds drew every mark small and raised, and gave the ones they made no
//!   formatting: the same function puts those into Word's character style
//!   ([`crate::DocumentTree::complete_note_marks`]).
//! * **v7** (issue #1150) — the documents name their pictures and the source
//!   package its larger parts; the bytes stand once beside them
//!   ([`crate::snapshot_parts`]). In an older one every undo step holds the
//!   bytes themselves, and the package refers to those of the current step.
//! * **v8** (issue #1339) — the pattern a note's number is written by
//!   (`NoteProps::num_pattern`) and a command that changes how notes are
//!   numbered. Older builds read a pattern as 1, 2, 3 and kept its bytes: the
//!   same function reads the numbering back from them.
//! * **v9** (issue #935) — a gradient or picture over the page colour
//!   (`DocumentSettings::page_fill`). An older snapshot keeps it in the bytes in
//!   front of the body alone, and the writer would take it for one that was
//!   taken away since: the same function reads it back from them.
//! * **v10** (issue #372) — the look of a paragraph's mark, and of what was
//!   recorded of it, is whole (`Paragraph::mark_style`: its language, its
//!   kerning). Older builds left what they had no field for in the bytes of the
//!   mark alone, and never changed it there: the same function takes it from
//!   them.
//! * **v11** (issues #1208 / #912 / #1271) — what is drawn at letters
//!   (`SpanStyle::letters`, every kind of line under text, the kinds of
//!   ligatures) and every way to fill a line (`Alignment`). Older builds read
//!   the nearest of the few they knew and kept the file's own in the bytes of
//!   the run, the mark, the style and the list level; this one writes what its
//!   model says: the same function takes them from there, where nobody changed
//!   them since.
//!
//! ## Untrusted input — declared lengths are checked first (issue #422)
//!
//! A snapshot comes back from IndexedDB, so its bytes are untrusted.
//! MessagePack prefixes every array / map / string / binary with a declared
//! length, and some visitors preallocate from it uncapped (`im`'s `Vector`
//! and `HashMap` call `Vec::with_capacity(size_hint)`; serde's own
//! collections cap at 1 MiB): one flipped bit in a `blocks` header would
//! ask a 2 GiB wasm heap for `4 G × size_of::<Block>()` and trap the
//! worker instead of returning an error. [`decode`] therefore runs
//! [`validate_payload`] first — an allocation-free walk of the whole value
//! that refuses any declared length the remaining bytes cannot hold
//! ([`SnapshotError::DeclaredLength`]), nesting past
//! [`MAX_PAYLOAD_DEPTH`] ([`SnapshotError::TooDeep`]) and any malformation
//! ([`SnapshotError::Malformed`]). After it passes, every declared count is
//! backed by real values, so a preallocation can never exceed what the
//! decoded payload itself occupies.
//!
//! ## Untrusted input — the decoder's recursion is bounded first (issue #694)
//!
//! The decoder ([`crate::msgpack`]) recurses, one serde frame chain per
//! container, and the wasm stack is bounded (`.cargo/config.toml`). The same iterative
//! walk therefore bounds the nesting the decoder will recurse through
//! BEFORE it runs: [`MAX_PAYLOAD_DEPTH`] is sized from the stack the
//! shipped build measurably spends per container (its docs), not from the
//! format's own limit, and the decoder is configured with the same bound.
//!
//! Map-typed model fields serialize **sorted by key** ([`ser_sorted_map`]) so
//! two snapshots of the same state are byte-identical regardless of
//! `HashMap` iteration order — the recovery e2e gate compares the pre-trap
//! and post-recovery snapshots byte for byte.

use std::collections::HashMap;
use std::fmt;

use serde::de::DeserializeOwned;
use serde::{Serialize, Serializer};

/// Leading bytes of every snapshot — a cheap "is this ours?" check that
/// keeps a corrupted or foreign IndexedDB row from being fed to the
/// MessagePack decoder as if it were a document.
pub const MAGIC: [u8; 4] = *b"NGES";
/// Format version this build writes.
pub const FORMAT_VERSION: u8 = 11;
/// Oldest format version this build can still read.
pub const MIN_SUPPORTED_VERSION: u8 = 1;
/// Bytes preceding the payload: `MAGIC` + the version byte.
pub const HEADER_LEN: usize = MAGIC.len() + 1;
/// Issues #422 / #694 — the deepest container nesting a payload may
/// declare. [`validate_payload`] refuses a deeper one before the decoder
/// runs, and the decoder itself stops at the same depth.
///
/// The bound is the decoder's STACK: it recurses once per container.
/// Measured in the shipped module (2026-12-24): the deepest table tower the
/// bound admits (7 containers a level) takes 574 KiB of the 4 MiB
/// (`.cargo/config.toml`), the deepest text-box tower (8 a level) 521 KiB,
/// a small document 58 KiB; `rmp_serde` took 768, 691 and 70. A build that
/// inlines more needs about twice that, which `nesting_door_tests`'
/// `decode_at_the_payload_depth_fits_the_wasm_stack` leaves room for on
/// every release-profile `wasm-pack test`. The old bound, rmp-serde's
/// default of 1 024, let a hostile snapshot run the worker off the 1 MiB it
/// then had before the model's nesting check
/// (`SnapshotError::NestingTooDeep`, issue #378) could refuse it.
///
/// What legitimate documents need: the deepest one any door admits —
/// tables nested [`crate::MAX_TABLE_NESTING`] cells deep inside a text box
/// inside a text box — encodes about 480 containers deep (pinned by
/// `nesting_door_tests`); the reader's richest leaf content adds under 30.
pub const MAX_PAYLOAD_DEPTH: usize = 512;

/// Why a snapshot could not be encoded or decoded.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SnapshotError {
    /// Zero bytes — "no snapshot persisted yet", never a corruption.
    Empty,
    /// Fewer than [`HEADER_LEN`] bytes.
    TooShort(usize),
    /// The first four bytes are not [`MAGIC`].
    BadMagic,
    /// A version outside `MIN_SUPPORTED_VERSION..=FORMAT_VERSION`.
    UnsupportedVersion(u8),
    /// The payload failed to serialize.
    Encode(String),
    /// The payload failed to deserialize.
    Decode(String),
    /// Issue #422 — a container / string / binary at payload byte `offset`
    /// declares a length (`declared` values or bytes) larger than the
    /// `remaining` bytes after its header could hold. Refused before the
    /// decoder could preallocate from it.
    DeclaredLength {
        offset: usize,
        declared: u64,
        remaining: u64,
    },
    /// Issue #422 — containers nest deeper than [`MAX_PAYLOAD_DEPTH`] at
    /// payload byte `offset`.
    TooDeep { offset: usize },
    /// Issue #422 — the payload is not a well-formed MessagePack value
    /// (truncated header or value, reserved marker) at payload byte
    /// `offset`.
    Malformed { offset: usize, what: &'static str },
    /// Issue #378 — the payload decoded, but a document it carries (the
    /// current one or an undo step) nests tables or text boxes past the
    /// model's bound ([`crate::DocumentTree::nesting_excess`]). Every door
    /// that builds a document keeps that bound, so this engine never wrote
    /// such a snapshot: it is refused like any other corrupt one (the
    /// recovery scorer falls back to an older snapshot), never installed
    /// for a recursive walker to run off the stack.
    NestingTooDeep(crate::NestingExcess),
}

impl fmt::Display for SnapshotError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            SnapshotError::Empty => write!(f, "snapshot: empty buffer"),
            SnapshotError::TooShort(n) => {
                write!(
                    f,
                    "snapshot: {n} bytes is shorter than the {HEADER_LEN}-byte header"
                )
            }
            SnapshotError::BadMagic => write!(f, "snapshot: bad magic (not an NGES snapshot)"),
            SnapshotError::UnsupportedVersion(v) => write!(
                f,
                "snapshot: format version {v} unsupported (this build reads \
                 {MIN_SUPPORTED_VERSION}..={FORMAT_VERSION})"
            ),
            SnapshotError::Encode(e) => write!(f, "snapshot: encode failed: {e}"),
            SnapshotError::Decode(e) => write!(f, "snapshot: decode failed: {e}"),
            SnapshotError::DeclaredLength {
                offset,
                declared,
                remaining,
            } => write!(
                f,
                "snapshot: payload byte {offset} declares a length of {declared} but only \
                 {remaining} bytes follow"
            ),
            SnapshotError::TooDeep { offset } => write!(
                f,
                "snapshot: payload nests deeper than {MAX_PAYLOAD_DEPTH} levels at byte {offset}"
            ),
            SnapshotError::Malformed { offset, what } => {
                write!(f, "snapshot: malformed payload at byte {offset}: {what}")
            }
            SnapshotError::NestingTooDeep(excess) => write!(f, "snapshot: {excess}"),
        }
    }
}

impl std::error::Error for SnapshotError {}

/// A decoded payload plus the format version it was written with, so the
/// caller can apply that version's defaults.
#[derive(Debug, Clone)]
pub struct Decoded<T> {
    pub version: u8,
    pub payload: T,
}

/// Serialize `payload` behind the versioned header.
pub fn encode<T: Serialize + ?Sized>(payload: &T) -> Result<Vec<u8>, SnapshotError> {
    write(payload, 4096)
}

/// [`encode`] of a whole document or package. Issue #1071 — its bytes are
/// counted first: a buffer that doubles as it fills leaves holes behind that
/// the next one does not fit into, and wasm memory never shrinks again. The
/// first snapshot of a table of 15,000 cells took 96 MiB of heap that way.
pub fn encode_document<T: Serialize + ?Sized>(payload: &T) -> Result<Vec<u8>, SnapshotError> {
    let len = crate::msgpack::encoded_len(payload).map_err(not_encoded)?;
    write(payload, HEADER_LEN + len)
}

fn write<T: Serialize + ?Sized>(payload: &T, room: usize) -> Result<Vec<u8>, SnapshotError> {
    let mut out = Vec::with_capacity(room);
    out.extend_from_slice(&MAGIC);
    out.push(FORMAT_VERSION);
    /* Named fields. Positional (array) structs would be ~30 % smaller but
    only tolerate APPENDED fields; named maps tolerate any addition, which is
    the whole point of `#[serde(default)]`. */
    crate::msgpack::encode_named(payload, &mut out).map_err(not_encoded)?;
    Ok(out)
}

fn not_encoded(e: crate::msgpack::Error) -> SnapshotError {
    SnapshotError::Encode(e.to_string())
}

/// Validate the header and return the version byte without decoding.
pub fn peek_version(bytes: &[u8]) -> Result<u8, SnapshotError> {
    if bytes.is_empty() {
        return Err(SnapshotError::Empty);
    }
    if bytes.len() < HEADER_LEN {
        return Err(SnapshotError::TooShort(bytes.len()));
    }
    if bytes[..MAGIC.len()] != MAGIC {
        return Err(SnapshotError::BadMagic);
    }
    let version = bytes[MAGIC.len()];
    if !(MIN_SUPPORTED_VERSION..=FORMAT_VERSION).contains(&version) {
        return Err(SnapshotError::UnsupportedVersion(version));
    }
    Ok(version)
}

/// Validate the header and decode the payload as `T`. The payload is
/// structurally validated first ([`validate_payload`], issue #422), so no
/// declared length reaches the decoder unbacked.
pub fn decode<T: DeserializeOwned>(bytes: &[u8]) -> Result<Decoded<T>, SnapshotError> {
    let version = peek_version(bytes)?;
    let payload = &bytes[HEADER_LEN..];
    validate_payload(payload)?;
    let payload = decode_validated::<T>(payload)?;
    Ok(Decoded { version, payload })
}

/// The recursive decode of a payload [`validate_payload`] accepted. Issue
/// #694 — the decoder's own depth limit is set to [`MAX_PAYLOAD_DEPTH`]
/// too, so it cannot recurse deeper than the walk allowed even if the two
/// ever disagreed. The decoder counts every array / map it enters, empty ones
/// included; the walk counts the non-empty ones, so `MAX_PAYLOAD_DEPTH` of
/// them around an empty one are one level more to the decoder.
fn decode_validated<T: DeserializeOwned>(payload: &[u8]) -> Result<T, SnapshotError> {
    let mut de = crate::msgpack::Decoder::new(payload, MAX_PAYLOAD_DEPTH + 1);
    <T as serde::Deserialize>::deserialize(&mut de)
        .map_err(|e| SnapshotError::Decode(e.to_string()))
}

/// Issue #422 — walk the MessagePack value at the start of `payload`
/// without decoding (or allocating per value) and refuse it unless every
/// declared length fits the bytes that follow its header: a string /
/// binary / extension needs its bytes, an array its `n` values and a map
/// its `2n` (each value is at least one byte). Containers may nest at most
/// [`MAX_PAYLOAD_DEPTH`] deep. Returns the length of the value; bytes after
/// it are ignored, exactly as the decoder ignores them.
///
/// Iterative (one `u64` per open container), so a hostile nesting depth
/// costs neither stack nor more than `8 × MAX_PAYLOAD_DEPTH` bytes of heap.
pub fn validate_payload(payload: &[u8]) -> Result<usize, SnapshotError> {
    walk_payload(payload).map(|shape| shape.len)
}

/// Issue #694 — how deeply the payload's containers nest (the walk of
/// [`validate_payload`], with its refusals): the recursion the decoder
/// will need. An empty container does not count (it opens nothing).
pub fn payload_depth(payload: &[u8]) -> Result<usize, SnapshotError> {
    walk_payload(payload).map(|shape| shape.depth)
}

/// What [`walk_payload`] measured: the value's length in bytes and its
/// deepest open-container count.
struct PayloadShape {
    len: usize,
    depth: usize,
}

/// The one iterative walk behind [`validate_payload`] / [`payload_depth`].
fn walk_payload(payload: &[u8]) -> Result<PayloadShape, SnapshotError> {
    fn be(payload: &[u8], pos: &mut usize, n: usize, at: usize) -> Result<u64, SnapshotError> {
        let end = pos.checked_add(n).filter(|&e| e <= payload.len());
        let Some(end) = end else {
            return Err(SnapshotError::Malformed {
                offset: at,
                what: "truncated length / scalar header",
            });
        };
        let v = payload[*pos..end]
            .iter()
            .fold(0u64, |acc, b| (acc << 8) | u64::from(*b));
        *pos = end;
        Ok(v)
    }
    let mut pos = 0usize;
    // Values still owed by each open container, innermost last.
    let mut open: Vec<u64> = Vec::new();
    let mut depth = 0usize;
    loop {
        let at = pos;
        let Some(&marker) = payload.get(pos) else {
            return Err(SnapshotError::Malformed {
                offset: at,
                what: "truncated: a declared value is missing",
            });
        };
        pos += 1;
        /* `(nested values, bytes to skip)` this header declares. */
        let (children, skip): (u64, u64) = match marker {
            0x00..=0x7f | 0xe0..=0xff | 0xc0 | 0xc2 | 0xc3 => (0, 0),
            0x80..=0x8f => (2 * u64::from(marker & 0x0f), 0),
            0x90..=0x9f => (u64::from(marker & 0x0f), 0),
            0xa0..=0xbf => (0, u64::from(marker & 0x1f)),
            0xc1 => {
                return Err(SnapshotError::Malformed {
                    offset: at,
                    what: "reserved marker 0xc1",
                });
            }
            // bin / str 8, 16, 32: a length, then that many bytes.
            0xc4 | 0xd9 => (0, be(payload, &mut pos, 1, at)?),
            0xc5 | 0xda => (0, be(payload, &mut pos, 2, at)?),
            0xc6 | 0xdb => (0, be(payload, &mut pos, 4, at)?),
            // ext 8, 16, 32: a length, a type byte, the data.
            0xc7 => (0, be(payload, &mut pos, 1, at)? + 1),
            0xc8 => (0, be(payload, &mut pos, 2, at)? + 1),
            0xc9 => (0, be(payload, &mut pos, 4, at)? + 1),
            // float 32 / 64, (u)int 8..64: fixed widths.
            0xca => (0, 4),
            0xcb => (0, 8),
            0xcc | 0xd0 => (0, 1),
            0xcd | 0xd1 => (0, 2),
            0xce | 0xd2 => (0, 4),
            0xcf | 0xd3 => (0, 8),
            // fixext 1, 2, 4, 8, 16: a type byte plus the data.
            0xd4 => (0, 2),
            0xd5 => (0, 3),
            0xd6 => (0, 5),
            0xd7 => (0, 9),
            0xd8 => (0, 17),
            // array / map 16, 32.
            0xdc => (be(payload, &mut pos, 2, at)?, 0),
            0xdd => (be(payload, &mut pos, 4, at)?, 0),
            0xde => (2 * be(payload, &mut pos, 2, at)?, 0),
            0xdf => (2 * be(payload, &mut pos, 4, at)?, 0),
        };
        let remaining = (payload.len() - pos) as u64;
        let declared = skip.max(children);
        if declared > remaining {
            return Err(SnapshotError::DeclaredLength {
                offset: at,
                declared,
                remaining,
            });
        }
        pos += skip as usize;
        if children > 0 {
            if open.len() >= MAX_PAYLOAD_DEPTH {
                return Err(SnapshotError::TooDeep { offset: at });
            }
            open.push(children);
            depth = depth.max(open.len());
            continue;
        }
        /* A complete value: it may complete its container, and that one
        its own, and so on up. */
        loop {
            match open.last_mut() {
                None => return Ok(PayloadShape { len: pos, depth }),
                Some(owed) => {
                    *owed -= 1;
                    if *owed > 0 {
                        break;
                    }
                    open.pop();
                }
            }
        }
    }
}

/// `#[serde(serialize_with)]` helper: emit a `HashMap` sorted by key so the
/// encoding is deterministic across processes and insertion orders.
/// Deserialization is the plain `HashMap` impl — the reader does not care
/// about order.
pub fn ser_sorted_map<K, V, S>(map: &HashMap<K, V>, serializer: S) -> Result<S::Ok, S::Error>
where
    K: Ord + Serialize,
    V: Serialize,
    S: Serializer,
{
    let mut sorted: Vec<(&K, &V)> = map.iter().collect();
    crate::sort::by(&mut sorted, |a, b| a.0.cmp(b.0));
    serializer.collect_map(sorted)
}

/// `#[serde(with)]` for a yes or no that could not be left unsaid before
/// (issue #1143): an older snapshot has `false` where nothing was said, so a
/// "no" somebody said is the number 0.
pub(crate) mod late_toggle {
    use std::fmt;

    use serde::de::{Deserializer, Error, Visitor};
    use serde::ser::Serializer;

    pub(crate) fn serialize<S: Serializer>(said: &Option<bool>, to: S) -> Result<S::Ok, S::Error> {
        match said {
            Some(true) => to.serialize_bool(true),
            Some(false) => to.serialize_u8(0),
            None => to.serialize_none(),
        }
    }

    pub(crate) fn deserialize<'de, D>(from: D) -> Result<Option<bool>, D::Error>
    where
        D: Deserializer<'de>,
    {
        struct Said;
        impl Visitor<'_> for Said {
            type Value = Option<bool>;

            fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                f.write_str("a yes, a no or nothing")
            }

            fn visit_bool<E: Error>(self, on: bool) -> Result<Self::Value, E> {
                Ok(on.then_some(true))
            }

            fn visit_u64<E: Error>(self, on: u64) -> Result<Self::Value, E> {
                Ok(Some(on != 0))
            }

            fn visit_unit<E: Error>(self) -> Result<Self::Value, E> {
                Ok(None)
            }
        }
        from.deserialize_any(Said)
    }
}

/// Issue #422 — the most bytes [`de_bounded_vector`] reserves up front
/// (serde's own collections use the same 1 MiB "cautious" bound).
pub const MAX_PREALLOC_BYTES: usize = 1024 * 1024;

/// Issue #422 — `#[serde(deserialize_with)]` helper for an `im::Vector`.
/// `im`'s own visitor calls `Vec::with_capacity(size_hint)` uncapped, so
/// even after [`validate_payload`] (which only guarantees one payload byte
/// per declared element) a crafted `blocks` array of N one-byte values
/// would reserve `N × size_of::<Block>()` before the first element failed
/// to decode. This visitor reserves at most [`MAX_PREALLOC_BYTES`] and
/// grows from there, exactly like serde's `Vec` impl. Output is unchanged:
/// the same elements in the same order.
pub fn de_bounded_vector<'de, D, T>(deserializer: D) -> Result<crate::Vector<T>, D::Error>
where
    D: serde::Deserializer<'de>,
    T: serde::Deserialize<'de> + Clone,
{
    struct BoundedVector<T>(std::marker::PhantomData<T>);
    impl<'de, T: serde::Deserialize<'de> + Clone> serde::de::Visitor<'de> for BoundedVector<T> {
        type Value = crate::Vector<T>;
        fn expecting(&self, f: &mut fmt::Formatter) -> fmt::Result {
            f.write_str("a sequence")
        }
        fn visit_seq<A: serde::de::SeqAccess<'de>>(
            self,
            mut seq: A,
        ) -> Result<Self::Value, A::Error> {
            let cap = seq
                .size_hint()
                .unwrap_or(0)
                .min(MAX_PREALLOC_BYTES / std::mem::size_of::<T>().max(1));
            let mut out = Vec::with_capacity(cap);
            while let Some(v) = seq.next_element()? {
                out.push(v);
            }
            Ok(out.into_iter().collect())
        }
    }
    deserializer.deserialize_seq(BoundedVector(std::marker::PhantomData))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::numbering::{AbstractNum, LvlDef, NumInstance, NumberingDefinitions};
    use crate::{
        Block, CommentDef, CommentRange, DocumentTree, ImageBlob, ListItem, LogicalPos, NoteKind,
        NoteStory, NoteType, Paragraph, ParagraphStyle, SpanStyle, StyleRun,
    };
    use serde::Deserialize;

    #[derive(Serialize, Deserialize, Debug, PartialEq, Default)]
    #[serde(default)]
    struct V1 {
        a: u32,
        name: String,
    }

    #[derive(Serialize, Deserialize, Debug, PartialEq, Default)]
    #[serde(default)]
    struct V2 {
        a: u32,
        name: String,
        /// Added after V1 shipped — an older payload must read it as the
        /// default, never fail.
        added_later: Option<f32>,
        flag: bool,
    }

    #[test]
    fn envelope_round_trips_and_carries_the_version() {
        let v = V1 {
            a: 7,
            name: "seven".into(),
        };
        let bytes = encode(&v).unwrap();
        assert_eq!(&bytes[..4], b"NGES");
        assert_eq!(bytes[4], FORMAT_VERSION);
        let back: Decoded<V1> = decode(&bytes).unwrap();
        assert_eq!(back.version, FORMAT_VERSION);
        assert_eq!(back.payload, v);
    }

    #[test]
    fn decode_rejects_empty_short_and_foreign_buffers() {
        assert_eq!(decode::<V1>(&[]).unwrap_err(), SnapshotError::Empty);
        assert_eq!(
            decode::<V1>(b"NGE").unwrap_err(),
            SnapshotError::TooShort(3)
        );
        assert_eq!(
            decode::<V1>(b"XXXX\x01\x80").unwrap_err(),
            SnapshotError::BadMagic
        );
    }

    #[test]
    fn decode_refuses_versions_outside_the_supported_range() {
        let mut bytes = encode(&V1::default()).unwrap();
        bytes[4] = FORMAT_VERSION + 1;
        assert_eq!(
            decode::<V1>(&bytes).unwrap_err(),
            SnapshotError::UnsupportedVersion(FORMAT_VERSION + 1)
        );
        bytes[4] = 0;
        assert_eq!(
            decode::<V1>(&bytes).unwrap_err(),
            SnapshotError::UnsupportedVersion(0)
        );
    }

    #[test]
    fn missing_fields_read_as_defaults_and_unknown_fields_are_skipped() {
        /* Forward: an old (V1) payload read by a newer struct. */
        let old = V1 {
            a: 3,
            name: "n".into(),
        };
        let back: Decoded<V2> = decode(&encode(&old).unwrap()).unwrap();
        assert_eq!(
            back.payload,
            V2 {
                a: 3,
                name: "n".into(),
                added_later: None,
                flag: false,
            }
        );
        /* Backward: a newer payload read by an older struct ignores the
        fields it does not model. */
        let new = V2 {
            a: 9,
            name: "x".into(),
            added_later: Some(1.5),
            flag: true,
        };
        let back: Decoded<V1> = decode(&encode(&new).unwrap()).unwrap();
        assert_eq!(
            back.payload,
            V1 {
                a: 9,
                name: "x".into()
            }
        );
    }

    /// A payload struct with an `im::Vector` — the collection whose serde
    /// visitor preallocates the DECLARED length uncapped.
    #[derive(Serialize, Deserialize, Default, Debug, PartialEq)]
    #[serde(default)]
    struct VecHolder {
        #[serde(deserialize_with = "super::de_bounded_vector")]
        v: crate::Vector<u64>,
        name: String,
    }

    fn envelope(payload: &[u8]) -> Vec<u8> {
        let mut out = MAGIC.to_vec();
        out.push(FORMAT_VERSION);
        out.extend_from_slice(payload);
        out
    }

    /// Issue #422 — a container that declares more values than the bytes
    /// after it can hold is refused BEFORE rmp-serde runs: an `array32`
    /// of 4 G `u64`s in a 20-byte buffer must not become a 32 GiB
    /// `Vec::with_capacity` (it would abort a wasm worker).
    #[test]
    fn a_lying_container_length_is_refused_before_decoding() {
        // {"v": array32(0xFFFF_FFFF)} and nothing after it.
        let mut p = vec![0x81, 0xa1, b'v', 0xdd];
        p.extend_from_slice(&u32::MAX.to_be_bytes());
        p.extend_from_slice(&[0x01, 0x02]);
        assert_eq!(
            decode::<VecHolder>(&envelope(&p)).unwrap_err(),
            SnapshotError::DeclaredLength {
                offset: 3,
                declared: u64::from(u32::MAX),
                remaining: 2
            }
        );
        // The same for a map32 (2n values), a str32 and a bin32.
        for (marker, children_per_entry) in [(0xdfu8, 2u64), (0xdb, 1), (0xc6, 1)] {
            let mut p = vec![marker];
            p.extend_from_slice(&0x7fff_ffffu32.to_be_bytes());
            p.push(0xc0);
            let err = validate_payload(&p).unwrap_err();
            assert_eq!(
                err,
                SnapshotError::DeclaredLength {
                    offset: 0,
                    declared: 0x7fff_ffff * children_per_entry,
                    remaining: 1
                },
                "{marker:#x}"
            );
        }
        // An honest count of the same shape decodes.
        let ok = VecHolder {
            v: (0..300u64).collect(),
            name: "n".into(),
        };
        let back: Decoded<VecHolder> = decode(&encode(&ok).unwrap()).unwrap();
        assert_eq!(back.payload, ok);
    }

    /// Runs `f` on a thread with a stack of `bytes`.
    fn on_stack<T: Send>(bytes: usize, f: impl FnOnce() -> T + Send) -> T {
        std::thread::scope(|s| {
            std::thread::Builder::new()
                .stack_size(bytes)
                .spawn_scoped(s, f)
                .expect("spawn")
                .join()
                .expect("join")
        })
    }

    /// The bare MessagePack of `v`, as [`encode`] writes it after the
    /// header.
    fn raw<T: Serialize>(v: &T) -> Vec<u8> {
        encode(v).unwrap()[HEADER_LEN..].to_vec()
    }

    /// `haystack` split around the one occurrence of `needle`.
    fn split_around<'a>(haystack: &'a [u8], needle: &[u8]) -> (&'a [u8], &'a [u8]) {
        let at = haystack
            .windows(needle.len())
            .position(|w| w == needle)
            .expect("the marker is encoded once");
        (&haystack[..at], &haystack[at + needle.len()..])
    }

    /// Issue #694 — the envelope of a document whose body is `levels`
    /// tables nested one in another's only cell, written straight as bytes
    /// (no tree is built, so nothing recurses): a one-cell table around a
    /// marker paragraph is encoded inside a document and split at the
    /// marker, and the tower is the table's prefix `levels` times, the
    /// marker, its suffix `levels` times.
    fn table_tower_envelope(levels: usize) -> Vec<u8> {
        let marker = Block::Paragraph(Paragraph {
            text: "#694 innermost".into(),
            ..Default::default()
        });
        let table = Block::Table(crate::Table {
            grid: vec![2400],
            rows: vec![crate::TableRow {
                cells: vec![crate::TableCell {
                    blocks: vec![marker.clone()],
                    ..Default::default()
                }],
                ..Default::default()
            }]
            .into(),
            ..Default::default()
        });
        let doc = raw(&DocumentTree::from_blocks([table.clone()]));
        let table = raw(&table);
        let marker = raw(&marker);
        let (doc_head, doc_tail) = split_around(&doc, &table);
        let (open, close) = split_around(&table, &marker);
        let mut out = MAGIC.to_vec();
        out.push(FORMAT_VERSION);
        out.extend_from_slice(doc_head);
        for _ in 0..levels {
            out.extend_from_slice(open);
        }
        out.extend_from_slice(&marker);
        for _ in 0..levels {
            out.extend_from_slice(close);
        }
        out.extend_from_slice(doc_tail);
        out
    }

    /// Issue #694 — the payload depth bounds the decoder's recursion
    /// BEFORE it runs: a hand-built tower 5 000 tables deep is refused on
    /// a 64 KiB stack (decoding it would need about 250 MiB unoptimized).
    /// The deepest tower under the bound still decodes, into a tree the
    /// model's own nesting check (#378) then refuses.
    #[test]
    fn a_hostile_tower_is_refused_before_the_decoder_recurses() {
        /* The splice is faithful: three levels decode to three levels. */
        let three: Decoded<DocumentTree> = decode(&table_tower_envelope(3)).unwrap();
        let blocks: Vec<Block> = three.payload.blocks.iter().cloned().collect();
        assert_eq!(crate::max_cell_depth(&blocks), 3);

        let hostile = table_tower_envelope(5_000);
        on_stack(64 << 10, || {
            assert!(matches!(
                decode::<DocumentTree>(&hostile),
                Err(SnapshotError::TooDeep { .. })
            ));
            assert!(matches!(
                payload_depth(&hostile[HEADER_LEN..]),
                Err(SnapshotError::TooDeep { .. })
            ));
        });

        /* A table level is 7 containers: the deepest tower the bound
        admits, and the first one it refuses. */
        let depth = |levels| payload_depth(&table_tower_envelope(levels)[HEADER_LEN..]);
        let one = depth(1).unwrap();
        assert_eq!(depth(2).unwrap(), one + 7);
        let deepest = 1 + (MAX_PAYLOAD_DEPTH - one) / 7;
        assert!(deepest as u32 > crate::MAX_TABLE_NESTING);
        assert!(depth(deepest).unwrap() <= MAX_PAYLOAD_DEPTH);
        assert!(matches!(
            depth(deepest + 1),
            Err(SnapshotError::TooDeep { .. })
        ));
        let bytes = table_tower_envelope(deepest);
        on_stack(256 << 20, move || {
            let doc = decode::<DocumentTree>(&bytes)
                .expect("under the bound")
                .payload;
            assert_eq!(
                doc.nesting_excess().map(|e| e.kind),
                Some(crate::NestingKind::TableCells)
            );
        });
    }

    /// Issue #694 — the decoder's own depth limit is the walk's: a payload
    /// the walk admits decodes, one level more is refused by the decoder
    /// too when it is handed the payload directly.
    #[test]
    fn the_decoder_stops_at_the_walks_depth() {
        #[derive(Deserialize)]
        struct Nest(#[allow(dead_code)] Vec<Nest>);
        /* `MAX_PAYLOAD_DEPTH` one-element arrays around an empty one. */
        let mut at_bound = vec![0x91; MAX_PAYLOAD_DEPTH];
        at_bound.push(0x90);
        let mut past = vec![0x91; MAX_PAYLOAD_DEPTH + 1];
        past.push(0x90);
        assert_eq!(payload_depth(&at_bound), Ok(MAX_PAYLOAD_DEPTH));
        on_stack(64 << 20, move || {
            assert!(decode_validated::<Nest>(&at_bound).is_ok());
            assert!(matches!(
                decode_validated::<Nest>(&past),
                Err(SnapshotError::Decode(_))
            ));
        });
    }

    #[test]
    fn nesting_and_malformations_are_typed_errors() {
        // MAX_PAYLOAD_DEPTH nested one-element arrays around a nil: fine.
        let mut deep = vec![0x91; MAX_PAYLOAD_DEPTH];
        deep.push(0xc0);
        assert_eq!(validate_payload(&deep), Ok(deep.len()));
        assert_eq!(payload_depth(&deep), Ok(MAX_PAYLOAD_DEPTH));
        // One more level is refused, without recursion.
        let mut deeper = vec![0x91; MAX_PAYLOAD_DEPTH + 1];
        deeper.push(0xc0);
        assert_eq!(
            validate_payload(&deeper).unwrap_err(),
            SnapshotError::TooDeep {
                offset: MAX_PAYLOAD_DEPTH
            }
        );
        assert!(matches!(
            validate_payload(&[0xc1]).unwrap_err(),
            SnapshotError::Malformed { offset: 0, .. }
        ));
        assert!(matches!(
            validate_payload(&[0xdd, 0x00]).unwrap_err(),
            SnapshotError::Malformed { offset: 0, .. }
        ));
        // Two values declared, one byte left: refused at the header.
        assert_eq!(
            validate_payload(&[0x92, 0xc0]).unwrap_err(),
            SnapshotError::DeclaredLength {
                offset: 0,
                declared: 2,
                remaining: 1
            }
        );
        // Plausible counts, but the second value never comes.
        assert!(matches!(
            validate_payload(&[0x92, 0x91, 0xc0]).unwrap_err(),
            SnapshotError::Malformed { offset: 3, .. }
        ));
        assert!(matches!(
            validate_payload(&[]).unwrap_err(),
            SnapshotError::Malformed { offset: 0, .. }
        ));
        // Every scalar width, and bytes after the value are ignored (as
        // `rmp_serde::from_slice` ignores them).
        let scalars: &[&[u8]] = &[
            &[0xca, 0, 0, 0, 0],
            &[0xcb, 0, 0, 0, 0, 0, 0, 0, 0],
            &[0xcf, 0, 0, 0, 0, 0, 0, 0, 1],
            &[0xd3, 0, 0, 0, 0, 0, 0, 0, 1],
            &[0xd4, 1, 2],
            &[0xd8, 1, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0],
            &[0xc7, 2, 9, 1, 2],
            &[0xa3, b'a', b'b', b'c'],
        ];
        for s in scalars {
            assert_eq!(validate_payload(s), Ok(s.len()), "{s:x?}");
            let mut trailing = s.to_vec();
            trailing.push(0xc1);
            assert_eq!(validate_payload(&trailing), Ok(s.len()), "{s:x?}");
        }
    }

    /// Issue #422 — the walk agrees with the encoder: every snapshot this
    /// module writes validates to its full length.
    #[test]
    fn every_encoded_payload_validates_to_its_full_length() {
        let doc = rich_document();
        let bytes = encode(&doc).unwrap();
        assert_eq!(
            validate_payload(&bytes[HEADER_LEN..]),
            Ok(bytes.len() - HEADER_LEN)
        );
        let small = encode(&V2::default()).unwrap();
        assert_eq!(
            validate_payload(&small[HEADER_LEN..]),
            Ok(small.len() - HEADER_LEN)
        );
    }

    /// Issue #422 — the second line of defence: even straight through
    /// `rmp_serde` (no [`validate_payload`]), a `blocks` array declaring
    /// 2^31 entries reserves at most [`MAX_PREALLOC_BYTES`] and fails on
    /// the missing elements. `im`'s own visitor would have asked for
    /// `2^31 × size_of::<Block>()` and aborted the process.
    #[test]
    fn a_lying_blocks_count_reserves_a_bounded_prefix() {
        let mut p = vec![0x81, 0xa6];
        p.extend_from_slice(b"blocks");
        p.push(0xdd);
        p.extend_from_slice(&0x7fff_ffffu32.to_be_bytes());
        p.push(0xc0);
        assert!(rmp_serde::from_slice::<DocumentTree>(&p).is_err());
        // An honest array decodes to the same document as before.
        let doc = rich_document();
        let back: Decoded<DocumentTree> = decode(&encode(&doc).unwrap()).unwrap();
        assert_eq!(encode(&back.payload).unwrap(), encode(&doc).unwrap());
    }

    #[derive(Serialize, Deserialize, Default)]
    struct MapHolder {
        #[serde(serialize_with = "ser_sorted_map")]
        m: HashMap<String, u32>,
    }

    #[test]
    fn sorted_map_encoding_is_insertion_order_independent() {
        let mut a = MapHolder::default();
        let mut b = MapHolder::default();
        for k in ["zeta", "alpha", "mid", "beta"] {
            a.m.insert(k.into(), k.len() as u32);
        }
        for k in ["beta", "mid", "alpha", "zeta"] {
            b.m.insert(k.into(), k.len() as u32);
        }
        assert_eq!(encode(&a).unwrap(), encode(&b).unwrap());
        let back: Decoded<MapHolder> = decode(&encode(&a).unwrap()).unwrap();
        assert_eq!(back.payload.m, a.m);
    }

    /// A document exercising every map + bytes field on the tree.
    fn rich_document() -> DocumentTree {
        let mut p0 = Paragraph {
            text: "Hello, snapshot world".into(),
            ..Default::default()
        };
        p0.spans.push(StyleRun {
            start: 0,
            end: 5,
            style: SpanStyle {
                bold: Some(true),
                font_size: Some(14.0),
                ..Default::default()
            },
        });
        p0.source_xml = Some(b"<w:p><w:r><w:t>Hello, snapshot world</w:t></w:r></w:p>".to_vec());
        let p1 = Paragraph {
            text: "\u{0645}\u{0631}\u{062d}\u{0628}\u{0627}".into(),
            list_item: Some(ListItem { num_id: 1, ilvl: 0 }),
            resolved_marker: Some("1.".into()),
            dirty: true,
            ..Default::default()
        };
        let mut doc = DocumentTree::from_blocks([Block::Paragraph(p0), Block::Paragraph(p1)]);
        doc.headers.insert(
            "rId7".into(),
            vec![Block::Paragraph(Paragraph {
                text: "Header text".into(),
                ..Default::default()
            })],
        );
        doc.footers.insert(
            "rId8".into(),
            vec![Block::Paragraph(Paragraph {
                text: "Footer text".into(),
                ..Default::default()
            })],
        );
        doc.media.insert(
            "rId9".into(),
            ImageBlob {
                content_type: "image/png".into(),
                data: vec![0x89, b'P', b'N', b'G', 0, 1, 2, 255].into(),
            },
        );
        doc.footnote_stories.insert(
            1,
            NoteStory {
                id: 1,
                kind: NoteKind::Footnote,
                note_type: NoteType::Normal,
                body: vec![Block::Paragraph(Paragraph {
                    text: "a footnote".into(),
                    ..Default::default()
                })],
                source_xml: Some(b"<w:footnote w:id=\"1\"/>".to_vec()),
                dirty: false,
            },
        );
        doc.notes_dirty.endnotes = true;
        doc.comment_defs.insert(
            0,
            CommentDef {
                author: "Reviewer".into(),
                date: "2026-09-01T00:00:00Z".into(),
                paragraphs: vec!["Looks good".into()],
                ..Default::default()
            },
        );
        let comment = CommentRange {
            id: 0,
            start: LogicalPos::at_top_paragraph(&doc, 0, 0).unwrap(),
            end: LogicalPos::at_top_paragraph(&doc, 0, 5).unwrap(),
        };
        doc.comment_ranges.push(comment);
        doc.styles.insert(
            "Heading1".into(),
            ParagraphStyle {
                id: "Heading1".into(),
                name: "heading 1".into(),
                ..Default::default()
            },
        );
        doc.styles.insert(
            "Normal".into(),
            ParagraphStyle {
                id: "Normal".into(),
                name: "Normal".into(),
                ..Default::default()
            },
        );
        doc.numbering = NumberingDefinitions {
            abstract_nums: HashMap::from([(0, AbstractNum::new(0, vec![LvlDef::default()]))]),
            num_instances: HashMap::from([(
                1,
                NumInstance {
                    num_id: 1,
                    abstract_num_id: 0,
                    overrides: Vec::new(),
                },
            )]),
            ..NumberingDefinitions::default()
        }
        .into();
        doc.settings.even_and_odd_headers = true;
        doc.styles_dirty = true;
        doc
    }

    #[test]
    fn document_tree_round_trips_every_story_and_table() {
        let doc = rich_document();
        let bytes = encode(&doc).unwrap();
        let back: Decoded<DocumentTree> = decode(&bytes).unwrap();
        let d = back.payload;
        assert_eq!(d.paragraph_text(0), Some("Hello, snapshot world"));
        assert_eq!(d.paragraph_text(1), doc.paragraph_text(1));
        let p0 = d.nth_paragraph(0).unwrap();
        assert_eq!(p0.spans.len(), 1);
        assert_eq!(p0.spans[0].style.bold, Some(true));
        assert_eq!(
            p0.source_xml.as_deref(),
            Some(&b"<w:p><w:r><w:t>Hello, snapshot world</w:t></w:r></w:p>"[..])
        );
        let p1 = d.nth_paragraph(1).unwrap();
        assert_eq!(p1.list_item, Some(ListItem { num_id: 1, ilvl: 0 }));
        assert_eq!(p1.resolved_marker.as_deref(), Some("1."));
        assert!(p1.dirty);
        assert_eq!(
            d.headers["rId7"][0].as_paragraph().unwrap().text,
            "Header text"
        );
        assert_eq!(
            d.footers["rId8"][0].as_paragraph().unwrap().text,
            "Footer text"
        );
        assert_eq!(d.media["rId9"].content_type, "image/png");
        assert_eq!(
            d.media["rId9"].data,
            vec![0x89, b'P', b'N', b'G', 0, 1, 2, 255]
        );
        let note = &d.footnote_stories[&1];
        assert_eq!(note.kind, NoteKind::Footnote);
        assert_eq!(note.body[0].as_paragraph().unwrap().text, "a footnote");
        assert_eq!(
            note.source_xml.as_deref(),
            Some(b"<w:footnote w:id=\"1\"/>".as_slice())
        );
        assert!(d.notes_dirty.endnotes && !d.notes_dirty.footnotes);
        assert_eq!(d.comment_defs[&0].author, "Reviewer");
        assert_eq!(d.comment_ranges.len(), 1);
        assert_eq!(d.comment_ranges[0].end.offset, 5);
        assert_eq!(d.styles.len(), 2);
        assert_eq!(d.styles["Heading1"].name, "heading 1");
        assert_eq!(d.numbering.abstract_nums.len(), 1);
        assert_eq!(d.numbering.num_instances[&1].abstract_num_id, 0);
        assert!(d.settings.even_and_odd_headers);
        assert!(d.styles_dirty);
        /* Byte-stable: re-encoding the decoded tree reproduces the bytes. */
        assert_eq!(encode(&d).unwrap(), bytes);
    }

    /// Issues #199 / #106 — a paragraph's attribute-level grab bag and
    /// source markup survive crash recovery byte-stably, and a paragraph
    /// without one (every engine-authored paragraph) encodes exactly as
    /// before (the field is skipped, so older snapshots read it as `None`).
    #[test]
    fn paragraph_source_markup_round_trips() {
        use crate::{SourceAttr, SourceMarker, SourceMarkup, SourcePPr, SourceRun, SpanStyle};
        let attr = |n: &str, v: &str| SourceAttr {
            name: n.into(),
            value: v.into(),
            ..Default::default()
        };
        let mut doc = DocumentTree::from_text("Hello wrold");
        let plain = encode(&doc).unwrap();
        let markup = SourceMarkup {
            text_len: 11,
            attrs: vec![attr("w14:paraId", "1A2B3C4D"), attr("w:rsidR", "00A1B2C3")],
            ppr: Some(SourcePPr {
                xml: br#"<w:pPr><w:ind w:left="720"/></w:pPr>"#.to_vec(),
                style_id: Some("Body".into()),
                ..SourcePPr::default()
            }),
            runs: vec![SourceRun {
                start: 6,
                end: 11,
                attrs: vec![attr("w:rsidR", "00445566")],
                rpr: Some(br#"<w:rPr><w:u w:val="single" w:color="FF0000"/></w:rPr>"#.to_vec()),
                style: SpanStyle {
                    bold: Some(true),
                    ..SpanStyle::default()
                },
                lead: b"<w:lastRenderedPageBreak/>".to_vec(),
                t_attrs: Some(Vec::new()),
                /* Issue #245 — pretty-print whitespace inside the run. */
                pad: Some(Box::new(crate::RunPad {
                    open: b"\n  ".to_vec(),
                    after_rpr: b"\n  ".to_vec(),
                    close: b"\n".to_vec(),
                    inner: b"\n  ".to_vec(),
                })),
                bare_edge_ws: true,
                /* Issue #335 — literal hyphen characters in the `<w:t>`. */
                literal_hyphens: true,
            }],
            markers: vec![
                SourceMarker {
                    at: 6,
                    xml: br#"<w:proofErr w:type="spellStart"/>"#.to_vec(),
                    ..SourceMarker::default()
                },
                SourceMarker {
                    /* Issue #244 — a content span keeps its role. */
                    at: 11,
                    xml: br#"<w:r><w:fldChar w:fldCharType="begin"/></w:r>"#.to_vec(),
                    role: crate::MarkerRole::Content,
                    comment: None,
                    ..SourceMarker::default()
                },
                SourceMarker {
                    /* Issue #245 — a content control's two ends. */
                    at: 0,
                    xml: b"<w:sdt><w:sdtContent>".to_vec(),
                    role: crate::MarkerRole::Open {
                        id: 7,
                        close_xml: b"</w:sdtContent></w:sdt>".to_vec(),
                    },
                    comment: None,
                    ..SourceMarker::default()
                },
                SourceMarker {
                    at: 5,
                    xml: b"</w:sdtContent></w:sdt>".to_vec(),
                    role: crate::MarkerRole::Close { id: 7 },
                    comment: None,
                    ..SourceMarker::default()
                },
                SourceMarker {
                    /* Issue #450 — a second `<w:t>` of the run. */
                    at: 5,
                    xml: b"<w:t xml:space=\"preserve\">".to_vec(),
                    role: crate::MarkerRole::Inside,
                    ..SourceMarker::default()
                },
                SourceMarker {
                    /* Issue #243 — a comment anchor keeps its identity. */
                    at: 5,
                    xml: br#"<w:commentRangeEnd w:id="3"/>"#.to_vec(),
                    comment: Some(crate::CommentAnchor {
                        kind: crate::CommentAnchorKind::RangeEnd,
                        id: 3,
                    }),
                    ..SourceMarker::default()
                },
                SourceMarker {
                    /* Issue #384 — a marker's slot among the wrapper
                    boundaries, and a `_Toc*` bookmark's name. */
                    at: 11,
                    xml: br#"<w:bookmarkEnd w:id="4"/>"#.to_vec(),
                    closes_after: 2,
                    opens_before: 1,
                    toc_bookmark: Some("_Toc4".into()),
                    ..SourceMarker::default()
                },
            ],
            ..Default::default()
        };
        let Some(crate::Block::Paragraph(p)) = doc.blocks.get(0).cloned() else {
            panic!("paragraph");
        };
        doc.blocks.set(
            0,
            crate::Block::Paragraph(crate::Paragraph {
                source_markup: Some(Box::new(markup.clone())),
                /* Issue #246 — a field's source form travels too. */
                fields: vec![crate::Field {
                    start: 0,
                    end: 5,
                    instruction: "FILENAME".into(),
                    span: None,
                    source: Some(Box::new(crate::FieldSource {
                        locked: true,
                        instruction: "FILENAME".into(),
                        open: br#"<w:fldSimple w:instr=" FILENAME ">"#.to_vec(),
                        close: b"</w:fldSimple>".to_vec(),
                        by_hand: true,
                    })),
                }],
                ..p
            }),
        );
        let bytes = encode(&doc).unwrap();
        assert_ne!(bytes, plain);
        let back: Decoded<DocumentTree> = decode(&bytes).unwrap();
        let p0 = back.payload.nth_paragraph(0).unwrap();
        assert_eq!(p0.source_markup.as_deref(), Some(&markup));
        assert!(p0.fields[0].source.is_some(), "field source form");
        assert_eq!(encode(&back.payload).unwrap(), bytes, "byte-stable");
        /* No markup: the pre-#199 encoding, and it decodes to `None`. */
        let back: Decoded<DocumentTree> = decode(&plain).unwrap();
        assert!(
            back.payload
                .nth_paragraph(0)
                .unwrap()
                .source_markup
                .is_none()
        );
    }

    /// Issues #359 / #104 / #249 — the complex-script twins survive crash
    /// recovery byte-stably, and a style without them encodes exactly as
    /// before they existed (the unset twins are absent keys).
    #[test]
    fn complex_script_twins_round_trip_and_stay_absent_when_unset() {
        let latin = SpanStyle {
            font_size: Some(11.0),
            ..SpanStyle::default()
        };
        let plain = encode(&latin).unwrap();
        let has_key = |bytes: &[u8], key: &[u8]| bytes.windows(key.len()).any(|w| w == key);
        for key in [
            &b"font_size_cs"[..],
            b"bold_cs",
            b"italic_cs",
            b"char_style",
            b"font_family_cs",
        ] {
            assert!(
                !has_key(&plain, key),
                "unset twins are absent from the encoding"
            );
        }
        let twins = SpanStyle {
            font_size_cs: Some(14.0),
            bold_cs: Some(true),
            italic_cs: Some(false),
            char_style: Some("Emph".into()),
            font_family_cs: Some(crate::FontFamily::Amiri),
            ..latin
        };
        let bytes = encode(&twins).unwrap();
        let back: Decoded<SpanStyle> = decode(&bytes).unwrap();
        assert_eq!(back.payload, twins);
        assert_eq!(encode(&back.payload).unwrap(), bytes, "byte-stable");
        let old: Decoded<SpanStyle> = decode(&plain).unwrap();
        assert_eq!(old.payload.font_size_cs, None);
    }

    /// Issue #345 — a protected document's restriction survives crash
    /// recovery byte-stably; an unprotected one encodes exactly as before
    /// the field existed (no `protection` key).
    #[test]
    fn document_protection_round_trips_and_stays_absent_when_unset() {
        let has_key = |bytes: &[u8], key: &[u8]| bytes.windows(key.len()).any(|w| w == key);
        let plain = DocumentTree::from_text("x");
        let plain_bytes = encode(&plain).unwrap();
        assert!(!has_key(&plain_bytes, b"protection"));
        let mut protected = plain.clone();
        protected.settings.protection = Some(crate::DocumentProtection {
            edit: Some(crate::ProtectionEdit::Forms),
            enforcement: true,
            hash: Some("aGFzaA==".into()),
            salt: Some("c2FsdA==".into()),
            spin_count: Some(100_000),
            algorithm: Some("SHA-512".into()),
        });
        let bytes = encode(&protected).unwrap();
        let back: Decoded<DocumentTree> = decode(&bytes).unwrap();
        assert_eq!(back.payload.settings, protected.settings);
        assert_eq!(
            back.payload.protection_mode(),
            Some(crate::ProtectionEdit::Forms)
        );
        assert_eq!(encode(&back.payload).unwrap(), bytes, "byte-stable");
        let old: Decoded<DocumentTree> = decode(&plain_bytes).unwrap();
        assert_eq!(old.payload.settings.protection, None);
    }

    /// Issue #639 — the document's own tab grid survives crash recovery
    /// (else every default tab moves with it); a document without one
    /// encodes as before the field existed.
    #[test]
    fn default_tab_stop_round_trips_and_stays_absent_when_unset() {
        let key = b"default_tab_stop";
        let has_key = |bytes: &[u8]| bytes.windows(key.len()).any(|w| w == key);
        let plain = DocumentTree::from_text("a\tb");
        let plain_bytes = encode(&plain).unwrap();
        assert!(!has_key(&plain_bytes));
        let mut own = plain.clone();
        own.settings.default_tab_stop = Some(360);
        let bytes = encode(&own).unwrap();
        let back: Decoded<DocumentTree> = decode(&bytes).unwrap();
        assert_eq!(back.payload.settings.default_tab_stop_twips(), 360);
        assert_eq!(encode(&back.payload).unwrap(), bytes, "byte-stable");
        let old: Decoded<DocumentTree> = decode(&plain_bytes).unwrap();
        assert_eq!(old.payload.settings.default_tab_stop, None);
    }

    /// Issue #881 — so does its decimal sign.
    #[test]
    fn the_decimal_symbol_round_trips_and_stays_absent_when_unset() {
        let key = b"decimal_symbol";
        let has_key = |bytes: &[u8]| bytes.windows(key.len()).any(|w| w == key);
        let plain = DocumentTree::from_text("a\t1,5");
        assert!(!has_key(&encode(&plain).unwrap()));
        let mut own = plain.clone();
        own.settings.decimal_symbol = Some(',');
        let bytes = encode(&own).unwrap();
        let back: Decoded<DocumentTree> = decode(&bytes).unwrap();
        assert_eq!(back.payload.settings.decimal_symbol, Some(','));
        assert_eq!(encode(&back.payload).unwrap(), bytes, "byte-stable");
    }

    /// Issue #79 — the `<w:bidiVisual>` flag survives crash recovery.
    #[test]
    fn table_bidi_visual_round_trips() {
        let doc = DocumentTree::from_text("x")
            .insert_table(crate::BlockPath::top(1), 1, 3)
            .set_table_bidi_visual(crate::BlockPath::top(1), true);
        let bytes = encode(&doc).unwrap();
        let back: Decoded<DocumentTree> = decode(&bytes).unwrap();
        let t = back.payload.blocks[1].as_table().unwrap();
        assert!(t.props.bidi_visual);
        assert_eq!(encode(&back.payload).unwrap(), bytes);
    }

    #[test]
    fn document_encoding_is_deterministic_across_map_insertion_orders() {
        let a = rich_document();
        let mut b = rich_document();
        /* Same content, different HashMap insertion history. */
        let styles: Vec<_> = b.styles.drain().collect();
        for (k, v) in styles.into_iter().rev() {
            b.styles.insert(k, v);
        }
        let headers: Vec<_> = std::mem::take(&mut b.headers).into_iter().collect();
        for (k, v) in headers.into_iter().rev() {
            b.headers.insert(k, v);
        }
        assert_eq!(encode(&a).unwrap(), encode(&b).unwrap());
    }

    /// Informational — sizes and timings for a 50-page-shaped document
    /// (`tools/perf-fixtures`: 20 paragraphs per page). The browser-side
    /// budget check lives in the recovery e2e; this keeps a native
    /// reference number next to the codec.
    #[test]
    fn fifty_page_document_snapshot_cost_reference() {
        let filler = "The quick brown fox jumps over the lazy dog while the engine \
                      lays out justified Arabic and Latin text on an A4 page. ";
        let mut paras = Vec::new();
        for i in 0..1000u32 {
            let mut p = Paragraph {
                text: format!("{i}: {filler}{filler}{filler}"),
                ..Default::default()
            };
            p.source_xml =
                Some(format!("<w:p><w:r><w:t>{}</w:t></w:r></w:p>", p.text).into_bytes());
            paras.push(Block::Paragraph(p));
        }
        let doc = DocumentTree::from_blocks(paras);
        let t0 = std::time::Instant::now();
        let bytes = encode(&doc).unwrap();
        let enc = t0.elapsed();
        let t1 = std::time::Instant::now();
        let back: Decoded<DocumentTree> = decode(&bytes).unwrap();
        let dec = t1.elapsed();
        assert_eq!(back.payload.paragraph_count(), 1000);
        eprintln!(
            "[snapshot] 50p-shaped doc: {} bytes, encode {:?}, decode {:?}",
            bytes.len(),
            enc,
            dec
        );
    }
}
