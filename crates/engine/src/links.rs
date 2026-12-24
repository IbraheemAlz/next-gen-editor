//! Issues #846 / #149 — finding, making, changing and removing links.
//!
//! A link is a byte range of a paragraph with an address: a URL, or `#name`
//! for a bookmark of the document. A `.docx` spells one as `<w:hyperlink>`
//! ([`Hyperlink`]) or as a `HYPERLINK` field; [`ParagraphLink`] is either.
//!
//! **What an edit is about** is decided here, once, for the dialog that shows
//! it and the command that performs it ([`DocumentTree::link_scope`]): the
//! whole link the caret touches or the selection lies in, else the selected
//! text, else a new link at the caret. White space at the ends of a selection
//! stays out of it — a double-click selects the space after the word, and a
//! link is not underlined past its last letter.
//!
//! **An edit keeps what it does not change.** New display text replaces only
//! the words that differ, so the formatting of the rest stays and a save
//! respells only them. A new address keeps the tooltip and drops
//! what belonged to the old target.
//!
//! **A cross-reference leads somewhere too** (issue #1035), but it is no link
//! to edit: its text and its target are the field's. [`Paragraph::links`] does
//! not name it, so no command here touches it; whoever follows, shows or
//! exports links asks [`Paragraph::followed_links`].
//!
//! **A picture, a shape or a chart can have a link of its own** (issue #894),
//! written inside its drawing ([`Hyperlink::in_drawing`]). It is a link like
//! any other, over exactly the object: shown, followed and exported, and an
//! edit changes that element. Every link made here stands around the run
//! instead. An object in a link has one address, the surrounding link's: its
//! own is not named then, and whoever makes, changes or removes the
//! surrounding one takes the object's own away.
//!
//! **A caret is never at the link of a floating object**: it stands beside the
//! object's place in the text, which nobody sees. Only the selected object
//! leads to that link.
//!
//! **Review mode** has no mark for "this became a link" (ECMA-376 tracks
//! runs, paragraph marks and rows). As in Word the change is a replacement:
//! the old text, still in its old link or in none, is marked deleted and the
//! new run stands beside it as an insertion, so Reject brings the original
//! back exactly. A picture, a note reference or a field cannot be repeated
//! that way; a link over one is changed in place and its look is recorded as a
//! formatting change.

use std::borrow::Cow;

use crate::fields::FieldInstruction;
use crate::link_style::{LinkLook, link_look_of};
use crate::outline::is_hidden_bookmark;
use crate::toc::{entry_text, entry_text_at, is_toc_bookmark};
use crate::tracked::{subtract, union};
use crate::{
    BlockPath, Bookmark, BookmarkRange, DocumentTree, Field, Hyperlink, InlineKind, InlineObject,
    LogicalPos, Paragraph, RangeTarget, ReviewStamp, RevisionKind, SourceAttr, SpanStyle, StoryRef,
    TextEdit, TypingFormat, html, mutate_paragraph_in_top, tracked_format, xml_unescape,
};

/// The anchor Word writes for "Top of the document": no bookmark has this
/// name.
pub const TOP_OF_DOCUMENT: &str = "_top";

/// The bytes of an inline object's sentinel (`U+FFFC`).
const SENTINEL_LEN: u32 = '\u{FFFC}'.len_utf8() as u32;

/// The URL following `address` opens, when it is one an editor may open: an
/// absolute address with a scheme of [`html::safe_link_target`]'s list. A
/// relative address has no base here — against the page it would name a path
/// of the site that hosts the editor — and `javascript:`, `file:`, `data:`, …
/// are never opened.
pub fn openable_url(address: &str) -> Option<&str> {
    let url = html::safe_link_target(address)?;
    let stop = url.find([':', '/', '?', '#'])?;
    (url.as_bytes()[stop] == b':').then_some(url)
}

impl Hyperlink {
    /// A new link to `address` (a URL or `#name`), to be placed by the caller.
    fn to(address: &str) -> Self {
        Hyperlink {
            target: address.to_owned(),
            /* Word's `w:history`: following it counts as a visit. */
            attrs: vec![SourceAttr {
                name: "w:history".into(),
                value: "1".into(),
                ..Default::default()
            }],
            ..Default::default()
        }
    }

    /// [`Self::to`] with the text Word shows over the link (its ScreenTip).
    pub(crate) fn with_tip(address: &str, tip: Option<&str>) -> Self {
        let mut link = Self::to(address);
        if let Some(tip) = tip {
            let mut value = String::new();
            html::escape_attr_into(tip, &mut value);
            link.attrs.push(SourceAttr {
                name: "w:tooltip".into(),
                value,
                ..Default::default()
            });
        }
        link
    }

    /// The value of source attribute `name`, unescaped.
    fn attr(&self, name: &str) -> Option<String> {
        self.attrs
            .iter()
            .find(|a| a.name == name)
            .map(|a| xml_unescape(&a.value))
            .filter(|v| !v.is_empty())
    }

