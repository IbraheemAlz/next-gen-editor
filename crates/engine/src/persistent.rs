//! Issues #922 / #1071 — the document's list of top-level blocks, and a
//! table's list of rows: a persistent list whose elements are shared ONE BY
//! ONE.
//!
//! `im::Vector` shares chunks of 64 elements and keeps the elements inside
//! them. A chunk an edit reaches is copied whole, so a letter copied 64
//! paragraphs, text and all, and an Enter (an insertion re-balances the
//! chunks around it) several hundred: 8 ms of the 13 ms it took in a 500-page
//! document. With every element behind an [`Arc`] a chunk is 64 pointers and
//! only the element the edit changes is copied, for the undo history too.
//!
//! The pointer is the element's IDENTITY. Whoever keeps a copy of a list can
//! ask which elements of a later one are still the very same
//! ([`Vector::shared`]) without reading them: an element is only ever changed
//! through [`Arc::make_mut`], which copies it while someone else holds it. The
//! copy has to be kept for that: an element nobody else holds is changed in
//! place, and its address says nothing.

use im::vector as chunks;
use serde::{Deserialize, Deserializer, Serialize, Serializer};
use std::fmt;
use std::ops::{Bound, Range, RangeBounds};
use std::sync::Arc;

/// See the module docs. The methods are those of [`im::Vector`], and those of
/// [`Vec`] that a list of rows is changed with.
pub struct Vector<T> {
    items: im::Vector<Arc<T>>,
}

impl<T> Vector<T> {
    pub fn new() -> Self {
        Self {
            items: im::Vector::new(),
        }
    }

    pub fn len(&self) -> usize {
        self.items.len()
    }

    pub fn is_empty(&self) -> bool {
        self.items.is_empty()
    }

