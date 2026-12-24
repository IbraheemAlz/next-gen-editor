//! Issue #1337 — the stories beside the body, each handed on by itself.
//!
//! The headers, the footers and the notes of a document stand in tables beside
//! its blocks. A table behind a [`Shared`] is one part: a letter in a note made
//! a copy of every note, which the undo step kept, and whoever asks what an
//! edit changed read them all. In [`Parts`] every entry is shared too: a write
//! copies the entry it is about, and two tables say by pointer which of their
//! entries are the same.

use crate::Shared;
use serde::{Deserialize, Deserializer, Serialize, Serializer};
use std::borrow::Borrow;
use std::collections::{HashMap, hash_map};
use std::hash::Hash;
use std::iter::Map;
use std::ops::Index;

/// See the module docs. Reads and writes like the map of the `V`s; take `&mut`
/// of an entry only to change it.
#[derive(Debug, Clone)]
pub struct Parts<K, V>(HashMap<K, Shared<V>>);

impl<K, V> Parts<K, V> {
    pub fn len(&self) -> usize {
        self.0.len()
    }

    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }

    pub fn clear(&mut self) {
        self.0.clear();
    }

    pub fn keys(&self) -> hash_map::Keys<'_, K, Shared<V>> {
        self.0.keys()
    }

    pub fn values(&self) -> impl Iterator<Item = &V> + Clone {
        self.0.values().map(|part| &**part)
    }

    pub fn iter(&self) -> Iter<'_, K, V> {
        self.into_iter()
    }
}

impl<K, V: Clone> Parts<K, V> {
    pub fn values_mut(&mut self) -> impl Iterator<Item = &mut V> {
        self.0.values_mut().map(|part| &mut **part)
    }

    pub fn iter_mut(&mut self) -> IterMut<'_, K, V> {
        self.into_iter()
    }
}

impl<K: Eq + Hash, V> Parts<K, V> {
    pub fn insert(&mut self, key: K, part: V) -> Option<Shared<V>> {
        self.0.insert(key, part.into())
    }

    pub fn contains_key<Q>(&self, key: &Q) -> bool
    where
        K: Borrow<Q>,
        Q: Eq + Hash + ?Sized,
    {
        self.0.contains_key(key)
    }

    pub fn get<Q>(&self, key: &Q) -> Option<&V>
    where
        K: Borrow<Q>,
        Q: Eq + Hash + ?Sized,
    {
        self.0.get(key).map(|part| &**part)
    }

    pub fn get_key_value<Q>(&self, key: &Q) -> Option<(&K, &V)>
    where
        K: Borrow<Q>,
        Q: Eq + Hash + ?Sized,
    {
        self.0.get_key_value(key).map(|(key, part)| (key, &**part))
    }

    pub fn get_mut<Q>(&mut self, key: &Q) -> Option<&mut V>
    where
        K: Borrow<Q>,
        Q: Eq + Hash + ?Sized,
        V: Clone,
    {
        self.0.get_mut(key).map(|part| &mut **part)
    }

    pub fn remove<Q>(&mut self, key: &Q) -> Option<Shared<V>>
    where
        K: Borrow<Q>,
        Q: Eq + Hash + ?Sized,
    {
        self.0.remove(key)
    }
}

impl<K: Eq + Hash, V> Shared<Parts<K, V>> {
    /// The entries that are not the very ones of `before`: what an edit wrote,
    /// each with what stood there. One it took away is not among them.
    pub fn written_since<'a>(
        &'a self,
        before: &'a Self,
    ) -> impl Iterator<Item = (&'a K, Option<&'a V>, &'a V)> {
        let entries = (!self.same(before)).then(|| self.0.iter());
        entries.into_iter().flatten().filter_map(|(key, now)| {
            let was = before.0.get(key);
            let same = was.is_some_and(|was| was.same(now));
            (!same).then(|| (key, was.map(|was| &**was), &**now))
        })
    }
}

impl<K: Clone + Eq + Hash, V: Clone + PartialEq> Shared<Parts<K, V>> {
    /// Made anew, it is the very same table as `before` where it says the
    /// same, and has the very same entries where those do.
    pub(crate) fn share(&mut self, before: &Self) {
        if self.same(before) {
            return;
        }
        let mut same = self.len() == before.len();
        for (key, now) in &mut self.0 {
            match before.0.get(key) {
                Some(then) if then == now => *now = then.clone(),
                _ => same = false,
            }
        }
        if same {
            *self = before.clone();
        }
    }
}