    /// The full address: `#name`, or the URL with the part of the target
    /// document it points at — Word stores the fragment of
    /// `https://example.com/page#part` in `w:anchor`, beside the relationship
    /// that holds the rest.
    pub fn address(&self) -> Cow<'_, str> {
        if self.target.contains('#') {
            return Cow::Borrowed(&self.target);
        }
        match self.attr("w:anchor") {
            Some(part) => Cow::Owned(format!("{}#{part}", self.target)),
            None => Cow::Borrowed(&self.target),
        }
    }
}

/// How the file spells a [`ParagraphLink`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum LinkSource {
    /// Index into [`Paragraph::hyperlinks`].
    Element(usize),
    /// The same, of an object's own link ([`Hyperlink::in_drawing`]).
    Drawing(usize),
    /// A `HYPERLINK` field.
    Field,
    /// A cross-reference ([`Paragraph::followed_links`]).
    Reference,
}

/// One link of a paragraph.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ParagraphLink {
    pub start: u32,
    pub end: u32,
    /// The full address as the document has it: a URL, or `#name` for a
    /// bookmark of the document. Untrusted — see [`openable_url`].
    pub address: String,
    /// Word's ScreenTip.
    pub tooltip: Option<String>,
    source: LinkSource,
}

impl ParagraphLink {
    /// Whether it is a cross-reference, which only its field changes.
    pub fn is_reference(&self) -> bool {
        self.source == LinkSource::Reference
    }

    /// Whether it is the link of an object itself: no text wears its look.
    pub(crate) fn is_drawing(&self) -> bool {
        matches!(self.source, LinkSource::Drawing(_))
    }

    /// This link of `para` as an edit leaves it: with `address` when it is
    /// given, everything else kept. A field becomes a `<w:hyperlink>`, which
    /// is what Word itself saves for one.
    fn edited(&self, para: &Paragraph, address: Option<&str>) -> Hyperlink {
        let mut link = match self.source {
            LinkSource::Element(i) | LinkSource::Drawing(i) => para.hyperlinks[i].clone(),
            LinkSource::Field | LinkSource::Reference => {
                Hyperlink::with_tip(&self.address, self.tooltip.as_deref())
            }
        };
        if let Some(address) = address {
            link.target = address.to_owned();
            link.attrs
                .retain(|a| a.name != "w:anchor" && a.name != "w:docLocation");
        }
        link
    }
}

/// The address and tooltip of a `HYPERLINK` field (ECMA-376 §17.16.5.25):
/// `HYPERLINK "https://…" \o "tip"`, a bookmark in `\l`.
fn field_link(field: &Field) -> Option<(String, Option<String>)> {
    if !field.is_local() || field.keyword() != "HYPERLINK" {
        return None;
    }
    code_link(&field.instruction)
}

/// Issue #1035 — where a cross-reference leads: with `\h` a `REF`, `PAGEREF`
/// or `NOTEREF` is a link to its bookmark (ECMA-376 §17.16.5).
fn field_reference(field: &Field) -> Option<String> {
    let code = field.is_local().then(|| field.instruction_parsed())?;
    if !matches!(code.keyword.as_str(), "REF" | "PAGEREF" | "NOTEREF") {
        return None;
    }
    let name = code.args.first().filter(|_| code.has_switch("h"))?;
    Some(format!("#{name}"))
}

/// Issue #968 — whether the field `code` is a link that may be followed: to
/// an address [`openable_url`] admits, or to a place in the document.
pub fn is_safe_link_code(code: &str) -> bool {
    let keyword = code.split_ascii_whitespace().next().unwrap_or_default();
    keyword.eq_ignore_ascii_case("HYPERLINK")
        && code_link(code).is_some_and(|(address, _)| {
            address.starts_with('#') || openable_url(&address).is_some()
        })
}

fn code_link(code: &str) -> Option<(String, Option<String>)> {
    let code = FieldInstruction::parse(code);
    let file = code.args.first().map_or("", String::as_str);
    let address = match (file, code.switch_arg("l").unwrap_or_default()) {
        ("", "") => return None,
        (file, "") => file.to_owned(),
        (file, place) => format!("{file}#{place}"),
    };
    Some((address, code.switch_arg("o").map(str::to_owned)))
}

impl Field {
    /// The link a `HYPERLINK` field with an address is, over the field's
    /// result: what Word saves for one, and what the `.doc` importer reads
    /// (a `.doc` has no other spelling of a link).
    pub fn as_hyperlink(&self) -> Option<Hyperlink> {
        let (address, tooltip) = field_link(self)?;
        Some(Hyperlink {
            start: self.start,
            end: self.end,
            ..Hyperlink::with_tip(&address, tooltip.as_deref())
        })
    }
}

impl Paragraph {
    /// The object whose sentinel is at byte `at`.
    fn object_at(&self, at: u32) -> Option<&InlineObject> {
        let i = self.inline_objects.binary_search_by_key(&at, |o| o.at);
        i.ok().map(|i| &self.inline_objects[i])
    }

    /// Issue #894 — the link of the object at byte `at` itself.
    pub fn object_link(&self, at: u32) -> Option<&Hyperlink> {
        self.hyperlinks
            .iter()
            .find(|h| h.start == at && self.is_object_link(h))
    }

