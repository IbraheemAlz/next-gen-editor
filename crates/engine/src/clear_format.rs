//! Issue #847 — Word's three ways back to plain text
//! ([`DocumentTree::try_clear_formatting`]):
//!
//! - **Clear All Formatting** (the toolbar button, [`ClearScope::All`]):
//!   the selected characters lose their formatting; a paragraph the
//!   selection INCLUDES loses its paragraph formatting too and goes back
//!   to the default paragraph style (`Normal`).
//! - **Ctrl+Space** ([`ClearScope::Character`]): the characters only.
//! - **Ctrl+Q** ([`ClearScope::Paragraph`]): the direct paragraph
//!   formatting of every paragraph the selection touches; the style and
//!   the characters stay.
//!
//! # Which paragraph is included
//!
//! Word keeps a paragraph's formatting in its MARK, so the mark decides: a
//! paragraph is included when the selection holds its mark, or — the way
//! people select a paragraph — its whole text
//! ([`RangeTarget::includes_paragraph`]). A partly selected paragraph
//! loses its characters' formatting only. For a bare caret the caller hands
//! on the paragraph's mark with the word the caret touches (issue #905: Word
//! for the web resets the paragraph and clears that word alone).
//!
//! # What goes, what stays
//!
//! The character half is an ALLOW-list ([`cleared_run`]): everything a
//! `<w:rPr>` can say goes (the character style and every unmodeled effect
//! included) except
//!
//! - the highlight ("the Clear Formatting command will not remove
//!   highlighting", Microsoft), and the run's shading with it: the highlight
//!   tool writes the colours Word's highlighter lacks as shading
//!   (`crate::text_ground`). What the character style gives goes with the
//!   style (issue #801: the run only names it);
//! - what is no look: the language and proofing, the script direction
//!   (`<w:rtl/>`, `<w:cs/>`), structural marks, a recorded revision.
//!
//! The characters objects are anchored on (pictures, text boxes, note
//! references and marks) are skipped — a note number keeps its
//! superscript; a symbol (`<w:sym>`) is a character and is cleared, and a
//! formula loses its size and colour (issue #1027). Links, fields,
//! comments and bookmarks are ranges over the text and are never
//! touched: a link loses its blue underline (the `Hyperlink` character
//! style), not its address.
//!
//! The paragraph half ([`reset_paragraph`]) drops every direct property
//! (alignment, indents, spacing, borders, shading, tabs, the list, page
//! breaks, outline level …) except the DIRECTION — typing Arabic stores
//! it (`<w:bidi/>`, issue #731): it belongs to the text, so clearing never
//! turns a paragraph around, not even one whose old style was the
//! right-to-left one — and what is no property of the text's look: the
//! frame a drop cap sits in, the section break, a recorded revision.

use crate::{
    DocumentTree, GrabBag, InlineKind, ParaProperties, Paragraph, RangeTarget, ReviewStamp,
    SpanStyle, StyleCascade, TextDirection, mutate_format_in_top,
};

/// Issue #847 — which formatting [`DocumentTree::try_clear_formatting`]
/// clears (module docs).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ClearScope {
    /// The toolbar button: characters, and the included paragraphs with
    /// their style.
    All,
    /// Ctrl+Space: characters (and covered paragraph marks) only.
    Character,
    /// Ctrl+Q: direct paragraph formatting only; the style stays.
    Paragraph,
}

impl RangeTarget {
    /// Issue #847 — does the selection include this paragraph itself, not
    /// only some of its characters: its mark, or all of its (non-empty)
    /// text? The ONE rule Clear All Formatting and the Format Painter ask
    /// (Word: "If you want to copy text and paragraph formatting, select an
    /// entire paragraph, including the paragraph mark"). Struck text counts
    /// only where nothing else is there: a page may not show it.
    pub fn includes_paragraph(&self, para: &Paragraph) -> bool {
        let covered = |at: usize| self.lo as usize <= at && at < self.hi as usize;
        let mut kept = para.kept_chars().map(|(at, _)| at).peekable();
        self.mark
            || match kept.peek() {
                Some(_) => kept.all(covered),
                None => {
                    !para.text.is_empty() && self.lo == 0 && self.hi as usize >= para.text.len()
                }
            }
    }
}

