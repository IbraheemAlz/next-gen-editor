//! Issue #1190 — the data parts behind the content controls follow an edit.
//!
//! A bound control (`engine::data_binding`) shows a value of another part of
//! the file, and Word takes that value over the control's words when it opens
//! the file. So every edit passes [`Engine::follow_bound_data`] on its way to
//! the undo stack, whatever command made it. What an edited control says goes
//! into its part, and every other control of the same value shows it in the
//! same step: the title on the cover and the one in the header. Where the part
//! cannot follow (a rich text mapping, a path only Word reads, text in two
//! paragraphs) the control loses its binding, or Word would put the old words
//! back; the save says so (`SaveNote::BindingsRemoved`).
//!
//! Opening a file is the other way round ([`with_data_shown`]): a program may
//! have filled in the part alone.

use super::*;
use crate::content_controls::filled;
use engine::data_binding::{Binding, BoundControl, BoundData, BoundPlace, Shown};
use format_docx::parts::bound_data::{Stored, is_author, stored, stored_at};

/// Whether `a`, a control of the document before an edit, is the control `b`
/// of the one after it.
fn same_control(a: &BoundControl, b: &BoundControl) -> bool {
    a.control.control.id == b.control.control.id && a.binding == b.binding
}

/// Whether `c` shows `value`, which its part stores.
fn agrees(c: &BoundControl, value: &str) -> bool {
    Shown::of(&c.control.control, value).is_some_and(|shown| c.shows(&shown))
}

/// `doc` with `value`, from its part, in the control `c`; `None` when it says
/// that already or has no way to.
fn with_value(doc: &DocumentTree, c: &BoundControl, value: &str) -> Option<DocumentTree> {
    let shown = Shown::of(&c.control.control, value).filter(|shown| !c.shows(shown))?;
    let tree = doc.story_tree(&c.story)?;
    let (edited, ..) = filled(doc.source_package.as_deref(), &tree, &c.control, &shown)?;
    doc.with_story_edit(&c.story, &edited)
}

/// `doc`, just read, with the values of its data parts in the controls that
/// say something else. It counts as unchanged and saves as the bytes it was
/// read from.
pub(crate) fn with_data_shown(doc: DocumentTree) -> DocumentTree {
    if !doc.settings.bound.any {
        return doc;
    }
    let mut out = doc.clone();
    let controls = doc.bound_controls();
    let bound = controls.iter().filter_map(|c| match &c.binding {
        Binding::Place(place) => Some((c, place)),
        Binding::Other(_) => None,
    });
    let (bound, places): (Vec<&BoundControl>, Vec<&BoundPlace>) = bound.unzip();
    /* Issue #1416 — all of them in one go: each part is read once. */
    let stored = stored_at(doc.source_package.as_deref(), &places);
    /* From the last one, so the places of the others hold. */
    for (c, is) in bound.into_iter().zip(stored).rev() {
        if let Stored::Value(value) = is
            && let Some(next) = with_value(&out, c, &value)
        {
            out = next;
        }
    }
    out.with_source_of(&doc)
}

/// What an edit makes of the control it changed.
enum Fate {
    /// Nothing: its part says the same, or there is none.
    Keep,
    /// The part gets this value.
    Store(String),
    /// The binding goes.
    Free,
}

fn fate(doc: &DocumentTree, data: &BoundData, c: &BoundControl, pasted: bool) -> Fate {
    let Binding::Place(place) = &c.binding else {
        return Fate::Free;
    };
    let is = match data.value(place) {
        Some(value) => Stored::Value(value.to_owned()),
        None => stored(doc.source_package.as_deref(), place),
    };
    let is = match is {
        Stored::Nowhere => return Fate::Keep,
        Stored::Unusable => return Fate::Free,
        Stored::Value(value) => value,
        Stored::Missing => String::new(),
    };
    if agrees(c, &is) {
        return Fate::Keep;
    }
    /* Pasted words are the ones the user sees: neither may the part of this
    document replace them, nor they its value. */
    match c.stored() {
        Some(value) if !pasted => Fate::Store(value),
        _ => Fate::Free,
    }
}

impl Engine {
    /// `doc`, an edit of `before` (both whole documents), with the data behind
    /// its bound controls following the words.
    pub(crate) fn follow_bound_data(
        &self,
        before: &DocumentTree,
        doc: DocumentTree,
    ) -> DocumentTree {
        if !doc.reaches_bound_controls(before) {
            return doc;
        }
        let (was, now) = (before.bound_controls(), doc.bound_controls());
        let mut data = BoundData::clone(&doc.settings.bound);
        data.any = true;
        /* The values the edit gave, each with the control that gave it. */
        let mut given: Vec<(&BoundPlace, &BoundControl, String)> = Vec::new();
        let mut out = doc.clone();
        for c in &now {
            let earlier: Vec<_> = was.iter().filter(|o| same_control(o, c)).collect();
            let settled = matches!(&c.binding, Binding::Place(place)
                if given.iter().any(|(p, ..)| *p == place));
            if settled || earlier.iter().any(|o| o.says == c.says) {
                continue;
            }
            match (fate(&doc, &data, c, earlier.is_empty()), &c.binding) {
                (Fate::Store(value), Binding::Place(place)) => {
                    data.set(place, value.clone());
                    given.push((place, c, value));
                }
                (Fate::Keep, _) => {}
                /* One that was pasted keeps the words it came with; only an
                edited one is worth a sentence. */
                _ => {
                    if let Some(freed) = out.without_data_binding(c) {
                        data.dropped += u32::from(!earlier.is_empty());
                        out = freed;
                    }
                }
            }
        }
        /* From the last one, so the places of the others hold. The paragraph
        that is being typed into stays: the caret is in it. */
        for c in now.iter().rev() {
            let Binding::Place(place) = &c.binding else {
                continue;
            };
            let value = given.iter().find(|(p, ..)| *p == place);
            if let Some((_, _, value)) = value.filter(|(_, by, _)| !c.is_beside(by))
                && let Some(next) = with_value(&out, c, value)
            {
                out = next;
            }
        }
        for (_, _, name) in given.iter().filter(|(place, ..)| is_author(place)) {
            out.settings.author = (!name.is_empty()).then(|| name.clone());
        }
        if *out.settings.bound != data {
            out.settings.bound = data.into();
        }
        out
    }
}