    pub fn iter(&self) -> Iter<'_, T> {
        Iter(Some(self.items.iter()))
    }

    /// The elements with their identity (see the module docs).
    pub fn iter_shared(&self) -> chunks::Iter<'_, Arc<T>> {
        self.items.iter()
    }

    /// The elements of `from..`, without walking to `from`.
    pub fn iter_from(&self, from: usize) -> impl Iterator<Item = &T> {
        let len = self.len();
        let rest = (from < len).then(|| self.items.focus().narrow(from..len));
        rest.into_iter().flatten().map(|item| &**item)
    }

    pub fn get(&self, index: usize) -> Option<&T> {
        self.items.get(index).map(|item| &**item)
    }

    /// The element at `index` with its identity (see the module docs).
    pub fn shared(&self, index: usize) -> Option<&Arc<T>> {
        self.items.get(index)
    }

    /// The elements of `range`, without walking to its start.
    ///
    /// # Panics
    /// When the range reaches past the end.
    pub fn range(&self, range: impl RangeBounds<usize>) -> Iter<'_, T> {
        let range = self.bounds(range);
        assert!(range.end <= self.len(), "past the end: {range:?}");
        /* `im` narrows to no empty range. */
        let some = !range.is_empty();
        Iter(some.then(|| self.items.focus().narrow(range).into_iter()))
    }

    fn bounds(&self, range: impl RangeBounds<usize>) -> std::ops::Range<usize> {
        let from = match range.start_bound() {
            Bound::Included(&i) => i,
            Bound::Excluded(&i) => i + 1,
            Bound::Unbounded => 0,
        };
        let to = match range.end_bound() {
            Bound::Included(&i) => i + 1,
            Bound::Excluded(&i) => i,
            Bound::Unbounded => self.len(),
        };
        from..to
    }

    pub fn front(&self) -> Option<&T> {
        self.items.front().map(|item| &**item)
    }

    pub fn first(&self) -> Option<&T> {
        self.front()
    }

    pub fn last(&self) -> Option<&T> {
        self.items.last().map(|item| &**item)
    }

    pub fn clear(&mut self) {
        self.items.clear();
    }

    pub fn push_back(&mut self, value: T) {
        self.items.push_back(Arc::new(value));
    }

    pub fn push(&mut self, value: T) {
        self.push_back(value);
    }

    /// An element of another list, shared with it.
    pub fn push_shared(&mut self, value: Arc<T>) {
        self.items.push_back(value);
    }

    pub fn push_front(&mut self, value: T) {
        self.items.push_front(Arc::new(value));
    }

    /// # Panics
    /// When `index` is past the end.
    pub fn insert(&mut self, index: usize, value: T) {
        self.items.insert(index, Arc::new(value));
    }

    pub fn truncate(&mut self, len: usize) {
        self.items.truncate(len);
    }

    /// The elements `at..`, taken out of the list.
    ///
    /// # Panics
    /// When `at` is past the end.
    pub fn split_off(&mut self, at: usize) -> Self {
        Self {
            items: self.items.split_off(at),
        }
    }

    pub fn swap(&mut self, a: usize, b: usize) {
        self.items.swap(a, b);
    }

    pub fn retain(&mut self, mut keep: impl FnMut(&T) -> bool) {
        self.items.retain(|item| keep(item));
    }

    /// Put `with` in the place of the elements of `range`; the others stay the
    /// very ones they were.
    ///
    /// # Panics
    /// When the range reaches past the end.
    pub fn splice(&mut self, range: impl RangeBounds<usize>, with: impl IntoIterator<Item = T>) {
        let range = self.bounds(range);
        let mut behind = self.items.split_off(range.start);
        let rest = behind.split_off(range.len());
        self.extend(with);
        self.items.append(rest);
    }

    /// The elements in `range`, shared with `self`.
    pub fn part(&self, range: Range<usize>) -> Self {
        let mut part = self.clone();
        part.truncate(range.end);
        part.split_off(range.start)
    }

    /// Issue #1071 — what an edit changed: the elements that `self` and
    /// `before` do not share, counted from both ends; the range here and the
    /// one there.
    pub fn changed_since(&self, before: &Self) -> (Range<usize>, Range<usize>) {
        let (front, back) = self.common_ends(before);
        let back = back.min(self.len().min(before.len()) - front);
        (front..self.len() - back, front..before.len() - back)
    }

    /// Whether the two hold the very same elements: nothing changed from one
    /// to the other.
    pub fn ptr_eq(&self, other: &Self) -> bool {
        self.len() == other.len()
            && (self.items.ptr_eq(&other.items)
                /* A short list has no chunk of its own to compare. */
                || self
                    .iter_shared()
                    .zip(other.iter_shared())
                    .all(|(a, b)| Arc::ptr_eq(a, b)))
    }

    /// How many elements the two share at their front and at their back, each
    /// counted on its own: in two equal lists all of them, twice.
    pub fn common_ends(&self, other: &Self) -> (usize, usize) {
        let same = |(a, b): &(&Arc<T>, &Arc<T>)| Arc::ptr_eq(a, b);
        let front = self.iter_shared().zip(other.iter_shared());
        let back = self.iter_shared().rev().zip(other.iter_shared().rev());
        (
            front.take_while(same).count(),
            back.take_while(same).count(),
        )
    }
}

impl<T: PartialEq> Vector<T> {
    /// This list, where it says the same as `before`, made of the very same
    /// elements: from either end up to the first one that says something else.
    pub fn sharing(mut self, before: &Self) -> Self {
        fn alike<'a, T: PartialEq>(
            pairs: impl Iterator<Item = (&'a Arc<T>, &'a Arc<T>)>,
        ) -> Vec<&'a Arc<T>> {
            pairs
                .take_while(|(now, then)| Arc::ptr_eq(now, then) || now == then)
                .map(|(_, then)| then)
                .collect()
        }
        let len = self.len();
        let front = alike(self.iter_shared().zip(before.iter_shared()));
        let rest = len.min(before.len()) - front.len();
        let back = self.iter_shared().rev().zip(before.iter_shared().rev());
        let back = alike(back.take(rest));
        let front = front.into_iter().enumerate();
        let back = back.into_iter().enumerate().map(|(i, b)| (len - 1 - i, b));
        let new: Vec<(usize, Arc<T>)> = front
            .chain(back)
            .filter(|(i, then)| self.shared(*i).is_some_and(|now| !Arc::ptr_eq(now, then)))
            .map(|(i, then)| (i, then.clone()))
            .collect();
        for (i, then) in new {
            self.items.set(i, then);
        }
        self
    }
}

