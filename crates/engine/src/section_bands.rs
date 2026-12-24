//! Issue #279 — the headers and footers of a document that is one long page,
//! an exported HTML file. Pages show a header over and over; a page that has
//! no end shows it where the first section that has it begins, and a footer
//! behind the last one: once for as long as the sections in a row show the
//! same.

use std::ops::Range;

use crate::html_object::for_each_paragraph_mut;
use crate::{
    Block, DocumentTree, HeaderFooterRefs, HeaderFooterRole, InlineKind, painted_hf_roles,
    resolve_hf_inheritance,
};

/// A header or a footer.
#[derive(Clone, Copy, Debug)]
pub struct Band<'d> {
    /// The pages it is for.
    pub role: HeaderFooterRole,
    pub blocks: &'d [Block],
}

/// A section with the bands that are written around its blocks.
#[derive(Clone, Debug, Default)]
pub struct BandedSection<'d> {
    /// Its blocks of the body.
    pub blocks: Range<usize>,
    /// In front of them.
    pub headers: Vec<Band<'d>>,
    /// Behind them.
    pub footers: Vec<Band<'d>>,
}

impl DocumentTree {
    /// The sections of the body in order, with the headers and footers some
    /// page of theirs shows (module docs).
    pub fn banded_sections(&self) -> Vec<BandedSection<'_>> {
        let sections = self.effective_sections();
        let resolved = resolve_hf_inheritance(&sections);
        let blocks = |s: &crate::Section| s.start_block as usize..s.end_block as usize;
        let mut out: Vec<BandedSection<'_>> = sections
            .iter()
            .map(|s| BandedSection {
                blocks: blocks(s),
                ..BandedSection::default()
            })
            .collect();
        let two_sided = self.settings.even_and_odd_headers;
        for role in [
            HeaderFooterRole::First,
            HeaderFooterRole::Default,
            HeaderFooterRole::Even,
        ] {
            let of = |i: usize, footer: bool| {
                if !painted_hf_roles(sections[i].title_pg, two_sided).contains(&role) {
                    return None;
                }
                let (headers, footers): &(HeaderFooterRefs, HeaderFooterRefs) = &resolved[i];
                let part = match footer {
                    true => self.footers.get(footers.resolve(role)?),
                    false => self.headers.get(headers.resolve(role)?),
                }?;
                shows_something(part).then_some(Band { role, blocks: part })
            };
            let mut before: Option<Band<'_>> = None;
            for (i, section) in out.iter_mut().enumerate() {
                let Some(band) = of(i, false) else { continue };
                if before.is_none_or(|b| !same(b.blocks, band.blocks)) {
                    section.headers.push(band);
                }
                before = Some(band);
            }
            let mut behind: Option<Band<'_>> = None;
            for (i, section) in out.iter_mut().enumerate().rev() {
                let Some(band) = of(i, true) else { continue };
                if behind.is_none_or(|b| !same(b.blocks, band.blocks)) {
                    section.footers.push(band);
                }
                behind = Some(band);
            }
        }
        out
    }
}

/// Whether two parts say the same in the same look: a file may hold one for
/// each section, spelled alike.
fn same(a: &[Block], b: &[Block]) -> bool {
    let shown = |blocks: &[Block]| {
        let mut blocks = blocks.to_vec();
        for_each_paragraph_mut(&mut blocks, &mut |p| {
            p.source_xml = None;
            p.source_markup = Default::default();
        });
        crate::msgpack::positional(&blocks).ok()
    };
    std::ptr::eq(a, b) || a.len() == b.len() && shown(a).is_some_and(|a| shown(b) == Some(a))
}

/// Whether anything of `blocks` is to be seen in the text: a watermark is of
/// the page.
fn shows_something(blocks: &[Block]) -> bool {
    blocks.iter().any(|b| match b {
        Block::Table(_) => true,
        Block::Paragraph(p) => {
            let mut objects = p.inline_objects.iter();
            p.text
                .chars()
                .any(|c| !c.is_whitespace() && c != '\u{FFFC}')
                || objects.any(|o| !matches!(o.kind, InlineKind::Watermark(_)))
        }
    })
}