/// The unmodeled `<w:rPr>` children clearing keeps: language and proofing,
/// script direction, structure, history (and, on a paragraph mark, the
/// mark's own insertion / deletion / move).
const KEPT_RUN_CHILDREN: &[&[u8]] = &[
    b"w:lang",
    b"w:noProof",
    b"w:cs",
    b"w:webHidden",
    b"w:specVanish",
    b"w:oMath",
    b"w:rPrChange",
    b"w:ins",
    b"w:del",
    b"w:moveFrom",
    b"w:moveTo",
];

/// The unmodeled `<w:pPr>` children a paragraph reset keeps: the mark's
/// own `<w:rPr>` (the character half's), history, the frame (a drop cap's
/// place), and what a table style / a web page stamped for itself.
const KEPT_PARAGRAPH_CHILDREN: &[&[u8]] = &[
    b"w:rPr",
    b"w:pPrChange",
    b"w:framePr",
    b"w:cnfStyle",
    b"w:divId",
];

/// The qualified name of the element `fragment` starts with.
pub(crate) fn element_name(fragment: &[u8]) -> &[u8] {
    let rest = fragment.trim_ascii_start();
    let rest = rest.strip_prefix(b"<").unwrap_or(rest);
    let end = rest
        .iter()
        .position(|&b| b == b'>' || b == b'/' || b.is_ascii_whitespace())
        .unwrap_or(rest.len());
    &rest[..end]
}

/// `bag` split in two: the fragments named in `kept`, and the others.
fn split_bag(bag: &Option<Box<GrabBag>>, kept: &[&[u8]]) -> (Vec<Vec<u8>>, Vec<Vec<u8>>) {
    GrabBag::fragments_of(bag)
        .iter()
        .cloned()
        .partition(|f| kept.contains(&element_name(f)))
}

fn bag_of(fragments: Vec<Vec<u8>>) -> Option<Box<GrabBag>> {
    (!fragments.is_empty()).then(|| Box::new(GrabBag { fragments }))
}

/// The unmodeled LOOK of a run (spacing, kerning, effects …): what clearing
/// drops and the Format Painter carries.
pub(crate) fn run_look_fragments(bag: &Option<Box<GrabBag>>) -> Vec<Vec<u8>> {
    split_bag(bag, KEPT_RUN_CHILDREN).1
}

/// [`run_look_fragments`] for a paragraph's `<w:pPr>`.
pub(crate) fn paragraph_look_fragments(bag: &Option<Box<GrabBag>>) -> Vec<Vec<u8>> {
    split_bag(bag, KEPT_PARAGRAPH_CHILDREN).1
}

/// `bag` with its look fragments (those not named in `kept`) replaced by
/// `look`; the same bag, fragment order included, when it has them already.
fn with_look(
    bag: &Option<Box<GrabBag>>,
    kept: &[&[u8]],
    look: Vec<Vec<u8>>,
) -> Option<Box<GrabBag>> {
    let (mut fragments, own_look) = split_bag(bag, kept);
    if own_look == look {
        return bag.clone();
    }
    fragments.extend(look);
    bag_of(fragments)
}

/// The run formatting `style` once cleared (module docs).
pub(crate) fn cleared_run(style: &SpanStyle) -> SpanStyle {
    SpanStyle {
        bg_color: style.bg_color,
        bg_pattern: style.bg_pattern.clone(),
        highlight: style.highlight,
        lang: style.lang.clone(),
        rtl: style.rtl,
        grab_bag: with_look(&style.grab_bag, KEPT_RUN_CHILDREN, Vec::new()),
        ..SpanStyle::default()
    }
}

/// `target`'s run formatting replaced by the direct formatting `look` (the
/// Format Painter): what is no look stays the target's, as clearing leaves
/// it.
pub(crate) fn repainted_run(target: &SpanStyle, look: &SpanStyle) -> SpanStyle {
    SpanStyle {
        lang: target.lang.clone(),
        rtl: target.rtl,
        grab_bag: with_look(
            &target.grab_bag,
            KEPT_RUN_CHILDREN,
            run_look_fragments(&look.grab_bag),
        ),
        ..look.clone()
    }
}

