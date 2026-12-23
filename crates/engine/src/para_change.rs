//! Issue #382 — a tracked paragraph-property change (`<w:pPrChange>`,
//! ECMA-376 §17.13.5.29): the paragraph's direct properties as they were
//! before a reviewer changed its alignment, indents, spacing, style, …
//!
//! The record lives on the paragraph's DIRECT properties
//! ([`ParaProperties::change`] of `Paragraph::direct_overrides`; the
//! resolved `props` carry it through the cascade like the grab bag). The
//! `<w:pPrChange>` element itself keeps riding the `<w:pPr>` grab bag
//! verbatim (issue #84) — the writer re-emits it, its `w:id` made
//! package-unique by the #295 tokens — exactly like a run's
//! `<w:rPrChange>` (issue #295). The model carries what review needs:
//! `w:author` / `w:date` / `w:id` (a `FormatChange` [`Revision`] whose
//! range is unused) and the recorded properties, read like a live
//! `<w:pPr>` (`pStyle` → `style_id`, `numPr` → `list_item`, the rest
//! folded into `props`, unmodeled children in its grab bag).
//!
//! `revision_entries` lists it ([`crate::RevisionSlot::Props`]); accepting
//! drops the record and the bag element; rejecting restores the recorded
//! style, direct properties and list binding (the paragraph MARK's run
//! properties, which ride the same bag, stay) and re-cascades.
//!
//! Table-level changes (`<w:tblPrChange>`, `<w:trPrChange>`,
//! `<w:tcPrChange>`, `<w:tblGridChange>`) are not modeled: they stay
//! verbatim grab-bag bytes.

use serde::{Deserialize, Serialize};

use crate::{GrabBag, ListItem, ParaProperties, Paragraph, Revision, StyleCascade};

/// Issue #382 — one `<w:pPrChange>` (module docs).
#[derive(Serialize, Deserialize, Debug, Clone, PartialEq)]
pub struct ParaPropsChange {
    /// `w:author` / `w:date` / `w:id` of the change, as a `FormatChange`
    /// revision (`start` / `end` unused).
    pub revision: Revision,
    /// The recorded `<w:pStyle>`.
    #[serde(default)]
    pub style_id: Option<String>,
    /// The recorded direct properties (its own [`ParaProperties::change`]
    /// is never read: a recorded `<w:pPr>` holds no change record).
    #[serde(default)]
    pub props: ParaProperties,
    /// The recorded list binding (`<w:numPr>`, or the recorded style's).
    #[serde(default)]
    pub list_item: Option<ListItem>,
}

thread_local! {
    /// Issue #378 — set while the recorded properties of a change are
    /// being decoded: a change nested inside them is skipped, never
    /// decoded.
    static DECODING_RECORDED_PROPS: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

/// Issue #378 — `#[serde(deserialize_with)]` for [`ParaProperties::change`]:
/// a recorded `<w:pPr>` holds no change record (the reader reads none —
/// `format_docx::parts::format_change` — and no command makes one), so a
/// change nested inside a change's recorded properties can only come from
/// a corrupt or hostile snapshot. It is skipped as an untyped value
/// (`IgnoredAny`, a few hundred bytes of stack per container, bounded by
/// `snapshot::MAX_PAYLOAD_DEPTH`) and decodes as `None`: the type's own
/// recursion (`ParaProperties` → change → recorded `ParaProperties` → …)
/// never reaches a second typed level, so neither the decoder nor the
/// `Clone` / `Drop` / serde glue after it walks a chain.
pub(crate) fn de_change<'de, D>(deserializer: D) -> Result<Option<Box<ParaPropsChange>>, D::Error>
where
    D: serde::Deserializer<'de>,
{
    if DECODING_RECORDED_PROPS.get() {
        serde::de::IgnoredAny::deserialize(deserializer)?;
        return Ok(None);
    }
    /* Cleared however the inner decode ends (an error unwinds through
    here as a returned `Err`, a panic through the guard's drop). */
    struct Reset;
    impl Drop for Reset {
        fn drop(&mut self) {
            DECODING_RECORDED_PROPS.set(false);
        }
    }
    DECODING_RECORDED_PROPS.set(true);
    let _reset = Reset;
    Option::<Box<ParaPropsChange>>::deserialize(deserializer)
}

impl Paragraph {
    /// Issue #382 — the paragraph's tracked property change, if any.
    pub fn props_change(&self) -> Option<&ParaPropsChange> {
        self.direct_overrides.change.as_deref()
    }
}

/// `true` for the grab-bag fragment of a `<w:pPrChange>` element.
fn is_change_fragment(f: &[u8]) -> bool {
    f.trim_ascii_start().starts_with(b"<w:pPrChange")
}

/// `true` for the paragraph MARK's `<w:rPr>` fragment (issue #369: it
/// rides the pPr bag whole).
fn is_mark_rpr_fragment(f: &[u8]) -> bool {
    let f = f.trim_ascii_start();
    f.starts_with(b"<w:rPr") && matches!(f.get(6), Some(b'>' | b'/' | b' '))
}

fn without_change_fragment(bag: &mut Option<Box<GrabBag>>) {
    if let Some(b) = bag.as_deref_mut() {
        b.fragments.retain(|f| !is_change_fragment(f));
        if b.fragments.is_empty() {
            *bag = None;
        }
    }
}

/// Accept the paragraph's property change: the record and its bag
/// element go, the current properties stay.
pub(crate) fn accept(para: &mut Paragraph) {
    para.direct_overrides.change = None;
    para.props.change = None;
    without_change_fragment(&mut para.direct_overrides.grab_bag);
    without_change_fragment(&mut para.props.grab_bag);
    para.dirty = true;
}

/// Reject the paragraph's property change: the recorded style, direct
/// properties (their unmodeled children included) and list binding come
/// back, the mark's run properties stay, and `props` re-cascades.
pub(crate) fn reject(para: &mut Paragraph, cascade: &StyleCascade<'_>, defaults: &ParaProperties) {
    let Some(change) = para.direct_overrides.change.take() else {
        return;
    };
    let ParaPropsChange {
        style_id,
        props: mut direct,
        list_item,
        ..
    } = *change;
    direct.change = None;
    let mark: Vec<Vec<u8>> = GrabBag::fragments_of(&para.direct_overrides.grab_bag)
        .iter()
        .filter(|f| is_mark_rpr_fragment(f))
        .cloned()
        .collect();
    let mut fragments: Vec<Vec<u8>> = GrabBag::fragments_of(&direct.grab_bag)
        .iter()
        .filter(|f| !is_change_fragment(f) && !is_mark_rpr_fragment(f))
        .cloned()
        .collect();
    fragments.extend(mark);
    direct.grab_bag = (!fragments.is_empty()).then(|| Box::new(GrabBag { fragments }));
    para.direct_overrides = direct;
    para.style_id = style_id;
    para.list_item = list_item;
    cascade.recompute(para, defaults);
    para.dirty = true;
}
