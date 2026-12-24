//! Issues #60 / #242 / #285 — the relationships of the links a save writes.
//!
//! A link to an address is `<w:hyperlink r:id>`, and the id is a row of the
//! rels part of the part the link is IN: `word/_rels/document.xml.rels` for
//! the body and its text boxes, `word/_rels/header1.xml.rels`,
//! `word/_rels/footnotes.xml.rels`, … for a story of its own. A paragraph the
//! save replays keeps its markup and with it its ids. One it regenerates
//! writes the link from the model, which holds the address: this module finds
//! those links ([`regenerated_links`], ONE walk for every part) and gives
//! each an id ([`link_ids`]) — its own source id while the row still says the
//! address, else the row that already does, else a new row. A link to a place
//! in the document (`#name`) is a `w:anchor` and needs no row.
//!
//! Issue #894 — the link an object has itself (`Hyperlink::in_drawing`) is no
//! element around its run: its row is named in the bytes of the drawing
//! ([`own_link_row`]), also for a place in the document, a row whose target is
//! `#name`.

use super::{
    EMPTY_RELS_XML, HYPERLINK_REL_TYPE, NewRel, add_relationships, comment_anchors, fam,
    push_escaped_attr, regen_check,
};
use crate::error::DocxError;
use crate::opc::relationships::{Relationship, Relationships, parse_relationships};
use crate::schema::source_markup::attrs_xml;
use engine::{Block, Hyperlink, InlineKind, Paragraph};
use std::borrow::Cow;
use std::collections::HashMap;

/// What [`super::emit_blocks`] looks a link's relationship id up in: by
/// address, and — for a link that keeps its own source id — by
/// [`verified_rid_key`].
pub(super) type LinkIds = HashMap<String, String>;

/// `true` when a paragraph of `blocks` — in a table cell or a text box at any
/// depth too — satisfies `test`.
pub(super) fn any_paragraph<'a>(
    blocks: impl IntoIterator<Item = &'a Block>,
    test: &dyn Fn(&Paragraph) -> bool,
) -> bool {
    blocks.into_iter().any(|b| match b {
        Block::Paragraph(p) => {
            test(p)
                || p.inline_objects.iter().any(|o| {
                    matches!(&o.kind, InlineKind::TextBox { story, .. }
                        if any_paragraph(&story.body, test))
                })
        }
        Block::Table(t) => t
            .rows
            .iter()
            .flat_map(|r| &r.cells)
            .any(|c| any_paragraph(&c.blocks, test)),
    })
}

/// The links of `p` that are elements around its runs: all but those an object
/// has itself.
pub(super) fn link_elements(p: &Paragraph) -> impl Iterator<Item = &Hyperlink> {
    p.hyperlinks.iter().filter(|h| !h.in_drawing)
}

/// Issue #81 — only a relationship-backed (`r:id`) link needs the `r`
/// namespace on the part's root; a `w:anchor` link (a TOC entry) does not.
/// Asked of clean paragraphs too: their replayed markup stands under OUR
/// root element.
pub(super) fn has_link_row(p: &Paragraph) -> bool {
    p.hyperlinks.iter().any(needs_row)
}

/// Whether the source bytes `xml` name a row of the source package's rels
/// (`r:id`, `r:embed`, …).
fn bytes_name_a_row(xml: &[u8]) -> bool {
    xml.windows(3)
        .any(|w| w[0].is_ascii_whitespace() && &w[1..] == b"r:")
}

/// The same of the bytes of `p`: a link, or an element kept as it was read (a
/// subdocument).
pub(super) fn names_a_row(p: &Paragraph) -> bool {
    has_link_row(p)
        || p.source_markup
            .as_deref()
            .is_some_and(|m| m.markers.iter().any(|m| bytes_name_a_row(&m.xml)))
}

/// `true` when this save would write a name nothing declares with the bytes
/// `xml`: they stay out then.
pub(crate) fn lost_row_in(xml: &[u8]) -> bool {
    !super::source_bytes_trusted() && bytes_name_a_row(xml)
}

