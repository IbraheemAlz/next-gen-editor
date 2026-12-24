//! Issue #1150 - the pictures of a crash-recovery snapshot, each of them once.
//!
//! A snapshot writes the undo steps down as whole documents, and every one of
//! them held its pictures: thirteen megabytes of photos made 130 MB of snapshot,
//! more than a browser takes for one value, and from then on nothing was stored
//! any more. Now the documents NAME their pictures, and so does the source
//! package its larger parts; the bytes stand once beside them, in the snapshot
//! itself ([`crate::snapshot`] format v7) or, where the caller stores them, in a
//! row of their own that a later snapshot does not write again.
//!
//! A name says what the bytes are ([`package_key`]), so the name is enough to
//! know that a part is stored, and two snapshots of one state are the same
//! bytes. Working it out reads the whole part: [`PartNames`] does it once.

use crate::media::SharedBytes;
use crate::package::{MediaRef, PackageEntry, package_key};
use crate::shared::Shared;
use crate::{DocumentTree, ImageBlob, SourcePackage};
use std::collections::{BTreeMap, HashMap};

/// Parts by their names.
pub type Parts = BTreeMap<String, SharedBytes>;

/// A part of the source package from this size on stands beside it. The parts of
/// text are smaller and are read together.
const LARGE: usize = 16 * 1024;

/// The names of the parts in memory.
#[derive(Default)]
pub struct PartNames {
    /// By the address of the bytes, which stay where they are while they are held
    /// here.
    names: HashMap<usize, (SharedBytes, String)>,
}

impl PartNames {
    pub fn of(&mut self, bytes: &SharedBytes) -> String {
        let known = self
            .names
            .entry(bytes.address())
            .or_insert_with(|| (bytes.clone(), package_key(bytes)));
        known.1.clone()
    }

    /// These bytes came back under `name`.
    pub fn learn(&mut self, name: &str, bytes: &SharedBytes) {
        self.names
            .insert(bytes.address(), (bytes.clone(), name.to_string()));
    }

    /// Let go of everything but `parts`: a picture nobody has any more must not
    /// live on here.
    pub fn keep_only(&mut self, parts: &Parts) {
        self.names.retain(|_, (_, name)| parts.contains_key(name));
    }
}

type Media = Shared<HashMap<String, ImageBlob>>;

/// Replaces the pictures of `history` by their names; the pictures go to `parts`.
pub fn take_out(history: &mut [DocumentTree], names: &mut PartNames, parts: &mut Parts) {
    /* Most steps have the pictures of the one before. */
    let mut last: Option<(Media, Media)> = None;
    for tree in history {
        if tree.media.is_empty() {
            continue;
        }
        let named = match &last {
            Some((from, to)) if from.same(&tree.media) => to.clone(),
            _ => named(&tree.media, names, parts),
        };
        last = Some((std::mem::replace(&mut tree.media, named.clone()), named));
    }
}

fn named(media: &Media, names: &mut PartNames, parts: &mut Parts) -> Media {
    media
        .iter()
        .map(|(key, blob)| {
            let name = names.of(&blob.data);
            let content_type = blob.content_type.clone();
            let data = name.clone().into_bytes().into();
            parts.entry(name).or_insert_with(|| blob.data.clone());
            (key.clone(), ImageBlob { content_type, data })
        })
        .collect()
}

/// [`take_out`] undone. A picture that `find` has not leaves the document: its
/// frame stands empty there. `false` when that happened.
pub fn put_back(history: &mut [DocumentTree], find: &dyn Fn(&str) -> Option<SharedBytes>) -> bool {
    let mut complete = true;
    let mut last: Option<(Media, Media)> = None;
    for tree in history {
        if tree.media.is_empty() {
            continue;
        }
        let found = match &last {
            Some((from, to)) if same_names(from, &tree.media) => to.clone(),
            _ => tree
                .media
                .iter()
                .filter_map(|(key, blob)| {
                    let data = std::str::from_utf8(&blob.data).ok().and_then(find)?;
                    let content_type = blob.content_type.clone();
                    Some((key.clone(), ImageBlob { content_type, data }))
                })
                .collect::<Media>(),
        };
        complete &= found.len() == tree.media.len();
        last = Some((std::mem::replace(&mut tree.media, found.clone()), found));
    }
    complete
}

fn same_names(a: &Media, b: &Media) -> bool {
    a.len() == b.len()
        && a.iter().all(|(key, blob)| {
            b.get(key)
                .is_some_and(|o| o.data == blob.data && o.content_type == blob.content_type)
        })
}

impl SourcePackage {
    /// The parts that stand beside the package.
    pub fn large_parts(&self) -> impl Iterator<Item = &SharedBytes> {
        let parts = self.entries.iter().map(|entry| &entry.data);
        parts.filter(|data| data.len() >= LARGE)
    }

    /// The package without its larger parts: it names them, and they go to `parts`.
    pub fn without_parts(&self, names: &mut PartNames, parts: &mut Parts) -> SourcePackage {
        let entries = self.entries.iter().map(|entry| {
            if entry.data.len() < LARGE {
                return entry.clone();
            }
            let name = names.of(&entry.data);
            parts
                .entry(name.clone())
                .or_insert_with(|| entry.data.clone());
            PackageEntry {
                name: entry.name.clone(),
                data: SharedBytes::default(),
                media_ref: Some(MediaRef {
                    key: name,
                    len: entry.data.len() as u64,
                    ..MediaRef::default()
                }),
            }
        });
        SourcePackage {
            entries: entries.collect(),
            ..self.without_entries()
        }
    }

    /// [`Self::without_parts`] undone. `None` when a part is missing: a file saved
    /// from what is left would not open.
    pub fn with_parts(self, find: &dyn Fn(&str) -> Option<SharedBytes>) -> Option<SourcePackage> {
        let entries = self.entries.into_iter().map(|entry| {
            let Some(part) = &entry.media_ref else {
                return Some(entry);
            };
            let data = find(&part.key).filter(|data| data.len() as u64 == part.len)?;
            Some(PackageEntry {
                name: entry.name,
                data,
                media_ref: None,
            })
        });
        Some(SourcePackage {
            entries: entries.collect::<Option<_>>()?,
            ..self
        })
    }

    /// Issue #410 - the pictures the reader found in the package share its bytes.
    pub fn share_with(&self, media: &mut HashMap<String, ImageBlob>) {
        for entry in &self.entries {
            if let Some(blob) = media.get_mut(&entry.name)
                && blob.data == entry.data
            {
                blob.data = entry.data.clone();
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A picture deleted long ago does not stay in memory for its name's sake.
    #[test]
    fn a_name_is_forgotten_with_its_bytes() {
        let photo = |tint: u8| -> SharedBytes { vec![tint; 100].into() };
        let mut names = PartNames::default();
        let (kept, gone) = (photo(1), photo(2));
        let name = names.of(&kept);
        assert_ne!(names.of(&gone), name);
        assert_eq!(names.of(&photo(1)), name, "a name says what the bytes are");
        names.keep_only(&Parts::from([(name.clone(), kept.clone())]));
        assert!(names.names.values().all(|(_, n)| *n == name));
        assert!(!names.names.contains_key(&gone.address()));
    }
}