impl<T: Clone> Vector<T> {
    /// The element at `index`, to be changed: copied first when another list
    /// holds it too.
    pub fn get_mut(&mut self, index: usize) -> Option<&mut T> {
        self.items.get_mut(index).map(Arc::make_mut)
    }

    pub fn first_mut(&mut self) -> Option<&mut T> {
        self.get_mut(0)
    }

    pub fn last_mut(&mut self) -> Option<&mut T> {
        self.items.back_mut().map(Arc::make_mut)
    }

    /// Every element handed out is copied first when another list holds it
    /// too: to change a few, walk with [`Self::iter`] and take those with
    /// [`Self::get_mut`].
    pub fn iter_mut(&mut self) -> IterMut<'_, T> {
        IterMut(self.items.iter_mut())
    }

    pub fn to_vec(&self) -> Vec<T> {
        self.iter().cloned().collect()
    }

    /// Put `value` at `index`; answers what was there.
    ///
    /// # Panics
    /// When `index` is past the end.
    pub fn set(&mut self, index: usize, value: T) -> T {
        Arc::unwrap_or_clone(self.items.set(index, Arc::new(value)))
    }

    /// [`Self::set`] of an element another list holds: it stays the same one.
    ///
    /// # Panics
    /// When `index` is past the end.
    pub fn share(&mut self, index: usize, value: Arc<T>) {
        self.items.set(index, value);
    }

    /// # Panics
    /// When `index` is past the end.
    pub fn remove(&mut self, index: usize) -> T {
        Arc::unwrap_or_clone(self.items.remove(index))
    }

    pub fn pop_front(&mut self) -> Option<T> {
        self.items.pop_front().map(Arc::unwrap_or_clone)
    }

    pub fn pop_back(&mut self) -> Option<T> {
        self.items.pop_back().map(Arc::unwrap_or_clone)
    }

    pub fn pop(&mut self) -> Option<T> {
        self.pop_back()
    }
}

impl<T> Clone for Vector<T> {
    fn clone(&self) -> Self {
        Self {
            items: self.items.clone(),
        }
    }
}

impl<T> Default for Vector<T> {
    fn default() -> Self {
        Self::new()
    }
}

impl<T: fmt::Debug> fmt::Debug for Vector<T> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_list().entries(self.iter()).finish()
    }
}

impl<T: PartialEq> PartialEq for Vector<T> {
    fn eq(&self, other: &Self) -> bool {
        self.len() == other.len()
            && (self.ptr_eq(other)
                || self
                    .items
                    .iter()
                    .zip(other.items.iter())
                    .all(|(a, b)| Arc::ptr_eq(a, b) || a == b))
    }
}

impl<T> std::ops::Index<usize> for Vector<T> {
    type Output = T;
    fn index(&self, index: usize) -> &T {
        &self.items[index]
    }
}

impl<T: Clone> std::ops::IndexMut<usize> for Vector<T> {
    fn index_mut(&mut self, index: usize) -> &mut T {
        Arc::make_mut(&mut self.items[index])
    }
}

impl<T> FromIterator<T> for Vector<T> {
    fn from_iter<I: IntoIterator<Item = T>>(iter: I) -> Self {
        Self {
            items: iter.into_iter().map(Arc::new).collect(),
        }
    }
}

impl<T> From<Vec<T>> for Vector<T> {
    fn from(values: Vec<T>) -> Self {
        values.into_iter().collect()
    }
}