/// `true` when source bytes that hold these `blocks` name a row nothing
/// declares: the `r:id` of a link is a row of the source package's rels, and
/// a save without that package (a recovery that lost it, a fragment for the
/// clipboard) has none of them. They are written from the model then, each
/// link with a row of its own.
pub(super) fn names_a_lost_row<'a>(blocks: impl IntoIterator<Item = &'a Block>) -> bool {
    !super::source_bytes_trusted() && any_paragraph(blocks, &names_a_row)
}

/// Whether `h` is written as the id of a relationship.
fn needs_row(h: &Hyperlink) -> bool {
    h.in_drawing || !h.target.starts_with('#')
}

/// Issue #894 — the relationship and the address of the link the object at
/// byte `at` of `p` has itself.
pub(super) fn own_link_row<'m>(
    p: &'m Paragraph,
    at: u32,
    ids: &'m LinkIds,
) -> Option<(&'m str, &'m str)> {
    let link = p.object_link(at)?;
    Some((resolve_hyperlink_rid(link, ids)?, &link.target))
}

/// Every link of `blocks` with a relationship that this save may write from
/// the model, in document order, at every table depth and in every text box
/// whose container is rewritten.
///
/// A paragraph is regenerated when it was edited, when it has no (readable)
/// source bytes, when a comment endpoint must be spliced into it (issue #282:
/// the splice diffs against the regenerated paragraph), when a splice of a
/// text box it anchors is refused, when the save has no source package to
/// declare its ids ([`names_a_lost_row`]), and always under the regeneration
/// probe (issue #384). Listing the links of a paragraph that is replayed after
/// all costs nothing: its source ids are still good.
pub(super) fn regenerated_links<'a>(
    blocks: impl IntoIterator<Item = &'a Block>,
    plan: Option<&comment_anchors::CommentPlan>,
) -> Vec<&'a Hyperlink> {
    fn walk<'a>(
        blocks: impl IntoIterator<Item = &'a Block>,
        plan: Option<&comment_anchors::CommentPlan>,
        out: &mut Vec<&'a Hyperlink>,
    ) {
        for b in blocks {
            match b {
                Block::Paragraph(p) => {
                    let replayed = !p.dirty
                        && (super::source_bytes_trusted() || !names_a_row(p))
                        && p.source_xml
                            .as_deref()
                            .is_some_and(|x| std::str::from_utf8(x).is_ok())
                        && !crate::parts::textbox::has_dirty_text_box(p)
                        && !plan.is_some_and(|plan| plan.needs_patch(p))
                        && !regen_check::active();
                    if !replayed {
                        out.extend(p.hyperlinks.iter().filter(|h| needs_row(h)));
                    }
                    for o in &p.inline_objects {
                        let from_model = match &o.kind {
                            InlineKind::TextBox { story, .. } => {
                                super::text_box_rewritten(story) || story.source_xml.is_none()
                            }
                            /* Issue #581 — the texts of a drawing. */
                            _ => o.source_xml.is_none(),
                        };
                        for story in o.stories().filter(|_| from_model) {
                            walk(&story.body, plan, out);
                        }
                    }
                }
                Block::Table(t) => {
                    for cell in t.rows.iter().flat_map(|r| &r.cells) {
                        walk(&cell.blocks, plan, out);
                    }
                }
            }
        }
    }
    let mut out = Vec::new();
    walk(blocks, plan, &mut out);
    out
}

/// Resolve each of `links` to a relationship id of a part whose rels are
/// `existing`: the id map the emitters read, and the rows that are new (their
/// ids from `mint`).
pub(super) fn link_ids(
    links: &[&Hyperlink],
    existing: &Relationships,
    mut mint: impl FnMut() -> String,
) -> (LinkIds, Vec<NewRel<'static>>) {
    let mut map = LinkIds::new();
    let mut rows = Vec::new();
    for h in links {
        if note_verified_source_rid(h, existing, &mut map) || map.contains_key(&h.target) {
            continue;
        }
        let id = match link_row(existing, &h.target) {
            Some(row) => row.id.clone(),
            None => {
                let id = mint();
                rows.push(new_link(id.clone(), h.target.clone()));
                id
            }
        };
        map.insert(h.target.clone(), id);
    }
    (map, rows)
}

