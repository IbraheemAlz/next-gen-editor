//! Issue #306 — the start tags of the tracked changes of a paragraph: as the
//! file spelled them ([`crate::schema::change_tag`]) where a change is still the
//! one that was read, or a piece an edit cut off it.

use super::{revision_ids, source_bytes_trusted};
use crate::schema::change_tag;
use crate::schema::personal_info::signature_of;
use engine::{Paragraph, Revision, RevisionKind};
use std::collections::HashMap;

/// The tags the paragraph's source has for its changes, by what the model
/// holds of a change. A piece a split cut off has no id of its own.
#[derive(Default)]
pub(super) struct ChangeTags<'a>(HashMap<(RevisionKind, Option<u32>, &'a str, &'a str), &'a str>);

impl<'a> ChangeTags<'a> {
    pub fn of(para: &'a Paragraph) -> Self {
        let mut tags = HashMap::new();
        let markup = para.source_markup.as_deref();
        for c in markup
            .filter(|_| source_bytes_trusted())
            .iter()
            .flat_map(|m| &m.changes)
        {
            /* What nobody and no time is named for is no proof. */
            let nameless = c.author.is_empty() && c.date.is_empty();
            for id in [c.id, c.id.filter(|_| nameless)] {
                let change = (c.kind, id, c.author.as_str(), c.date.as_str());
                tags.entry(change).or_insert(c.tag.as_str());
            }
        }
        Self(tags)
    }

    /// The start tag of `rev` without its end. Word requires an id on every
    /// change, unique in the document: issue #295 — it is a
    /// [`revision_ids::token`] (the model's id, or a fresh one where the change
    /// has none), resolved package-wide when the save finishes.
    pub fn start(&self, rev: &Revision) -> String {
        let change = (rev.kind, rev.id, rev.author.as_str(), rev.date.as_str());
        match self.0.get(&change) {
            Some(tag) => revision_ids::with_token(tag, rev.id),
            None => {
                let (author, date) = signature_of(rev);
                change_tag::made(rev.kind, &revision_ids::token(rev.id), author, date)
            }
        }
    }
}