impl Paragraph {
    /// The byte extents of the characters that are OBJECTS, not text: every
    /// inline object's sentinel but a symbol's (`<w:sym>` draws one glyph:
    /// a character). The Format Painter copies no formatting from them.
    pub(crate) fn object_extents(&self) -> Vec<(u32, u32)> {
        self.extents_of(|kind| !matches!(kind, InlineKind::Symbol { .. }))
    }

    /// The objects clearing and painting formatting skip: a formula has a size
    /// and a colour as text has (issue #1027).
    pub(crate) fn unwritten_extents(&self) -> Vec<(u32, u32)> {
        self.extents_of(|kind| !matches!(kind, InlineKind::Symbol { .. } | InlineKind::Math { .. }))
    }

    fn extents_of(&self, counts: impl Fn(&InlineKind) -> bool) -> Vec<(u32, u32)> {
        self.inline_objects
            .iter()
            .filter(|o| counts(&o.kind))
            .map(|o| {
                let len = self
                    .text
                    .get(o.at as usize..)
                    .and_then(|t| t.chars().next())
                    .map_or(0, |c| c.len_utf8() as u32);
                (o.at, o.at + len)
            })
            .collect()
    }

    /// The paragraph with the bytes `[lo, hi)` cleared, object characters
    /// left alone (module docs).
    fn with_cleared_text(&self, lo: u32, hi: u32) -> Paragraph {
        let objects = self.unwritten_extents();
        let edges: Vec<u32> = objects.iter().flat_map(|&(a, b)| [a, b]).collect();
        let mut cleared = self.restyle_pieces(lo, hi, &edges, |at, style| {
            if objects.iter().any(|&(a, b)| a <= at && at < b) {
                style
            } else {
                cleared_run(&style)
            }
        });
        cleared.plain_formulas(lo, hi);
        cleared
    }

    /// The paragraph MARK cleared: its modeled formatting
    /// (`Paragraph::mark_style`; it stays `Some`, so the writer
    /// regenerates the mark instead of re-emitting the recorded one) and,
    /// with `unmodeled`, the children only its recorded `<w:rPr>` spells.
    /// Those stay while review mode records the change: a record made here
    /// holds the mark's MODELED formatting and spells the unmodeled
    /// children the mark has now (format-docx `with_mark_revisions`).
    fn clear_mark(&mut self, unmodeled: bool) {
        if let Some(mark) = self.mark_style.as_deref() {
            self.mark_style = Some(Box::new(cleared_run(mark)));
        }
        if unmodeled {
            self.clear_unmodeled_mark();
        }
    }

    /// The children only the mark's recorded `<w:rPr>` spells, down to the
    /// ones clearing keeps ([`Self::clear_mark`]).
    pub(crate) fn clear_unmodeled_mark(&mut self) {
        clear_mark_fragment(&mut self.direct_overrides.grab_bag);
        clear_mark_fragment(&mut self.props.grab_bag);
    }

    /// `direct` as properties of this paragraph: its attachments stay, the
    /// unmodeled `<w:pPr>` children that are no formatting and a recorded
    /// change.
    pub(crate) fn attached_to(&self, direct: ParaProperties) -> ParaProperties {
        let own = &self.direct_overrides;
        ParaProperties {
            change: own.change.clone(),
            grab_bag: with_look(
                &own.grab_bag,
                KEPT_PARAGRAPH_CHILDREN,
                paragraph_look_fragments(&direct.grab_bag),
            ),
            ..direct
        }
    }

    /// The paragraph in the style `style_id` with the direct properties
    /// `direct` and nothing of its own beside them. The caller re-stamps the
    /// list markers ([`DocumentTree::with_list_markers_refreshed`]).
    pub(crate) fn take_properties(
        &mut self,
        cascade: &StyleCascade<'_>,
        defaults: &ParaProperties,
        style_id: Option<String>,
        direct: ParaProperties,
    ) {
        /* `recompute` reads the paragraph's own list binding off the state
        it is handed: settle the resolved side first, or the old list would
        come back as the paragraph's own (as in `para_change::reject`). */
        self.props = cascade.resolve(defaults, style_id.as_deref(), &direct);
        self.list_item = self.props.list_binding();
        self.direct_overrides = direct;
        self.style_id = style_id;
        cascade.recompute(self, defaults);
        if self.list_item.is_none() {
            self.resolved_marker = None;
            self.resolved_list_indent = None;
        }
    }