    /// Whether `h` lies in the drawing of the one object it covers.
    fn is_object_link(&self, h: &Hyperlink) -> bool {
        h.in_drawing
            && h.end == h.start.saturating_add(SENTINEL_LEN)
            && self
                .object_at(h.start)
                .is_some_and(|o| matches!(o.kind, InlineKind::Image { .. }))
    }

    /// Every link of the paragraph, in text order.
    pub fn links(&self) -> Vec<ParagraphLink> {
        let elements = self
            .hyperlinks
            .iter()
            .enumerate()
            .filter(|(_, h)| !h.in_drawing || self.is_object_link(h))
            .map(|(i, h)| ParagraphLink {
                start: h.start,
                end: h.end,
                address: h.address().into_owned(),
                tooltip: h.attr("w:tooltip").or_else(|| h.attr("tooltip")),
                source: if h.in_drawing {
                    LinkSource::Drawing(i)
                } else {
                    LinkSource::Element(i)
                },
            });
        let fields = self.fields.iter().filter_map(|f| {
            let (address, tooltip) = field_link(f)?;
            Some(ParagraphLink {
                start: f.start,
                end: f.end,
                address,
                tooltip,
                source: LinkSource::Field,
            })
        });
        let mut out: Vec<ParagraphLink> = elements.chain(fields).collect();
        out.retain(|l| l.start < l.end);
        crate::sort::by_key(&mut out, |l| (l.start, l.is_drawing(), l.end));
        /* An object in a link leads where the link does. */
        let mut reached = 0;
        out.retain(|l| {
            if l.is_drawing() {
                return reached <= l.start;
            }
            reached = reached.max(l.end);
            true
        });
        out
    }

    /// The link a caret at byte `offset` is in or at the edge of; between two
    /// links, the one that starts there.
    pub fn link_touching(&self, offset: u32) -> Option<ParagraphLink> {
        self.touched(self.links(), offset)
    }

    /// The one of `links` a caret at byte `offset` is in or at the edge of;
    /// between two, the one that starts there. A link over nothing but objects
    /// that float is at no place of the text.
    fn touched(&self, mut links: Vec<ParagraphLink>, offset: u32) -> Option<ParagraphLink> {
        links.retain(|l| l.start <= offset && offset <= l.end && !self.is_beside_text(l));
        let i = links.iter().position(|l| offset < l.end).unwrap_or(0);
        (i < links.len()).then(|| links.swap_remove(i))
    }

    /// Whether `link` covers nothing but floating objects.
    fn is_beside_text(&self, link: &ParagraphLink) -> bool {
        (link.start..link.end)
            .step_by(SENTINEL_LEN as usize)
            .all(|at| self.object_at(at).is_some_and(|o| o.anchor.is_some()))
    }

    /// Issue #1035 — everything in the paragraph that leads somewhere, in text
    /// order: its links, and the cross-references that share no text with one
    /// (the page number in an entry of a table of contents is part of the
    /// entry's link) or with each other.
    pub fn followed_links(&self) -> Vec<ParagraphLink> {
        let mut all = self.links();
        all.extend(
            self.fields
                .iter()
                .filter(|f| f.start < f.end)
                .filter_map(|f| {
                    Some(ParagraphLink {
                        start: f.start,
                        end: f.end,
                        address: field_reference(f)?,
                        tooltip: None,
                        source: LinkSource::Reference,
                    })
                }),
        );
        crate::sort::by_key(&mut all, |l| (l.start, std::cmp::Reverse(l.end)));
        let mut out: Vec<ParagraphLink> = Vec::with_capacity(all.len());
        let mut reached = 0;
        for link in all {
            if link.start < reached {
                if link.is_reference() {
                    continue;
                }
                if out.last().is_some_and(ParagraphLink::is_reference) {
                    out.pop();
                }
            }
            reached = reached.max(link.end);
            out.push(link);
        }
        out
    }

    /// [`Self::link_touching`], else the cross-reference there.
    pub fn followed_touching(&self, offset: u32) -> Option<ParagraphLink> {
        let link = self.link_touching(offset);
        link.or_else(|| self.touched(self.followed_links(), offset))
    }

    /// The parts of `[lo, hi)` that are not tracked as deleted (or moved
    /// away).
    pub(crate) fn live_ranges(&self, lo: u32, hi: u32) -> Vec<(u32, u32)> {
        let dead = union(
            self.revisions
                .iter()
                .filter(|r| matches!(r.kind, RevisionKind::Delete | RevisionKind::MoveFrom))
                .map(|r| (self.snap_offset(r.start), self.snap_offset(r.end))),
        );
        subtract(&[(lo, hi)], &dead)
    }

    /// `[lo, hi)` as display text a person can edit: without tracked
    /// deletions, `None` when the range holds an object or a field that is
    /// not itself a link.
    fn display_text(&self, lo: u32, hi: u32) -> Option<String> {
        let objects = self.inline_objects.iter().any(|o| lo <= o.at && o.at < hi);
        let fields = self
            .fields
            .iter()
            .any(|f| f.start < hi && lo < f.end && field_link(f).is_none());
        (!objects && !fields).then(|| {
            let live = self.live_ranges(lo, hi);
            live.iter().map(|&(a, b)| self.bytes(a, b)).collect()
        })
    }