/// The rels parts of the story parts (headers, footers, notes) this save
/// adds link rows to: `replaced` had one in the source — rows are only ever
/// added, so every id a replayed paragraph spells stays good — and `new` had
/// none, or is the copy of another part's ([`Self::copy`]).
#[derive(Default)]
pub(super) struct PartRels {
    pub(super) replaced: HashMap<String, Vec<u8>>,
    pub(super) new: Vec<(String, Vec<u8>)>,
}

impl PartRels {
    /// The new part `to` starts as a copy of the package's part `from`: so do
    /// its rels, and every id its markup spells is good.
    pub(super) fn copy(&mut self, from: &str, to: &str, entries: &[(String, Vec<u8>)]) {
        let from = super::hf_part_rels_name(from);
        if let Some((_, rows)) = entries.iter().find(|(n, _)| *n == from) {
            self.new.push((super::hf_part_rels_name(to), rows.clone()));
        }
    }

    /// [`link_ids`] for a story part named `part`, its new rows recorded. The
    /// ids are `ngeL1`, `ngeL2`, … — a prefix Word's `rIdN` never takes.
    pub(super) fn link_ids(
        &mut self,
        part: &str,
        links: &[&Hyperlink],
        entries: &[(String, Vec<u8>)],
    ) -> Result<LinkIds, DocxError> {
        if links.is_empty() {
            return Ok(LinkIds::new());
        }
        let rels_name = super::hf_part_rels_name(part);
        let copied = self.new.iter().position(|(n, _)| *n == rels_name);
        let source = match copied {
            Some(i) => Some(self.new[i].1.as_slice()),
            None => entries
                .iter()
                .find(|(n, _)| *n == rels_name)
                .map(|(_, b)| b.as_slice()),
        };
        let existing = source
            .and_then(|b| parse_relationships(b).ok())
            .unwrap_or_default();
        let mut minted = 0u32;
        let (map, rows) = link_ids(links, &existing, || {
            loop {
                minted += 1;
                let id = format!("ngeL{minted}");
                if existing.by_id(&id).is_none() {
                    return id;
                }
            }
        });
        if !rows.is_empty() {
            let base = source.unwrap_or(EMPTY_RELS_XML.as_bytes());
            let bytes = add_relationships(&rels_name, base, &rows)?.into_owned();
            if let Some(i) = copied {
                self.new[i].1 = bytes;
            } else if source.is_some() {
                self.replaced.insert(rels_name, bytes);
            } else {
                self.new.push((rels_name, bytes));
            }
        }
        Ok(map)
    }
}

/// Issue #60 — the `<Relationship TargetMode="External">` row of a new link;
/// one to a place in the document itself is not external.
fn new_link(id: String, target: String) -> NewRel<'static> {
    NewRel {
        id: id.into(),
        rel_type: fam(HYPERLINK_REL_TYPE).into_owned().into(),
        external: !target.starts_with('#'),
        target: target.into(),
        named: true,
    }
}

/// The hyperlink row of `rels` that already points at `target`, if any (a
/// row of another type — a picture that shares the path — is no link).
fn link_row<'r>(rels: &'r Relationships, target: &str) -> Option<&'r Relationship> {
    rels.items
        .iter()
        .find(|r| r.target == target && r.rel_type.ends_with("/hyperlink"))
}

/// Issue #242 — the lookup key under which [`link_ids`] records a
/// *verified* source `r:id` (the rels part still maps it to the link's
/// target). A NUL prefix can never collide with a target URL key.
fn verified_rid_key(rid: &str) -> String {
    format!("\u{0}{rid}")
}

/// Issue #242 — the `r:id` a regenerated `<w:hyperlink>` carried in the
/// source, if any. Issue #1005: the attributes are kept as the file spells
/// them (`a&amp;b`), a relationship is known by what that says (`a&b`).
fn source_rid(h: &Hyperlink) -> Option<Cow<'_, str>> {
    let spelled = h.attrs.iter().find(|a| a.name == "r:id")?;
    quick_xml::escape::unescape(&spelled.value).ok()
}

