//! Issue #856 — the source bytes of a drawing as a small tree. A shape's
//! markup is read by asking for named children in any order (its style, its
//! group, its theme entry), which an event loop would have to remember by
//! hand.
//!
//! Bounded: at most [`MAX_NODES`] elements, [`MAX_DEPTH`] deep — what lies
//! beyond is left out. `mc:AlternateContent` is resolved while reading (the
//! branch a consumer selects stands in its place), and a `<w:txbxContent>` is
//! a leaf with its byte range: the body pipeline reads it.

use crate::schema::ct_rpr::attr_val;
use crate::schema::mce;
use quick_xml::events::{BytesStart, Event};
use quick_xml::reader::Reader;
use std::ops::Range;

const MAX_NODES: usize = 200_000;
const MAX_DEPTH: usize = 48;

#[derive(Debug, Clone)]
pub(crate) struct Node {
    /// The start tag, for the attribute readers of `schema::measure`.
    pub start: BytesStart<'static>,
    pub children: Vec<Node>,
    /// Where the element stands in the bytes the tree was read from.
    pub range: Range<usize>,
    /// The character data right inside it.
    pub text: String,
}

impl Node {
    /// `true` for an element of this local name, whatever its prefix.
    pub fn is(&self, local: &str) -> bool {
        self.start.local_name().as_ref() == local.as_bytes()
    }

    pub fn child(&self, local: &str) -> Option<&Node> {
        self.children.iter().find(|c| c.is(local))
    }

    /// The first descendant along the way `names`.
    pub fn at(&self, names: &[&str]) -> Option<&Node> {
        names.iter().try_fold(self, |n, name| n.child(name))
    }

    pub fn attr(&self, qname: &str) -> Option<String> {
        attr_val(&self.start, qname.as_bytes())
    }

    /// The first descendant of this local name, in document order.
    pub fn find(&self, local: &str) -> Option<&Node> {
        self.children
            .iter()
            .find_map(|c| if c.is(local) { Some(c) } else { c.find(local) })
    }

    /// An `xsd:boolean` attribute.
    pub fn on(&self, qname: &str) -> bool {
        matches!(self.attr(qname).as_deref(), Some("1" | "true" | "on"))
    }

    pub fn number(&self, qname: &str) -> Option<i64> {
        self.attr(qname)?.trim().parse().ok()
    }
}

/// The top-level elements of `xml`; a broken document ends where it breaks.
pub(crate) fn parse(xml: &[u8]) -> Vec<Node> {
    let mut budget = MAX_NODES;
    parse_at(xml, 0, 0, &mut budget)
}

fn parse_at(xml: &[u8], base: usize, depth: usize, budget: &mut usize) -> Vec<Node> {
    let mut reader = Reader::from_reader(xml);
    reader.config_mut().trim_text(false);
    let mut buf = Vec::new();
    let mut top: Vec<Node> = Vec::new();
    let mut open: Vec<Node> = Vec::new();
    loop {
        let from = reader.buffer_position() as usize;
        let Ok(event) = reader.read_event_into(&mut buf) else {
            break;
        };
        let (e, is_start) = match event {
            Event::Start(e) => (e.into_owned(), true),
            Event::Empty(e) => (e.into_owned(), false),
            Event::Text(t) => {
                if let (Some(n), Ok(t)) = (open.last_mut(), t.unescape()) {
                    n.text.push_str(&t);
                }
                buf.clear();
                continue;
            }
            Event::End(_) => {
                if let Some(mut done) = open.pop() {
                    done.range.end = base + reader.buffer_position() as usize;
                    open.last_mut()
                        .map_or(&mut top, |n| &mut n.children)
                        .push(done);
                }
                buf.clear();
                continue;
            }
            Event::Eof => break,
            _ => {
                buf.clear();
                continue;
            }
        };
        let branches = e.name().as_ref() == b"mc:AlternateContent";
        let leaf = branches
            || e.name().as_ref() == b"w:txbxContent"
            || depth + open.len() >= MAX_DEPTH
            || *budget == 0;
        if is_start && leaf {
            let end = e.to_end().into_owned();
            if reader
                .read_to_end_into(end.name(), &mut Vec::new())
                .is_err()
            {
                break;
            }
        }
        let to = reader.buffer_position() as usize;
        buf.clear();
        if branches {
            /* Its selected branch stands in its place. */
            let whole = xml.get(from..to).unwrap_or_default();
            if depth + open.len() < MAX_DEPTH
                && let Some((s, end)) = mce::select_branch(whole)
                && let Some(branch) = whole.get(s..end)
            {
                let inner = parse_at(branch, base + from + s, depth + open.len() + 1, budget);
                open.last_mut()
                    .map_or(&mut top, |n| &mut n.children)
                    .extend(inner);
            }
            continue;
        }
        if *budget == 0 {
            continue;
        }
        *budget -= 1;
        let node = Node {
            start: e,
            children: Vec::new(),
            range: base + from..base + to,
            text: String::new(),
        };
        if is_start && !leaf {
            open.push(node);
        } else {
            open.last_mut()
                .map_or(&mut top, |n| &mut n.children)
                .push(node);
        }
    }
    /* What was never closed still counts. */
    while let Some(done) = open.pop() {
        open.last_mut()
            .map_or(&mut top, |n| &mut n.children)
            .push(done);
    }
    top
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_tree_holds_the_selected_branch_and_the_ranges() {
        let xml = br#"<w:drawing><a><mc:AlternateContent><mc:Choice Requires="nope"><x/></mc:Choice><mc:Choice Requires="wps"><wps:wsp n="1"><w:txbxContent><w:p/></w:txbxContent></wps:wsp></mc:Choice><mc:Fallback><y/></mc:Fallback></mc:AlternateContent>t&amp;u</a></w:drawing>"#;
        let tree = parse(xml);
        assert_eq!(tree.len(), 1);
        let a = tree[0].child("a").expect("a");
        assert_eq!(a.text, "t&u");
        assert_eq!(a.children.len(), 1, "one branch only");
        let wsp = a.child("wsp").expect("the first understood choice");
        assert_eq!(wsp.number("n"), Some(1));
        let story = wsp.child("txbxContent").expect("story");
        assert!(story.children.is_empty(), "read by the body pipeline");
        assert_eq!(
            &xml[story.range.clone()],
            b"<w:txbxContent><w:p/></w:txbxContent>"
        );
        assert!(tree[0].find("txbxContent").is_some());
        assert!(tree[0].find("y").is_none());
    }

    #[test]
    fn a_deep_or_broken_document_ends_early() {
        let deep = "<g>".repeat(5_000) + &"</g>".repeat(5_000);
        let mut n = &parse(deep.as_bytes())[0];
        let mut depth = 1;
        while let Some(c) = n.child("g") {
            n = c;
            depth += 1;
        }
        assert!(depth <= MAX_DEPTH + 1, "{depth}");
        assert_eq!(parse(b"<a><b/><c>").len(), 1);
        assert!(parse(b"</a>").is_empty());
    }
}