impl<K, V> Default for Parts<K, V> {
    fn default() -> Self {
        Self(HashMap::new())
    }
}

impl<K: Eq + Hash, V: PartialEq> PartialEq for Parts<K, V> {
    fn eq(&self, other: &Self) -> bool {
        self.0 == other.0
    }
}

impl<K, V, Q> Index<&Q> for Parts<K, V>
where
    K: Eq + Hash + Borrow<Q>,
    Q: Eq + Hash + ?Sized,
{
    type Output = V;

    fn index(&self, key: &Q) -> &V {
        &self.0[key]
    }
}

type Iter<'a, K, V> =
    Map<hash_map::Iter<'a, K, Shared<V>>, fn((&'a K, &'a Shared<V>)) -> (&'a K, &'a V)>;

impl<'a, K, V> IntoIterator for &'a Parts<K, V> {
    type Item = (&'a K, &'a V);
    type IntoIter = Iter<'a, K, V>;

    fn into_iter(self) -> Self::IntoIter {
        self.0.iter().map(|(key, part)| (key, &**part))
    }
}

type IterMut<'a, K, V> =
    Map<hash_map::IterMut<'a, K, Shared<V>>, fn((&'a K, &'a mut Shared<V>)) -> (&'a K, &'a mut V)>;

impl<'a, K, V: Clone> IntoIterator for &'a mut Parts<K, V> {
    type Item = (&'a K, &'a mut V);
    type IntoIter = IterMut<'a, K, V>;

    fn into_iter(self) -> Self::IntoIter {
        self.0.iter_mut().map(|(key, part)| (key, &mut **part))
    }
}

impl<K, V: Clone> IntoIterator for Parts<K, V> {
    type Item = (K, V);
    type IntoIter = Map<hash_map::IntoIter<K, Shared<V>>, fn((K, Shared<V>)) -> (K, V)>;

    fn into_iter(self) -> Self::IntoIter {
        self.0
            .into_iter()
            .map(|(key, part)| (key, part.into_inner()))
    }
}

impl<K: Eq + Hash, V> FromIterator<(K, V)> for Parts<K, V> {
    fn from_iter<I: IntoIterator<Item = (K, V)>>(items: I) -> Self {
        Self(items.into_iter().map(|(k, v)| (k, v.into())).collect())
    }
}

impl<K: Eq + Hash, V> From<HashMap<K, V>> for Parts<K, V> {
    fn from(parts: HashMap<K, V>) -> Self {
        parts.into_iter().collect()
    }
}

impl<K: Eq + Hash, V> From<HashMap<K, V>> for Shared<Parts<K, V>> {
    fn from(parts: HashMap<K, V>) -> Self {
        Parts::from(parts).into()
    }
}

/// In the order of the keys, as every table of a snapshot.
impl<K: Ord + Serialize, V: Serialize> Serialize for Parts<K, V> {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        crate::snapshot::ser_sorted_map(&self.0, serializer)
    }
}

impl<'de, K, V> Deserialize<'de> for Parts<K, V>
where
    K: Deserialize<'de> + Eq + Hash,
    V: Deserialize<'de>,
{
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        HashMap::deserialize(deserializer).map(Self)
    }
}

#[cfg(test)]
mod tests {
    use crate::{Block, DocumentTree, NoteKind, Paragraph};

    fn text(text: &str) -> Vec<Block> {
        let text = text.to_string();
        vec![Block::Paragraph(Paragraph {
            text,
            ..Default::default()
        })]
    }

    /// What an edit of a note copies: that note, not the other ones.
    #[test]
    fn a_story_is_copied_alone() {
        let mut doc = DocumentTree::from_text("text");
        for id in 1..=3 {
            doc = doc.with_updated_note_story(NoteKind::Footnote, id, text("a note"));
            doc = doc.with_updated_header_part(&format!("rId{id}"), text("a header"));
        }
        let next = doc.with_updated_note_story(NoteKind::Footnote, 2, text("another"));
        let next = next.with_updated_header_part("rId3", text("another"));
        let notes = next.footnote_stories.written_since(&doc.footnote_stories);
        let notes: Vec<_> = notes.map(|(id, was, _)| (*id, was.is_some())).collect();
        assert_eq!(notes, [(2, true)]);
        let headers = next.headers.written_since(&doc.headers);
        let headers: Vec<_> = headers
            .map(|(id, was, _)| (&id[..], was.is_some()))
            .collect();
        assert_eq!(headers, [("rId3", true)]);
        assert_eq!(next.footers.written_since(&doc.footers).count(), 0);
    }
}
