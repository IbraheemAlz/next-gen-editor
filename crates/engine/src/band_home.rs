//! Issue #1220 — which section a new header or footer is made in.
//!
//! A section is linked to the one in front of it until it has a header of its
//! own ("Link to Previous"), also while there is no header at all. So what is
//! typed into the empty header of a later page is made where the chain
//! begins, and every section behind shows it, as in Word.

use crate::{DocumentTree, HeaderFooterRole, Section, painted_hf_roles};

impl DocumentTree {
    /// Whether `section` has pages of the kind `role`.
    pub(crate) fn has_pages_of(&self, section: &Section, role: HeaderFooterRole) -> bool {
        painted_hf_roles(section.title_pg, self.settings.even_and_odd_headers).contains(&role)
    }

    /// A block of the section that gets the header (or footer) of `role`
    /// that is made on a page of the section of `block`: the first one with
    /// such pages, behind the last one that has its own.
    pub fn band_home(&self, block: u32, header: bool, role: HeaderFooterRole) -> u32 {
        let sections = self.effective_sections();
        let holds = |s: &Section| s.start_block <= block && block < s.end_block;
        let Some(at) = sections.iter().position(holds) else {
            return block;
        };
        let has_own = |s: &Section| {
            let refs = if header {
                &s.header_refs
            } else {
                &s.footer_refs
            };
            refs.resolve(role).is_some()
        };
        let own = sections[..=at].iter().rposition(has_own);
        let chain = sections.get(own.map_or(0, |i| i + 1)..at).unwrap_or(&[]);
        let first = chain.iter().find(|s| self.has_pages_of(s, role));
        first.map_or(block, |s| s.start_block)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Block, BlockPath, LogicalPos, SectionProps};
    use HeaderFooterRole::{Default as Any, Even, First};

    /// Four sections of one paragraph; `own` have a header of the role,
    /// `title` a first page of its own.
    fn book(own: &[(u32, HeaderFooterRole)], title: &[u32]) -> DocumentTree {
        let mut doc = DocumentTree::from_paragraphs(["a", "b", "c", "d"].map(String::from));
        for i in 0..4 {
            let props = SectionProps {
                title_pg: title.contains(&i),
                ..Default::default()
            };
            if i == 3 {
                doc.body_section = props;
                continue;
            }
            let mut p = doc.nth_paragraph(i).expect("a paragraph").clone();
            p.section_end = Some(Box::new(props));
            doc.blocks.set(i as usize, Block::Paragraph(p));
        }
        for (section, role) in own {
            let pos = LogicalPos::new(BlockPath::top(*section), 0);
            doc = doc.set_section_hf_ref_at(pos, true, *role, Some("own"));
        }
        doc
    }

    #[test]
    fn a_new_header_is_made_where_the_chain_begins() {
        let home =
            |own: &[_], title: &[u32], block, role| book(own, title).band_home(block, true, role);
        assert_eq!(home(&[], &[], 0, Any), 0);
        assert_eq!(home(&[], &[], 3, Any), 0);
        /* Behind the last section that was cut loose. */
        assert_eq!(home(&[(1, Any)], &[], 3, Any), 2);
        assert_eq!(home(&[(2, Any)], &[], 3, Any), 3);
        assert_eq!(home(&[(3, Any)], &[], 3, Any), 3);
        /* Another kind of page, or a header further back, has no say. */
        assert_eq!(home(&[(1, First), (3, Any)], &[], 2, Any), 0);
        /* A first page of its own: the first section that has one. */
        assert_eq!(home(&[], &[3], 3, First), 3);
        assert_eq!(home(&[], &[1, 3], 3, First), 1);
        assert_eq!(home(&[(1, First)], &[1, 3], 3, First), 3);
        assert_eq!(home(&[], &[], 9, Any), 9, "no such block");
    }

    #[test]
    fn a_footer_has_a_chain_of_its_own() {
        let doc = book(&[(1, Any)], &[]);
        assert_eq!(doc.band_home(3, false, Any), 0);
        assert_eq!(doc.band_home(3, true, Any), 2);
    }

    #[test]
    fn even_pages_are_the_whole_documents() {
        let mut doc = book(&[], &[]);
        assert_eq!(doc.band_home(2, true, Even), 2, "no such pages in front");
        doc.settings.even_and_odd_headers = true;
        assert_eq!(doc.band_home(2, true, Even), 0);
    }
}