    fn bytes(&self, lo: u32, hi: u32) -> &str {
        self.text.get(lo as usize..hi as usize).unwrap_or_default()
    }

    /// `[lo, hi)` without white space at its ends; all of it when it is
    /// nothing else.
    fn without_edge_space(&self, lo: u32, hi: u32) -> (u32, u32) {
        let text = self.bytes(lo, hi);
        if text.trim().is_empty() {
            return (lo, hi);
        }
        let front = text.len() - text.trim_start().len();
        let back = text.len() - text.trim_end().len();
        (lo + front as u32, hi - back as u32)
    }

    /// No link covers any of `[lo, hi)` any more: one inside it goes, one
    /// reaching in keeps its part outside.
    fn cut_links(&mut self, lo: u32, hi: u32) {
        let meets = |start: u32, end: u32| start < hi && lo < end;
        let mut kept = Vec::new();
        for cut in self.links().iter().filter(|l| meets(l.start, l.end)) {
            for (start, end) in [(cut.start, cut.end.min(lo)), (cut.start.max(hi), cut.end)] {
                if start < end {
                    kept.push(Hyperlink {
                        start,
                        end,
                        ..cut.edited(self, None)
                    });
                }
            }
        }
        self.fields
            .retain(|f| !meets(f.start, f.end) || field_link(f).is_none());
        self.hyperlinks.retain(|h| !meets(h.start, h.end));
        self.hyperlinks.extend(kept);
        crate::sort::by_key(&mut self.hyperlinks, |h| h.start);
    }

    /// The text of `[lo, hi)` restyled by `f`; a picture's and a text box's
    /// own run is no text.
    fn restyle_text(&self, lo: u32, hi: u32, f: impl Fn(SpanStyle) -> SpanStyle) -> Paragraph {
        let mut objects: Vec<u32> = self
            .inline_objects
            .iter()
            .filter(|o| {
                matches!(
                    o.kind,
                    InlineKind::Image { .. } | InlineKind::TextBox { .. }
                )
            })
            .map(|o| o.at)
            .filter(|&at| lo <= at && at < hi)
            .collect();
        objects.sort_unstable();
        let mut out = self.clone();
        let mut from = lo;
        for at in objects {
            out = out.restyle_with(from, at, &f);
            from = at + SENTINEL_LEN;
        }
        out.restyle_with(from, hi, &f)
    }
}

/// What a link command acts on ([`DocumentTree::link_scope`]).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum LinkScope {
    /// The link the caret touches or the selection lies in: all of it.
    Link {
        path: BlockPath,
        link: ParagraphLink,
    },
    /// `[lo, hi)` of one paragraph; `lo == hi` is the caret.
    Text { path: BlockPath, lo: u32, hi: u32 },
    /// A selection over several paragraphs or cells, each with its own part.
    Many(Vec<RangeTarget>),
}

/// The change [`DocumentTree::try_set_link`] makes.
#[derive(Debug, Clone, Copy, Default)]
pub struct LinkEdit<'a> {
    /// The new address (a URL or `#name`); `None` keeps the edited link's.
    pub address: Option<&'a str>,
    /// The new display text; `None` or empty keeps the text there is (a new
    /// link at the caret then shows its address).
    pub text: Option<&'a str>,
    /// Sticky formatting armed at the caret: a new link at the caret takes it
    /// like typed text does.
    pub typing: Option<&'a TypingFormat>,
}

/// What happens to the formatting of the text whose link changes.
#[derive(Clone, Copy)]
enum LookChange<'a> {
    Keep,
    /// The link look goes on.
    PutOn(&'a LinkLook),
    /// A link already followed points somewhere new: it looks unvisited.
    Unvisit(&'a LinkLook),
    /// The text is no link any more.
    TakeOff,
}

/// One rewritten link: where, what it becomes, how it looks.
struct Rewrite<'a> {
    path: &'a BlockPath,
    lo: u32,
    hi: u32,
    link: Option<Hyperlink>,
    text: Option<&'a str>,
    look: LookChange<'a>,
}

