//! Issue #1190 — the data parts behind the content controls follow an edit.
//!
//! A bound control (`engine::data_binding`) shows a value of another part of
//! the file, and Word takes that value over the control's words when it opens
//! the file. So every edit passes [`Engine::follow_bound_data`] on its way to
//! the undo stack, whatever command made it: a control whose words changed
//! loses its binding, or Word would put the old words back; the save says so
//! (`SaveNote::BindingsRemoved`).

use super::*;
use engine::data_binding::{BoundControl, BoundData};

/// Whether `a`, a control of the document before an edit, is the control `b`
/// of the one after it.
fn same_control(a: &BoundControl, b: &BoundControl) -> bool {
    a.control.control.id == b.control.control.id && a.binding == b.binding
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
        let was = before.bound_controls();
        let mut data = BoundData::clone(&doc.settings.bound);
        data.any = true;
        let mut out = doc;
        for c in out.bound_controls() {
            let earlier: Vec<_> = was.iter().filter(|o| same_control(o, &c)).collect();
            if earlier.iter().any(|o| o.says == c.says) {
                continue;
            }
            /* One that was pasted keeps the words it came with; only an
            edited one is worth a sentence. */
            if let Some(freed) = out.without_data_binding(&c) {
                data.dropped += u32::from(!earlier.is_empty());
                out = freed;
            }
        }
        if *out.settings.bound != data {
            out.settings.bound = data.into();
        }
        out
    }
}
