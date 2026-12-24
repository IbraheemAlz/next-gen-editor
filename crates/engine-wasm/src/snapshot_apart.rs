//! Issues #212 / #1150 - what of a snapshot stands beside it.
//!
//! The document names its pictures, and the source package its larger parts
//! (`engine::snapshot_parts`). A snapshot that has to stand alone carries them
//! once. The worker keeps them in rows of their own instead, next to the source
//! package, asks for one at a time ([`Engine::part_to_store`]: a photo is read,
//! hashed and copied in a turn of its own, not fifty of them in one), and hands
//! back what a snapshot names before it recovers from it
//! ([`Engine::hand_over_part`]).

use crate::{Engine, EngineSnapshotV1, warn_console};
use engine::media::SharedBytes;
use engine::package::package_key;
use engine::snapshot::{SnapshotError, encode_document};
use engine::snapshot_parts::{self, PartNames, Parts};
use engine::{DocumentTree, SourcePackage};
use std::sync::Arc;
use wasm_bindgen::prelude::*;

/// What the caller keeps itself.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct Detach {
    /// The source package, under its key.
    pub package: bool,
    /// The pictures and the package's larger parts, under theirs.
    pub parts: bool,
}

/// What the engine remembers of the parts beside its snapshots. It goes with the
/// document.
#[derive(Default)]
pub(crate) struct Apart {
    names: PartNames,
    package: Option<Package>,
    /// Brought back for the recovery that is about to come.
    handed: Parts,
}

/// The source package as it was last encoded: once per document, it is set at
/// the open and shared by every undo step (an `Arc`, never changed).
struct Package {
    package: Arc<SourcePackage>,
    /// Without its larger parts, which are these.
    parts: Option<Parts>,
    key: String,
}

/// [`Engine::snapshot_apart`]'s answer.
pub(crate) struct Snapshot {
    pub bytes: Vec<u8>,
    pub package_hash: Option<String>,
    pub package: Option<Vec<u8>>,
    /// The names of the parts the caller has to have.
    pub parts: Vec<String>,
}

impl Apart {
    /// The key of `package`, and its bytes unless the caller holds `known`.
    fn package(
        &mut self,
        package: &Arc<SourcePackage>,
        without_parts: bool,
        known: Option<&str>,
        parts: &mut Parts,
    ) -> Result<(String, Option<Vec<u8>>), SnapshotError> {
        let same =
            |p: &&Package| Arc::ptr_eq(&p.package, package) && p.parts.is_some() == without_parts;
        if let Some(p) = self.package.as_ref().filter(same) {
            parts.extend(
                p.parts
                    .iter()
                    .flatten()
                    .map(|(n, b)| (n.clone(), b.clone())),
            );
            if known == Some(p.key.as_str()) {
                return Ok((p.key.clone(), None));
            }
        }
        let mut own = Parts::new();
        let bytes = if without_parts {
            encode_document(&package.without_parts(&mut self.names, &mut own))?
        } else {
            encode_document(&**package)?
        };
        let key = package_key(&bytes);
        parts.extend(own.iter().map(|(n, b)| (n.clone(), b.clone())));
        self.package = Some(Package {
            package: package.clone(),
            parts: without_parts.then_some(own),
            key: key.clone(),
        });
        let shipped = (known != Some(key.as_str())).then_some(bytes);
        Ok((key, shipped))
    }
}

impl Engine {
    /// The session as bytes, and beside them what `detach` says the caller keeps:
    /// the source package only when it does not hold it as `known_package` yet.
    pub(crate) fn snapshot_apart(
        &self,
        detach: Detach,
        known_package: Option<&str>,
    ) -> Result<Snapshot, SnapshotError> {
        let (state, mut snapshot) = self.capture_apart(detach, known_package)?;
        snapshot.bytes = encode_document(&state)?;
        Ok(snapshot)
    }

    /// [`Self::snapshot_apart`] before it is encoded.
    pub(crate) fn capture_apart(
        &self,
        detach: Detach,
        known_package: Option<&str>,
    ) -> Result<(EngineSnapshotV1, Snapshot), SnapshotError> {
        let mut state = self.capture_session();
        let mut apart = self.detached_package.borrow_mut();
        let apart = apart.get_or_insert_default();
        let mut parts = Parts::new();
        snapshot_parts::take_out(&mut state.doc_history, &mut apart.names, &mut parts);
        let mut shipped = None;
        if let Some(package) = &self.undo.current().source_package {
            if detach.package {
                let (key, bytes) =
                    apart.package(package, detach.parts, known_package, &mut parts)?;
                state.package_hash = Some(key);
                shipped = bytes;
            } else {
                let slim = package.without_parts(&mut apart.names, &mut parts);
                state.source_package = Some(Arc::new(slim));
            }
        }
        apart.names.keep_only(&parts);
        let named = if detach.parts {
            parts.into_keys().collect()
        } else {
            state.parts = parts;
            Vec::new()
        };
        let snapshot = Snapshot {
            bytes: Vec::new(),
            package_hash: state.package_hash.clone(),
            package: shipped,
            parts: named,
        };
        Ok((state, snapshot))
    }