impl DocumentTree {
    /// What a link command with the caret at `caret`, or (`None`) over the
    /// selected `targets`, acts on. `None`: there is no text to link.
    pub fn link_scope(
        &self,
        caret: Option<&LogicalPos>,
        targets: &[RangeTarget],
    ) -> Option<LinkScope> {
        if let Some(at) = caret {
            let para = self.paragraph_at_path(&at.path)?;
            let offset = para.snap_offset(at.offset);
            let path = at.path.clone();
            return Some(match para.link_touching(offset) {
                Some(link) => LinkScope::Link { path, link },
                None => LinkScope::Text {
                    path,
                    lo: offset,
                    hi: offset,
                },
            });
        }
        let mut covered: Vec<RangeTarget> = targets
            .iter()
            .filter_map(|t| {
                let para = self.paragraph_at_path(&t.path)?;
                let (lo, hi) = para.without_edge_space(para.snap_offset(t.lo), t.hi);
                let hi = para.snap_offset(hi);
                (lo < hi && !para.live_ranges(lo, hi).is_empty()).then(|| RangeTarget {
                    lo,
                    hi,
                    ..t.clone()
                })
            })
            .collect();
        if covered.len() > 1 {
            /* A paragraph of nothing but white space between two selected
            ones gets no link of its own. */
            covered.retain(|t| {
                self.paragraph_at_path(&t.path)
                    .is_some_and(|p| !p.bytes(t.lo, t.hi).trim().is_empty())
            });
        }
        if covered.len() > 1 {
            return Some(LinkScope::Many(covered));
        }
        let RangeTarget { path, lo, hi, .. } = covered.pop()?;
        let around = self
            .paragraph_at_path(&path)?
            .links()
            .into_iter()
            .find(|l| l.start <= lo && hi <= l.end);
        Some(match around {
            Some(link) => LinkScope::Link { path, link },
            None => LinkScope::Text { path, lo, hi },
        })
    }

    /// The display text of `scope` (empty at a caret); `None` when it cannot
    /// be edited as one line of text: several paragraphs, a picture, a field,
    /// hidden text.
    pub fn link_text(&self, scope: &LinkScope) -> Option<String> {
        match scope {
            LinkScope::Link { path, link } => self.display_text(path, link.start, link.end),
            LinkScope::Text { path, lo, hi } => self.display_text(path, *lo, *hi),
            LinkScope::Many(_) => None,
        }
    }

    /// [`Paragraph::display_text`]; `None` also when some of the range is
    /// hidden (issue #857): a dialog would show words the page does not, and a
    /// new text would take them away unseen.
    fn display_text(&self, path: &BlockPath, lo: u32, hi: u32) -> Option<String> {
        let para = self.paragraph_at_path(path)?;
        if lo < hi && self.hides_some_of(path, para, lo, hi) {
            return None;
        }
        para.display_text(lo, hi)
    }

    /// Whether some of `[lo, hi)` of the paragraph `para` at `path` is hidden.
    pub(crate) fn hides_some_of(
        &self,
        path: &BlockPath,
        para: &Paragraph,
        lo: u32,
        hi: u32,
    ) -> bool {
        let seen = self.hidden_text().visible_at(self, path, para);
        seen.hidden().iter().any(|&(a, b)| a < hi && lo < b)
    }

    /// Make or change the link of `scope`. Returns the tree and the caret at
    /// the link's end; `None` when nothing would change (or a new link has no
    /// address). With `review` the change is recorded (module docs).
    pub fn try_set_link(
        &self,
        scope: &LinkScope,
        edit: LinkEdit<'_>,
        review: Option<ReviewStamp<'_>>,
    ) -> Option<(Self, LogicalPos)> {
        let shown = self.link_text(scope);
        let text = edit
            .text
            .filter(|t| !t.is_empty() && shown.as_deref().is_some_and(|s| s != *t));
        match scope {
            LinkScope::Link { path, link } => {
                let address = edit.address.filter(|a| *a != link.address);
                if text.is_none() && address.is_none() {
                    return None;
                }
                let para = self.paragraph_at_path(path)?;
                let visited = address.is_some()
                    && para.spans.iter().any(|s| {
                        s.start < link.end
                            && link.start < s.end
                            && link_look_of(&s.style, &self.char_styles).is_some_and(|l| l.followed)
                    });
                let (doc, look) = if visited {
                    self.with_link_look()
                } else {
                    (self.clone(), LinkLook::default())
                };
                let (doc, end) = doc.rewrite_link(
                    Rewrite {
                        path,
                        lo: link.start,
                        hi: link.end,
                        link: Some(link.edited(para, address)),
                        text,
                        look: if visited {
                            LookChange::Unvisit(&look)
                        } else {
                            LookChange::Keep
                        },
                    },
                    review,
                )?;
                Some((doc, LogicalPos::new(path.clone(), end)))
            }
            LinkScope::Text { path, lo, hi } if lo == hi => {
                let address = edit.address?;
                self.insert_link_at(path, *lo, address, text.unwrap_or(address), edit, review)
            }
            LinkScope::Text { path, lo, hi } => {
                self.link_ranges(&[(path, *lo, *hi)], edit.address?, text, review)
            }
            LinkScope::Many(targets) => {
                let ranges: Vec<_> = targets.iter().map(|t| (&t.path, t.lo, t.hi)).collect();
                self.link_ranges(&ranges, edit.address?, None, review)
            }
        }
    }