    /// Give the paragraph the style `style_id` and the direct properties
    /// `direct` (Clear Formatting, the Format Painter), its attachments kept
    /// ([`Self::attached_to`]) and its DIRECTION too: whatever the new style
    /// says, a paragraph is never turned around (`<w:bidi/>` is spelled
    /// directly where the style would). One that already is so is not
    /// touched. The caller re-stamps the list markers.
    pub(crate) fn restate_properties(
        &mut self,
        cascade: &StyleCascade<'_>,
        defaults: &ParaProperties,
        style_id: Option<String>,
        direct: ParaProperties,
    ) {
        let own = &self.direct_overrides;
        let mut direct = self.attached_to(ParaProperties {
            direction: own.direction,
            ..direct
        });
        if direct.list_item == self.direct_list_binding()
            && style_id == self.style_id
            && direct
                == (ParaProperties {
                    list_item: direct.list_item,
                    ..own.clone()
                })
        {
            return;
        }
        let ltr = TextDirection::Ltr;
        let direction = self.props.direction.unwrap_or(ltr);
        let props = cascade.resolve(defaults, style_id.as_deref(), &direct);
        if props.direction.unwrap_or(ltr) != direction {
            direct.direction = Some(direction);
        }
        self.take_properties(cascade, defaults, style_id, direct);
    }
}

/// The mark `<w:rPr>` in a `<w:pPr>` grab bag, down to the children
/// [`KEPT_RUN_CHILDREN`] names. Only when an unmodeled child has to go: the
/// modeled ones are the writer's to regenerate, and a fragment spelling
/// nothing else stays byte-identical.
fn clear_mark_fragment(bag: &mut Option<Box<GrabBag>>) {
    let Some(b) = bag.as_deref_mut() else {
        return;
    };
    b.fragments.retain_mut(|f| {
        if !crate::para_change::is_mark_rpr_fragment(f) {
            return true;
        }
        match with_kept_children(f, KEPT_RUN_CHILDREN) {
            Some(kept) => {
                *f = kept;
                !f.is_empty()
            }
            None => true,
        }
    });
    if b.fragments.is_empty() {
        *bag = None;
    }
}

/// `fragment` (one complete element) with only the child elements named in
/// `kept`; empty when none is left. `None` when it already holds only those
/// — or is no element this can read, which is then left alone.
fn with_kept_children(fragment: &[u8], kept: &[&[u8]]) -> Option<Vec<u8>> {
    let head = tag_end(fragment, 0)?;
    if fragment[..head].ends_with(b"/>") {
        return None;
    }
    let mut out = fragment[..head].to_vec();
    let (mut at, mut any, mut dropped) = (head, false, false);
    loop {
        let lt = at + fragment.get(at..)?.iter().position(|&b| b == b'<')?;
        if fragment[lt..].starts_with(b"</") {
            out.extend_from_slice(&fragment[lt..]);
            break;
        }
        let end = element_end(fragment, lt)?;
        let child = &fragment[lt..end];
        if kept.contains(&element_name(child)) {
            out.extend_from_slice(child);
            any = true;
        } else {
            dropped = true;
        }
        at = end;
    }
    dropped.then(|| if any { out } else { Vec::new() })
}

