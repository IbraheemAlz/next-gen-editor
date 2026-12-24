//! Issue #922 — a part of the document tree that is handed on, not copied.
//!
//! Every edit starts from a copy of the tree, and a command makes several.
//! The block list shares its elements ([`crate::Vector`]); the maps beside it
//! (styles, pictures, header parts, notes) were copied whole each time: every
//! picture's bytes for every letter. Behind a [`Shared`] a copy of the tree
//! holds the same part until one of them changes it.
//!
//! The pointer is the part's identity, as for a block: two trees with
//! [`Shared::same`] parts hold the same content, and nothing has to be
//! compared to know it.

use serde::{Deserialize, Deserializer, Serialize, Serializer};
use std::fmt;
use std::ops::{Deref, DerefMut};
use std::sync::Arc;

/// See the module docs. Reads and writes like the `T` it holds; a write
/// copies it first while another tree holds it too, so take `&mut` only to
/// change something.
pub struct Shared<T>(Arc<T>);

impl<T> Shared<T> {
    /// Whether both are the very same part. `false` says nothing about the
    /// content.
    pub fn same(&self, other: &Self) -> bool {
        Arc::ptr_eq(&self.0, &other.0)
    }
}

impl<T: Clone> Shared<T> {
    /// The part itself, copied when another tree holds it too.
    pub fn into_inner(self) -> T {
        Arc::unwrap_or_clone(self.0)
    }
}

impl<T> Deref for Shared<T> {
    type Target = T;

    fn deref(&self) -> &T {
        &self.0
    }
}

impl<T: Clone> DerefMut for Shared<T> {
    fn deref_mut(&mut self) -> &mut T {
        Arc::make_mut(&mut self.0)
    }
}

impl<T> Clone for Shared<T> {
    fn clone(&self) -> Self {
        Self(Arc::clone(&self.0))
    }
}

impl<T> From<T> for Shared<T> {
    fn from(part: T) -> Self {
        Self(Arc::new(part))
    }
}

impl<T: Default> Default for Shared<T> {
    fn default() -> Self {
        T::default().into()
    }
}

impl<T: fmt::Debug> fmt::Debug for Shared<T> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        (**self).fmt(f)
    }
}

impl<T: PartialEq> PartialEq for Shared<T> {
    fn eq(&self, other: &Self) -> bool {
        self.same(other) || **self == **other
    }
}

impl<T: Eq> Eq for Shared<T> {}

impl<T, A> FromIterator<A> for Shared<T>
where
    T: FromIterator<A>,
{
    fn from_iter<I: IntoIterator<Item = A>>(items: I) -> Self {
        T::from_iter(items).into()
    }
}

impl<'a, T> IntoIterator for &'a Shared<T>
where
    &'a T: IntoIterator,
{
    type Item = <&'a T as IntoIterator>::Item;
    type IntoIter = <&'a T as IntoIterator>::IntoIter;

    fn into_iter(self) -> Self::IntoIter {
        (&**self).into_iter()
    }
}

impl<'a, T: Clone> IntoIterator for &'a mut Shared<T>
where
    &'a mut T: IntoIterator,
{
    type Item = <&'a mut T as IntoIterator>::Item;
    type IntoIter = <&'a mut T as IntoIterator>::IntoIter;

    fn into_iter(self) -> Self::IntoIter {
        (&mut **self).into_iter()
    }
}

impl<T: Clone + IntoIterator> IntoIterator for Shared<T> {
    type Item = T::Item;
    type IntoIter = T::IntoIter;

    fn into_iter(self) -> Self::IntoIter {
        self.into_inner().into_iter()
    }
}

impl<T: Serialize> Serialize for Shared<T> {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        (**self).serialize(serializer)
    }
}

impl<'de, T: Deserialize<'de>> Deserialize<'de> for Shared<T> {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        T::deserialize(deserializer).map(Self::from)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Block, BlockPath, DocumentTree, ImageBlob, Paragraph};
    use std::collections::HashMap;

    #[test]
    fn a_copy_holds_the_same_part_until_one_changes_it() {
        let mut a: Shared<Vec<u8>> = vec![1, 2].into();
        let b = a.clone();
        assert!(a.same(&b));
        a.push(3);
        assert!(!a.same(&b));
        assert_eq!((&a[..], &b[..]), (&[1, 2, 3][..], &[1, 2][..]));
        /* Nobody else holds it any more: changed in place. */
        let before = a.as_ptr();
        a[0] = 7;
        assert_eq!(a.as_ptr(), before);
    }

    /// What an edit of the text copies: the paragraph, not the pictures.
    #[test]
    fn typing_copies_no_picture() {
        let picture = ImageBlob {
            content_type: "image/png".into(),
            data: vec![0; 1 << 20].into(),
        };
        let doc = DocumentTree {
            blocks: [Block::Paragraph(Paragraph::default())]
                .into_iter()
                .collect(),
            media: HashMap::from([("rId1".to_owned(), picture)]).into(),
            ..Default::default()
        };
        let at = crate::LogicalPos::new(BlockPath::top(0), 0);
        let next = doc.insert_text(at, "a");
        assert!(next.media.same(&doc.media));
        assert!(next.styles.same(&doc.styles));
        assert!(!next.blocks.ptr_eq(&doc.blocks));
    }
}