    /// A new link at the caret showing `text`.
    fn insert_link_at(
        &self,
        path: &BlockPath,
        at: u32,
        address: &str,
        text: &str,
        edit: LinkEdit<'_>,
        review: Option<ReviewStamp<'_>>,
    ) -> Option<(Self, LogicalPos)> {
        let (doc, look) = self.with_link_look();
        let pos = LogicalPos::new(path.clone(), at);
        let mut doc = match review {
            Some(r) => doc.tracked_insert_text(pos, text, r.author.to_owned(), r.date.to_owned()),
            None => doc.insert_text(pos, text),
        };
        let end = at + text.len() as u32;
        /* Issue #857: the text beside the caret may be hidden, and the new
        text took its formatting from there. The link shows. */
        let hidden = doc
            .paragraph_at_path(path)
            .is_some_and(|p| doc.hides_some_of(path, p, at, end));
        if hidden {
            let before = self.paragraph_at_path(path)?;
            let layer = self.table_layer_at(path);
            let rules = self.hidden_text().in_table_cell(layer.as_ref());
            let style = rules.typing_style(before, at, &self.char_styles);
            doc.edit_paragraph(path, |p| *p = p.set_style(at, end, style));
        }
        if let Some(typing) = edit.typing {
            doc = doc.with_typing_format(&LogicalPos::new(path.clone(), at), end, typing);
        }
        /* New text: the insertion itself is what review mode records. */
        doc.relink(
            path,
            (at, end),
            Some(Hyperlink::to(address)),
            LookChange::PutOn(&look),
            None,
        );
        Some((doc, LogicalPos::new(path.clone(), end)))
    }

    /// One link to `address` over each range; the caret at the last one's end.
    fn link_ranges(
        &self,
        ranges: &[(&BlockPath, u32, u32)],
        address: &str,
        text: Option<&str>,
        review: Option<ReviewStamp<'_>>,
    ) -> Option<(Self, LogicalPos)> {
        let (mut doc, look) = self.with_link_look();
        let mut caret = None;
        for &(path, lo, hi) in ranges {
            let (next, end) = doc.rewrite_link(
                Rewrite {
                    path,
                    lo,
                    hi,
                    link: Some(Hyperlink::to(address)),
                    text,
                    look: LookChange::PutOn(&look),
                },
                review,
            )?;
            doc = next;
            caret = Some(LogicalPos::new(path.clone(), end));
        }
        Some((doc, caret?))
    }

    /// Remove every link `scope` touches, each as a whole; the text stays and
    /// stops looking like a link. `None` when there is none. The position is
    /// where the caret goes in review mode, where the text is a new run;
    /// otherwise no text moved and the selection stands.
    pub fn try_remove_links(
        &self,
        scope: &LinkScope,
        review: Option<ReviewStamp<'_>>,
    ) -> Option<(Self, Option<LogicalPos>)> {
        let in_range = |path: &BlockPath, lo: u32, hi: u32| {
            let links = self.paragraph_at_path(path).map(Paragraph::links);
            let links = links.unwrap_or_default().into_iter();
            let touched = links.filter(move |l| l.start < hi && lo < l.end);
            touched
                .map(|l| (path.clone(), l))
                .collect::<Vec<(BlockPath, ParagraphLink)>>()
        };
        let links = match scope {
            LinkScope::Link { path, link } => vec![(path.clone(), link.clone())],
            LinkScope::Text { path, lo, hi } => in_range(path, *lo, *hi),
            LinkScope::Many(targets) => targets
                .iter()
                .flat_map(|t| in_range(&t.path, t.lo, t.hi))
                .collect(),
        };
        let mut doc = self.clone();
        let mut caret: Option<LogicalPos> = None;
        /* Back to front: a rewritten link moves only what is behind it. */
        for (path, link) in links.iter().rev() {
            let len = |doc: &Self| doc.paragraph_at_path(path).map_or(0, |p| p.text.len());
            let before = len(&doc);
            let (next, end) = doc.rewrite_link(
                Rewrite {
                    path,
                    lo: link.start,
                    hi: link.end,
                    link: None,
                    text: None,
                    look: LookChange::TakeOff,
                },
                review,
            )?;
            let after = len(&next);
            doc = next;
            match &mut caret {
                Some(at) if at.path == *path => {
                    at.offset = (at.offset as usize + after - before) as u32;
                }
                Some(_) => {}
                None => caret = Some(LogicalPos::new(path.clone(), end)),
            }
        }
        caret.map(|at| (doc, review.is_some().then_some(at)))
    }

    /// Carry out one [`Rewrite`]; returns the tree and the end of the
    /// rewritten text.
    fn rewrite_link(&self, r: Rewrite<'_>, review: Option<ReviewStamp<'_>>) -> Option<(Self, u32)> {
        let para = self.paragraph_at_path(r.path)?;
        if let Some(stamp) = review
            && para.display_text(r.lo, r.hi).is_some()
        {
            return Some(self.replace_link_tracked(para, &r, stamp));
        }
        let (mut doc, hi) = match r.text {
            Some(text) => self.replace_live_text(r.path, r.lo, r.hi, text)?,
            None => (self.clone(), r.hi),
        };
        /* The formatting of the link's text is judged against the paragraph
        as it was: what stands beside the link, and which text was in it. */
        doc.relink(r.path, (r.lo, hi), r.link, r.look, review);
        Some((doc, hi))
    }