/// Issue #242 — record `h`'s source `r:id` in `map` when the rels part
/// still maps that id to the link's target (the link then keeps its own
/// row, even when several rows share one URL). Returns whether it did.
fn note_verified_source_rid(h: &Hyperlink, existing: &Relationships, map: &mut LinkIds) -> bool {
    let Some(rid) = source_rid(h) else {
        return false;
    };
    let verified = existing
        .by_id(&rid)
        .is_some_and(|r| r.target == h.target && r.rel_type.ends_with("/hyperlink"));
    if verified {
        map.insert(verified_rid_key(&rid), h.target.clone());
    }
    verified
}

/// Issue #242 — the relationship id an external link is written with: its
/// own source `r:id` while verified (so links sharing a URL keep their own
/// rows), else the per-target id the pre-pass resolved.
fn resolve_hyperlink_rid<'m>(h: &Hyperlink, ids: &'m LinkIds) -> Option<&'m str> {
    if let Some(rid) = source_rid(h)
        && let Some((key, target)) = ids.get_key_value(&verified_rid_key(&rid))
        && *target == h.target
    {
        return Some(&key[1..]);
    }
    ids.get(&h.target).map(String::as_str)
}

/// Open one `<w:hyperlink>`. Returns `false` (nothing written) for an
/// external link with no resolvable relationship — the runs then emit as
/// plain text rather than a dangling `r:id`.
///
/// Issue #81 — `#name` is an internal bookmark anchor (a TOC entry);
/// everything else resolves to a relationship. Issue #242 — a link read
/// from `.docx` re-emits its source attributes in source order with the
/// `r:id` / `w:anchor` value re-derived from the live target (verbatim
/// when unchanged); an engine-authored link keeps the stock spelling.
pub(super) fn open_hyperlink(h: &Hyperlink, ids: &LinkIds, out: &mut String) -> bool {
    /* Both values spelled as attributes. */
    let anchor = h.target.strip_prefix('#').map(escaped_attr);
    let rid = match anchor {
        Some(_) => None,
        None => match resolve_hyperlink_rid(h, ids) {
            Some(rid) => Some(escaped_attr(rid)),
            None => return false,
        },
    };
    let (anchor, rid) = (anchor.as_deref(), rid.as_deref());
    if h.attrs.is_empty() {
        out.push_str(&match (anchor, rid) {
            (Some(anchor), _) => format!("<w:hyperlink w:anchor=\"{anchor}\" w:history=\"1\">"),
            (None, Some(rid)) => format!("<w:hyperlink r:id=\"{rid}\">"),
            (None, None) => return false,
        });
        return true;
    }
    out.push_str("<w:hyperlink");
    let mut wrote_rid = false;
    let mut wrote_anchor = false;
    for a in &h.attrs {
        let now = match (a.name.as_str(), anchor) {
            /* An internal link has no relationship. */
            ("r:id", _) => match rid {
                Some(rid) => {
                    wrote_rid = true;
                    rid
                }
                None => continue,
            },
            /* External links may carry a location inside the target —
            kept verbatim; an internal link's anchor IS the target. */
            ("w:anchor", Some(anchor)) => {
                wrote_anchor = true;
                anchor
            }
            _ => a.value.as_str(),
        };
        if now == a.value {
            attrs_xml(std::slice::from_ref(a), out);
        } else {
            out.push_str(&format!(" {}=\"{now}\"", a.name));
        }
    }
    if let Some(rid) = rid
        && !wrote_rid
    {
        out.push_str(&format!(" r:id=\"{rid}\""));
    }
    if let Some(anchor) = anchor
        && !wrote_anchor
    {
        out.push_str(&format!(" w:anchor=\"{anchor}\""));
    }
    out.push('>');
    true
}

fn escaped_attr(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    push_escaped_attr(text, &mut out);
    out
}