/// One past the `>` that closes the tag starting at `lt` (quoted `>`
/// skipped); comments, CDATA and processing instructions as a whole.
pub(crate) fn tag_end(xml: &[u8], lt: usize) -> Option<usize> {
    let rest = xml.get(lt..)?;
    let past = |open: &[u8], close: &[u8]| {
        rest[open.len()..]
            .windows(close.len())
            .position(|w| w == close)
            .map(|at| lt + open.len() + at + close.len())
    };
    for (open, close) in [
        (b"<!--".as_slice(), b"-->".as_slice()),
        (b"<![CDATA[".as_slice(), b"]]>".as_slice()),
        (b"<?".as_slice(), b"?>".as_slice()),
    ] {
        if rest.starts_with(open) {
            return past(open, close);
        }
    }
    let mut quote = None;
    for (i, &b) in rest.iter().enumerate() {
        match (quote, b) {
            (Some(q), _) if b == q => quote = None,
            (Some(_), _) => {}
            (None, b'"' | b'\'') => quote = Some(b),
            (None, b'>') => return Some(lt + i + 1),
            _ => {}
        }
    }
    None
}

/// One past the end of the element (or comment …) starting at `lt`.
pub(crate) fn element_end(xml: &[u8], lt: usize) -> Option<usize> {
    let mut depth = 0usize;
    let mut at = lt;
    loop {
        let end = tag_end(xml, at)?;
        let tag = &xml[at..end];
        if tag.starts_with(b"</") {
            depth = depth.checked_sub(1)?;
        } else if !tag.starts_with(b"<!") && !tag.starts_with(b"<?") && !tag.ends_with(b"/>") {
            depth += 1;
        }
        if depth == 0 {
            return Some(end);
        }
        at = end + xml.get(end..)?.iter().position(|&b| b == b'<')?;
    }
}

/// The paragraph half (module docs): every direct property goes; with
/// `to_default_style` the paragraph also goes back to the document's default
/// paragraph style (no `<w:pStyle>`, as Word writes `Normal`).
fn reset_paragraph(
    para: &mut Paragraph,
    cascade: &StyleCascade<'_>,
    defaults: &ParaProperties,
    to_default_style: bool,
) {
    let style_id = if to_default_style && !takes_default_style(para, cascade) {
        None
    } else {
        para.style_id.clone()
    };
    para.restate_properties(cascade, defaults, style_id, ParaProperties::default());
}

/// Is `para` already formatted with the document's default paragraph style
/// (whatever its id, or because it names none)?
fn takes_default_style(para: &Paragraph, cascade: &StyleCascade<'_>) -> bool {
    match (para.style_id.as_deref(), cascade.default_style()) {
        (None, _) => true,
        (Some(id), Some(default)) => id == default.id,
        (Some(_), None) => false,
    }
}

impl DocumentTree {
    /// Issue #847 — clear the formatting of `targets` (a linear range's, a
    /// cell rectangle's, or what a bare caret stands for) as `scope` says
    /// (module docs), recording it as `review` says. `None` when nothing
    /// changed: no undo step, nothing dirtied.
    pub fn try_clear_formatting(
        &self,
        targets: &[RangeTarget],
        scope: ClearScope,
        review: Option<ReviewStamp<'_>>,
    ) -> Option<Self> {
        /* Issue #901 — a paragraph the selection only ends at the start of
        keeps its own formatting. */
        let targets = match scope {
            ClearScope::Paragraph => self.paragraph_targets(targets),
            ClearScope::All | ClearScope::Character => targets,
        };
        let paths: Vec<_> = targets.iter().map(|t| t.path.clone()).collect();
        let cascade = self.style_cascade();
        let mut blocks = self.blocks.clone();
        let changed = mutate_format_in_top(&mut blocks, &paths, |k, para| {
            let target = &targets[k];
            let included = target.includes_paragraph(para);
            if scope != ClearScope::Paragraph {
                let (lo, hi) = (para.snap_offset(target.lo), para.snap_offset(target.hi));
                *para = para.with_cleared_text(lo, hi);
                /* An included paragraph is cleared whole, its mark too. */
                if target.mark || (scope == ClearScope::All && included) {
                    para.clear_mark(review.is_none());
                }
            }
            match scope {
                ClearScope::Character => {}
                ClearScope::Paragraph => {
                    reset_paragraph(para, &cascade, &self.style_defaults, false);
                }
                ClearScope::All if included => {
                    reset_paragraph(para, &cascade, &self.style_defaults, true);
                }
                ClearScope::All => {}
            }
        });
        changed.then(|| {
            self.with_blocks(blocks)
                .settle_format_changes(self, targets, review)
                .with_list_markers_refreshed()
        })
    }
}