    /// Review mode (module docs): the live text of the range is marked
    /// deleted where it stands, and a copy of it — or the new text — follows
    /// as an insertion, with the new link and look.
    fn replace_link_tracked(
        &self,
        para: &Paragraph,
        r: &Rewrite<'_>,
        stamp: ReviewStamp<'_>,
    ) -> (Self, u32) {
        let mut runs: Vec<(String, SpanStyle)> = Vec::new();
        for (a, b) in para.live_ranges(r.lo, r.hi) {
            let mut cuts = vec![a, b];
            cuts.extend(para.spans.iter().flat_map(|s| [s.start, s.end]));
            cuts.retain(|c| a <= *c && *c <= b);
            cuts.sort_unstable();
            cuts.dedup();
            runs.extend(cuts.windows(2).map(|w| {
                let style = para.style_at(w[0]).for_typing();
                (para.bytes(w[0], w[1]).to_owned(), style)
            }));
        }
        if let Some(text) = r.text {
            let style = runs.first().map(|(_, s)| s.clone()).unwrap_or_default();
            runs = vec![(text.to_owned(), style)];
        }
        let mut doc = self.clone();
        /* The reviewer's own pending text in the range goes outright. */
        let edits = doc.tracked_delete_text(r.path, r.lo, r.hi, stamp.author, stamp.date);
        let gone: u32 = edits.iter().map(|e: &TextEdit| e.removed).sum();
        let start = r.hi - gone;
        let mut at = start;
        for (text, style) in runs {
            let style = self.changed_look(para, (r.lo, r.hi), r.look, style);
            let pos = LogicalPos::new(r.path.clone(), at);
            doc =
                doc.tracked_insert_text(pos, &text, stamp.author.to_owned(), stamp.date.to_owned());
            let end = at + text.len() as u32;
            doc.edit_paragraph(r.path, |p| *p = p.set_style(at, end, style));
            at = end;
        }
        doc.relink(r.path, (start, at), r.link.clone(), LookChange::Keep, None);
        (doc, at)
    }

    /// `[lo, hi)` of the paragraph at `path` becomes one link (`None`: no
    /// link), its look changed in place — recorded as a formatting change
    /// with `review`.
    fn relink(
        &mut self,
        path: &BlockPath,
        (lo, hi): (u32, u32),
        link: Option<Hyperlink>,
        look: LookChange<'_>,
        review: Option<ReviewStamp<'_>>,
    ) {
        let mut blocks = self.blocks.clone();
        let cascade = self.style_cascade();
        let _ = mutate_paragraph_in_top(&mut blocks, path, |p| {
            let was = p.clone();
            p.cut_links(lo, hi);
            /* The addresses of the objects in it went with the links. */
            if !link.as_ref().is_some_and(|l| l.in_drawing) {
                for io in &mut p.inline_objects {
                    if lo <= io.at && io.at < hi {
                        io.drop_own_link();
                    }
                }
            }
            if !matches!(look, LookChange::Keep) {
                let restyle = |s| self.changed_look(&was, (lo, hi), look, s);
                match review {
                    Some(stamp) => {
                        let seen = tracked_format::Look::new(
                            &cascade,
                            &self.style_run_defaults,
                            p.style_id.as_deref(),
                        );
                        p.record_format_change(lo, hi, stamp.author, stamp.date);
                        *p = p.restyle_text(lo, hi, restyle);
                        p.drop_restored_format_changes(lo, hi, &seen);
                    }
                    None => *p = p.restyle_text(lo, hi, restyle),
                }
            }
            if let Some(link) = link {
                p.hyperlinks.push(Hyperlink {
                    start: lo,
                    end: hi,
                    ..link
                });
                crate::sort::by_key(&mut p.hyperlinks, |h| h.start);
            }
        });
        self.blocks = blocks;
    }

    /// `style`, the formatting of a character of `range` of `para`, after
    /// `look`.
    fn changed_look(
        &self,
        para: &Paragraph,
        range: (u32, u32),
        look: LookChange<'_>,
        style: SpanStyle,
    ) -> SpanStyle {
        match look {
            LookChange::Keep => style,
            LookChange::PutOn(link) => link.put_on(style),
            LookChange::Unvisit(link) => match link_look_of(&style, &self.char_styles) {
                Some(old) if old.followed => {
                    link.put_on(para.unlinked_style(range, style, &self.char_styles))
                }
                _ => style,
            },
            LookChange::TakeOff => para.unlinked_style(range, style, &self.char_styles),
        }
    }