impl<T> Extend<T> for Vector<T> {
    fn extend<I: IntoIterator<Item = T>>(&mut self, iter: I) {
        self.items.extend(iter.into_iter().map(Arc::new));
    }
}

/// Written as the sequence of its elements, as the `im::Vector` it replaced
/// was: a snapshot does not change.
impl<T: Serialize> Serialize for Vector<T> {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.collect_seq(self.iter())
    }
}

impl<'de, T: Deserialize<'de>> Deserialize<'de> for Vector<T> {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        Vec::deserialize(deserializer).map(Self::from)
    }
}

/// [`Vector::iter`].
pub struct Iter<'a, T>(Option<chunks::Iter<'a, Arc<T>>>);

impl<'a, T> Iterator for Iter<'a, T> {
    type Item = &'a T;
    fn next(&mut self) -> Option<&'a T> {
        self.0.as_mut()?.next().map(|item| &**item)
    }
    fn size_hint(&self) -> (usize, Option<usize>) {
        self.0.as_ref().map_or((0, Some(0)), Iterator::size_hint)
    }
}

impl<T> DoubleEndedIterator for Iter<'_, T> {
    fn next_back(&mut self) -> Option<Self::Item> {
        self.0.as_mut()?.next_back().map(|item| &**item)
    }
}

impl<T> ExactSizeIterator for Iter<'_, T> {}

impl<'a, T> IntoIterator for &'a Vector<T> {
    type Item = &'a T;
    type IntoIter = Iter<'a, T>;
    fn into_iter(self) -> Iter<'a, T> {
        self.iter()
    }
}

/// [`Vector::iter_mut`].
pub struct IterMut<'a, T>(chunks::IterMut<'a, Arc<T>>);

impl<'a, T: Clone> Iterator for IterMut<'a, T> {
    type Item = &'a mut T;
    fn next(&mut self) -> Option<&'a mut T> {
        self.0.next().map(Arc::make_mut)
    }
    fn size_hint(&self) -> (usize, Option<usize>) {
        self.0.size_hint()
    }
}

impl<T: Clone> DoubleEndedIterator for IterMut<'_, T> {
    fn next_back(&mut self) -> Option<Self::Item> {
        self.0.next_back().map(Arc::make_mut)
    }
}

impl<T: Clone> ExactSizeIterator for IterMut<'_, T> {}

impl<'a, T: Clone> IntoIterator for &'a mut Vector<T> {
    type Item = &'a mut T;
    type IntoIter = IterMut<'a, T>;
    fn into_iter(self) -> IterMut<'a, T> {
        self.iter_mut()
    }
}

/// The elements themselves: copied where another list holds them too.
pub struct IntoIter<T>(chunks::ConsumingIter<Arc<T>>);

impl<T: Clone> Iterator for IntoIter<T> {
    type Item = T;
    fn next(&mut self) -> Option<T> {
        self.0.next().map(Arc::unwrap_or_clone)
    }
    fn size_hint(&self) -> (usize, Option<usize>) {
        self.0.size_hint()
    }
}