    /// Brings the pictures of a snapshot of format `version` back into its
    /// documents, and answers its source package. Neither is there for sure: the
    /// second answer says whether one was named that could not be found.
    pub(crate) fn put_back(
        &self,
        s: &mut EngineSnapshotV1,
        current: Option<usize>,
        detached: Option<&[u8]>,
        version: u8,
    ) -> (Option<Arc<SourcePackage>>, bool) {
        let mut apart = self.detached_package.borrow_mut();
        let apart = apart.get_or_insert_default();
        let mut parts = std::mem::take(&mut apart.handed);
        parts.append(&mut s.parts);
        for (name, bytes) in &parts {
            apart.names.learn(name, bytes);
        }
        let find = |name: &str| parts.get(name).cloned();
        let named = s.source_package.is_some() || s.package_hash.is_some();
        let (complete, inline) = if version < NAMED_SINCE {
            /* Its documents hold their pictures; the package was written with
            references to those of the current one. */
            let media = |s: &EngineSnapshotV1| s.doc_history.get(current?).map(|d| d.media.clone());
            let inline = s
                .source_package
                .take()
                .and_then(|p| p.rehydrated_from(&*media(s)?));
            (true, inline)
        } else {
            let complete = snapshot_parts::put_back(&mut s.doc_history, &find);
            let inline = s.source_package.take();
            let inline = inline.and_then(|p| Arc::unwrap_or_clone(p).with_parts(&find));
            (complete, inline)
        };
        /* Issue #212 — a detached snapshot names its package by key; the bytes
        arrive beside it. */
        let package = match (inline, s.package_hash.take()) {
            (Some(p), _) => Some(Arc::new(p)),
            (None, Some(key)) => attach_package(apart, &key, detached, &find),
            (None, None) => None,
        };
        let lost = !complete || (named && package.is_none());
        (package, lost)
    }

    /// The documents a snapshot holds.
    fn snapshot_window(&self) -> Vec<DocumentTree> {
        let (behind, ahead) = self.snapshot_undo_window();
        self.undo.history_window(behind, ahead).0
    }
}

/// The first format in which the documents name their pictures.
const NAMED_SINCE: u8 = 7;

/// Issue #212 — the detached package a snapshot names by `key`, if `bytes` are
/// exactly that package and its parts are there. `None` (warned) when anything
/// is missing, mismatched or unreadable: the session then saves through the
/// minimal-package writer, the pre-#134 fallback.
fn attach_package(
    apart: &mut Apart,
    key: &str,
    bytes: Option<&[u8]>,
    find: &dyn Fn(&str) -> Option<SharedBytes>,
) -> Option<Arc<SourcePackage>> {
    let lost = |why: &str| {
        warn_console(&format!(
            "[engine] recovery: detached source package {key} {why}; \
             saving through the minimal-package writer"
        ));
    };
    let Some(bytes) = bytes else {
        lost("not supplied");
        return None;
    };
    /* Issue #269 — SHA-256 keys; a format-v1 (`pkg-` FNV) key from a snapshot
    persisted by the previous build is still verified, for one release (see
    `engine::snapshot`'s migration notes). */
    if !engine::package::package_key_matches(key, bytes) {
        lost("does not match what was supplied");
        return None;
    }
    let slim = match engine::snapshot::decode::<SourcePackage>(bytes) {
        Ok(decoded) => decoded.payload,
        Err(e) => {
            lost(&format!("is unreadable ({e})"));
            return None;
        }
    };
    let parts: Option<Parts> = slim
        .entries
        .iter()
        .filter_map(|e| e.media_ref.as_ref())
        .map(|part| Some((part.key.clone(), find(&part.key)?)))
        .collect();
    let named = parts.as_ref().is_some_and(|parts| !parts.is_empty());
    let Some(package) = slim.with_parts(find).map(Arc::new) else {
        lost("has not all of its parts");
        return None;
    };
    /* The next detached snapshot need not encode or ship again what the caller
    already stores. Issue #269 — except under a legacy key: those bytes are a
    v1 envelope, so the package is encoded anew, named by the SHA-256 of the
    bytes it ships, and shipped (the caller's legacy `known_package_hash` never
    matches). Nor one that was stored whole before issue #1150. */
    let as_before = !engine::package::is_legacy_package_key(key);
    apart.package = as_before.then(|| Package {
        package: package.clone(),
        parts: parts.filter(|_| named),
        key: key.to_string(),
    });
    Some(package)
}

#[wasm_bindgen]
impl Engine {
    /// Issue #1150 — a part a snapshot taken now would name and that is not among
    /// the `stored` ones: `{ name, bytes }`, or `undefined` when all are. At most
    /// one is read and hashed that was not before.
    pub fn part_to_store(&self, stored: Vec<String>) -> Result<JsValue, JsValue> {
        let Some((name, bytes)) = self.next_part(&stored) else {
            return Ok(JsValue::UNDEFINED);
        };
        let part = js_sys::Object::new();
        js_sys::Reflect::set(&part, &"name".into(), &name.into())?;
        /* Straight out of the document: the engine's memory never shrinks. */
        let bytes = js_sys::Uint8Array::from(&bytes[..]);
        js_sys::Reflect::set(&part, &"bytes".into(), &bytes)?;
        Ok(part.into())
    }

    /// Issue #1150 — a part the caller stores under `name`, for the snapshot of
    /// the next `Command::Recover`.
    pub fn hand_over_part(&mut self, name: String, bytes: Vec<u8>) {
        let apart = self.detached_package.get_mut().get_or_insert_default();
        apart.handed.insert(name, bytes.into());
    }
}

impl Engine {
    fn next_part(&self, stored: &[String]) -> Option<(String, SharedBytes)> {
        let mut apart = self.detached_package.borrow_mut();
        let names = &mut apart.get_or_insert_default().names;
        let history = self.snapshot_window();
        let pictures = history.iter().flat_map(|tree| tree.media.values());
        let pictures = pictures.map(|blob| &blob.data);
        let package = self.undo.current().source_package.as_deref();
        let parts = package.into_iter().flat_map(SourcePackage::large_parts);
        pictures.chain(parts).find_map(|bytes| {
            let name = names.of(bytes);
            (!stored.contains(&name)).then(|| (name, bytes.clone()))
        })
    }
}

#[cfg(test)]
#[path = "snapshot_apart_tests.rs"]
mod tests;