    /// Replace the live text of `[lo, hi)` by `new`, touching only the words
    /// that differ. New text takes the formatting of the first character it
    /// replaces, else of the one before it in the range (at the range's
    /// start, after it). Returns the tree and the range's new end.
    fn replace_live_text(
        &self,
        path: &BlockPath,
        lo: u32,
        hi: u32,
        new: &str,
    ) -> Option<(Self, u32)> {
        let para = self.paragraph_at_path(path)?;
        let live = para.live_ranges(lo, hi);
        let old: String = live.iter().map(|&(a, b)| para.bytes(a, b)).collect();
        let (head, tail) = shared_ends(&old, new);
        let (cut_from, cut_to) = (head, old.len() - tail);
        let added = &new[head..new.len() - tail];

        /* Byte `x` of the live text, in the paragraph. */
        let place = |x: usize| {
            let mut left = x as u32;
            for &(a, b) in &live {
                if left < b - a {
                    return a + left;
                }
                left -= b - a;
            }
            live.last().map_or(hi, |&(_, b)| b)
        };
        let at = place(cut_from);
        let donor = if cut_from < cut_to || cut_from == 0 {
            at
        } else {
            place(cut_from - old[..head].chars().next_back().map_or(0, char::len_utf8))
        };
        let style = para.style_at(donor).for_typing();

        let mut doc = self.clone();
        let mut end = hi;
        let mut seen = 0usize;
        let mut cuts = Vec::new();
        for &(a, b) in &live {
            let from = cut_from.max(seen) - seen;
            let to = cut_to.min(seen + (b - a) as usize);
            if seen + from < to {
                cuts.push((a + from as u32, a + (to - seen) as u32));
            }
            seen += (b - a) as usize;
        }
        for &(a, b) in cuts.iter().rev() {
            doc = doc.delete_range(
                LogicalPos::new(path.clone(), a),
                LogicalPos::new(path.clone(), b),
            );
            end -= b - a;
        }
        if !added.is_empty() {
            let len = added.len() as u32;
            doc = doc.insert_text(LogicalPos::new(path.clone(), at), added);
            doc.edit_paragraph(path, |p| *p = p.set_style(at, at + len, style));
            end += len;
        }
        Some((doc, end))
    }

    /// Change the paragraph at `path` in place.
    fn edit_paragraph(&mut self, path: &BlockPath, f: impl FnOnce(&mut Paragraph)) {
        let mut blocks = self.blocks.clone();
        let _ = mutate_paragraph_in_top(&mut blocks, path, f);
        self.blocks = blocks;
    }

    /// Where the place `name` is: a bookmark, in whatever story, or Word's
    /// `_top`, the start of the document.
    pub fn anchor_place(&self, name: &str) -> Option<(StoryRef, BookmarkRange)> {
        if name != TOP_OF_DOCUMENT {
            return self.bookmark(name);
        }
        let start = LogicalPos::new(self.path_to_first_paragraph_deep()?, 0);
        let top = BookmarkRange {
            name: name.to_owned(),
            end: start.clone(),
            start,
        };
        Some((StoryRef::body(), top))
    }

    /// The text that names the place at `at` of `story` to a reader: its
    /// paragraph's, on one line.
    pub fn place_title(&self, story: &StoryRef, at: &LogicalPos) -> Option<String> {
        let p = self.story_paragraph(story, &at.path)?;
        let hidden = self.hidden_text();
        let text = if story.is_body() {
            entry_text_at(self, &at.path, &p, &hidden)
        } else {
            entry_text(&p, &hidden)
        };
        (!text.is_empty()).then_some(text)
    }

    /// The tree with a bookmark a link can point at on the paragraph at
    /// `path`, and its name: a hidden one the paragraph already has, else a
    /// new `_Hlk…` (Word's own name for one a link needs). `_Toc…` is not
    /// reused: rebuilding the table of contents may drop it.
    pub fn with_place_bookmark(&self, path: &BlockPath) -> Option<(Self, String)> {
        let here = self.paragraph_at_path(path)?.bookmarks_at();
        let reusable = |n: &str| is_hidden_bookmark(n) && !is_toc_bookmark(n) && n != "_GoBack";
        if let Some((name, _)) = here.into_iter().find(|(n, _)| reusable(n)) {
            return Some((self.clone(), name));
        }
        let name = self.fresh_bookmark_name("_Hlk");
        let mut out = self.clone();
        out.edit_paragraph(path, |p| {
            p.bookmarks.push(Bookmark {
                name: name.clone(),
                id: None,
            });
        });
        Some((out, name))
    }
}

/// The bytes `old` and `new` share at their start and, after that, at their
/// end, in whole words: `the site` changed to `here` is a new text, not one
/// that keeps the last `e` and its formatting.
fn shared_ends(old: &str, new: &str) -> (usize, usize) {
    let word_edge = |s: &str, at: usize| {
        let before = s[..at].chars().next_back();
        let after = s[at..].chars().next();
        before.is_none_or(char::is_whitespace) || after.is_none_or(char::is_whitespace)
    };
    let (mut head, mut at) = (0, 0);
    for (a, b) in old.chars().zip(new.chars()) {
        if a != b {
            break;
        }
        at += a.len_utf8();
        if word_edge(old, at) && word_edge(new, at) {
            head = at;
        }
    }
    let (old, new) = (&old[head..], &new[head..]);
    let (mut tail, mut at) = (0, 0);
    for (a, b) in old.chars().rev().zip(new.chars().rev()) {
        if a != b {
            break;
        }
        at += a.len_utf8();
        if word_edge(old, old.len() - at) && word_edge(new, new.len() - at) {
            tail = at;
        }
    }
    (head, tail)
}