impl<T: Clone> IntoIterator for Vector<T> {
    type Item = T;
    type IntoIter = IntoIter<T>;
    fn into_iter(self) -> IntoIter<T> {
        IntoIter(self.items.into_iter())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn list(n: usize) -> Vector<String> {
        (0..n).map(|i| format!("item {i}")).collect()
    }

    /// How many elements of `now` are not the very ones of `then`.
    fn copied(then: &Vector<String>, now: &Vector<String>) -> usize {
        now.iter_shared()
            .filter(|a| !then.iter_shared().any(|b| Arc::ptr_eq(a, b)))
            .count()
    }

    /// Whatever is done to a copy, the original keeps its elements, and the
    /// copy shares every one that was not touched.
    #[test]
    fn an_edit_copies_the_element_it_changes_and_no_other() {
        for n in [0, 1, 3, 500] {
            let then = list(n);
            assert!(then.clone().ptr_eq(&then), "{n}");
            assert_eq!(list(n).ptr_eq(&then), n == 0, "{n}");
        }
        let then = list(500);
        let mut now = then.clone();
        now.get_mut(250).expect("in range").push('!');
        assert!(!now.ptr_eq(&then));
        assert_eq!(copied(&then, &now), 1);
        now.insert(100, "new".into());
        assert_eq!(copied(&then, &now), 2);
        assert_eq!(now.remove(400), "item 399");
        now[10].push('?');
        assert_eq!(now.set(11, "set".into()), "item 11");
        assert_eq!(copied(&then, &now), 4);
        assert_eq!((then.len(), now.len()), (500, 500));
        assert_eq!(then[250], "item 250");
        assert_eq!(now[251], "item 250!");
        assert!(
            then.iter()
                .enumerate()
                .all(|(i, s)| *s == format!("item {i}"))
        );
    }

    /// Random edits next to a plain `Vec`: the two never differ, and an undo
    /// (an old copy) is untouched by what came after it.
    #[test]
    fn random_edits_match_a_plain_vec() {
        let mut seed = 0x9e37_79b9_7f4a_7c15_u64;
        let mut rnd = |n: usize| {
            seed ^= seed << 13;
            seed ^= seed >> 7;
            seed ^= seed << 17;
            (seed % n.max(1) as u64) as usize
        };
        let mut plain: Vec<String> = (0..300).map(|i| format!("item {i}")).collect();
        let mut shared: Vector<String> = plain.clone().into();
        let mut history = Vec::new();
        for round in 0..2_000 {
            if round % 100 == 0 {
                history.push((plain.clone(), shared.clone()));
            }
            let at = rnd(plain.len());
            match rnd(8) {
                0 | 1 if !plain.is_empty() => {
                    plain[at].push('x');
                    shared.get_mut(at).expect("in range").push('x');
                }
                2 | 3 => {
                    plain.insert(at, format!("new {round}"));
                    shared.insert(at, format!("new {round}"));
                }
                4 if !plain.is_empty() => assert_eq!(plain.remove(at), shared.remove(at)),
                5 => {
                    plain.push(format!("back {round}"));
                    shared.push_back(format!("back {round}"));
                }
                6 if round % 5 == 1 => {
                    let to = at + rnd(plain.len() + 1 - at);
                    let with = (0..rnd(70)).map(|i| format!("{round}:{i}"));
                    let with = with.collect::<Vec<_>>();
                    plain.splice(at..to, with.clone());
                    shared.splice(at..to, with);
                }
                6 if round % 5 == 2 => {
                    let mut rest = shared.split_off(at);
                    assert!(plain[at..].iter().eq(rest.iter()));
                    rest.push("end".into());
                    plain.push("end".into());
                    shared.splice(at.., rest);
                }
                6 if round % 5 == 3 => {
                    plain.retain(|s| s.len() % 7 != 3);
                    shared.retain(|s| s.len() % 7 != 3);
                }
                6 if round % 5 == 0 => {
                    plain.truncate(at);
                    shared.truncate(at);
                    plain.extend((0..200).map(|i| format!("{round}/{i}")));
                    shared.extend((0..200).map(|i| format!("{round}/{i}")));
                }
                _ => assert_eq!(plain.pop(), shared.pop_back()),
            }
            assert_eq!(plain.len(), shared.len());
        }
        history.push((plain, shared));
        for (plain, shared) in history {
            assert!(plain.iter().eq(shared.iter()));
            assert!(plain.iter().rev().eq(shared.iter().rev()));
            for from in [0, 1, plain.len() / 2, plain.len()] {
                assert!(plain[from..].iter().eq(shared.iter_from(from)));
                assert!(plain[from..].iter().eq(shared.range(from..)));
                assert!(plain[..from].iter().rev().eq(shared.range(..from).rev()));
            }
            assert_eq!(plain, shared.into_iter().collect::<Vec<_>>());
        }
    }
}
