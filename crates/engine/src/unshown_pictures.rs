//! Issue #299 — a picture that nothing shows any more leaves the document.
//!
//! Every step of the history is a document with its own table of pictures
//! (their bytes are shared). A deleted picture stays in the tables as long as
//! a step shows it: an undo brings it back, and so does a paste of what was
//! cut, which names a large picture by its key alone. With the last step that
//! shows it, it leaves the tables, and so the memory and the log.
//!
//! Only what this editor put in goes. A picture of an opened file belongs to
//! the file, shown or not.

use crate::drawing::ShapeFill;
use crate::media::is_minted_key;
use crate::nesting::for_each_paragraph_within;
use crate::{DocumentTree, ImageBlob, Paragraph, Shared};
use std::collections::{HashMap, HashSet};

/// `left` has gone from the history, and `steps` are what follows it, oldest
/// first: the pictures none of these shows go from their tables. `asked` says
/// that this was called for the step before `left` too; without that a table
/// may hold pictures that no step here ever showed.
pub(crate) fn leave_with(left: &DocumentTree, steps: &mut [DocumentTree], asked: bool) {
    let Some(oldest) = steps.first() else {
        return;
    };
    let own = oldest.media.keys().filter(|key| is_minted_key(key));
    let mut idle: HashSet<String> = own.cloned().collect();
    let nothing_went = || {
        let now = shown_apart(oldest, left);
        oldest.media.same(&left.media) && shown_apart(left, oldest).is_subset(&now)
    };
    if idle.is_empty() || (asked && nothing_went()) {
        return;
    }
    /* A step shows what the one before it does, but for what the two do not
    share. */
    let nothing = DocumentTree::default();
    let mut before = &nothing;
    for step in steps.iter() {
        for key in shown_apart(step, before) {
            idle.remove(key);
        }
        before = step;
    }
    if idle.is_empty() {
        return;
    }
    /* Steps that shared a table share the new one. */
    let mut tables: Vec<[Shared<HashMap<String, ImageBlob>>; 2]> = Vec::new();
    for step in steps {
        let known = tables.iter().find(|[old, _]| old.same(&step.media));
        let table = known.map(|[_, new]| new.clone()).unwrap_or_else(|| {
            let old = step.media.clone();
            let mut new = old.clone();
            new.retain(|key, _| !idle.contains(key));
            tables.push([old, new.clone()]);
            new
        });
        step.media = table;
    }
}

/// The pictures shown in what `doc` does not share with `other`.
fn shown_apart<'a>(doc: &'a DocumentTree, other: &DocumentTree) -> HashSet<&'a str> {
    let mut keys = HashSet::new();
    let mut add = |p: &'a Paragraph| {
        for object in &p.inline_objects {
            let drawn = object.drawing.iter().flat_map(|d| d.media_keys());
            keys.extend(drawn.chain(object.kind.image_media_key()));
        }
    };
    let (body, _) = doc.blocks.changed_since(&other.blocks);
    for_each_paragraph_within(doc.blocks.range(body), &mut add);
    for (own, others) in [
        (&doc.headers, &other.headers),
        (&doc.footers, &other.footers),
    ] {
        if !own.same(others) {
            for_each_paragraph_within(own.values().flatten(), &mut add);
        }
    }
    let notes = [
        (&doc.footnote_stories, &other.footnote_stories),
        (&doc.endnote_stories, &other.endnote_stories),
    ];
    for (own, others) in notes {
        if !own.same(others) {
            for_each_paragraph_within(own.values().flat_map(|note| &note.body), &mut add);
        }
    }
    if let Some(ShapeFill::Picture { key, .. }) = doc.settings.page_fill.as_ref().map(|f| &f.paint)
    {
        keys.insert(key);
    }
    keys
}
