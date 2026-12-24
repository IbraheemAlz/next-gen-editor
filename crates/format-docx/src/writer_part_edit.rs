//! A part of the source package edited in place: where the children of its
//! root sit, and the byte edits a save makes to it. Shared by the patches of
//! `settings.xml` (issue #354) and `numbering.xml` (issue #765): every
//! source byte outside an [`Edit`] is copied.

use crate::schema::grab_bag::NamespaceScope;
use quick_xml::events::Event;
use quick_xml::reader::Reader;
use std::borrow::Cow;

/// A top-level child of the root: qualified name and byte range.
pub(super) struct Child {
    pub qname: Vec<u8>,
    pub start: usize,
    pub end: usize,
}

/// Where things sit in a source part (byte offsets into it).
pub(super) struct PartLayout {
    /// The root start tag's range; `self_closing` for `<w:settings/>`.
    pub root: (usize, usize),
    self_closing: bool,
    pub children: Vec<Child>,
    /// Where the root's content ends: before its end tag.
    close: usize,
    /// The prefixes the root binds.
    pub scope: NamespaceScope,
}

/// Locate the root (named `root_name`) and its children. `None` for a part
/// the scan cannot follow: malformed, or another root (the reader
/// re-prefixes a part that spells the names otherwise, issue #394).
pub(super) fn scan(xml: &[u8], root_name: &[u8]) -> Option<PartLayout> {
    /* quick-xml strips a BOM without counting it in its positions
    (issue #110). */
    let bom = if xml.starts_with(&[0xEF, 0xBB, 0xBF]) {
        3
    } else {
        0
    };
    let mut reader = Reader::from_reader(&xml[bom..]);
    reader.config_mut().trim_text(false);
    let mut buf = Vec::new();
    let mut depth = 0usize;
    let mut pos = 0usize;
    let mut root = None;
    let mut scope = NamespaceScope::default();
    let mut self_closing = false;
    let mut close = None;
    let mut children = Vec::new();
    let mut open: Option<(usize, Vec<u8>)> = None;
    loop {
        let ev = reader.read_event_into(&mut buf).ok()?;
        let end = reader.buffer_position() as usize;
        match ev {
            Event::Eof => break,
            Event::Start(e) => {
                match depth {
                    0 if e.name().as_ref() != root_name => return None,
                    0 => {
                        root = Some((bom + pos, bom + end));
                        scope = NamespaceScope::from_root(&e);
                    }
                    1 => open = Some((bom + pos, e.name().as_ref().to_vec())),
                    _ => {}
                }
                depth += 1;
            }
            Event::Empty(e) => match depth {
                0 if e.name().as_ref() != root_name => return None,
                0 => {
                    root = Some((bom + pos, bom + end));
                    scope = NamespaceScope::from_root(&e);
                    self_closing = true;
                    close = Some(bom + end);
                }
                1 => children.push(Child {
                    qname: e.name().as_ref().to_vec(),
                    start: bom + pos,
                    end: bom + end,
                }),
                _ => {}
            },
            Event::End(e) => {
                depth = depth.checked_sub(1)?;
                match depth {
                    0 => close = Some(bom + pos),
                    1 => {
                        let (start, qname) = open.take()?;
                        if qname.as_slice() != e.name().as_ref() {
                            return None;
                        }
                        children.push(Child {
                            qname,
                            start,
                            end: bom + end,
                        });
                    }
                    _ => {}
                }
            }
            _ => {}
        }
        pos = end;
        buf.clear();
    }
    (depth == 0).then_some(())?;
    Some(PartLayout {
        root: root?,
        self_closing,
        children,
        close: close?,
        scope,
    })
}

/// A source part without what its root holds (issue #136).
pub(super) struct Envelope<'a> {
    /// What stands in front of the root.
    pub prolog: &'a [u8],
    /// The start tag of the root; one that closed itself is opened up.
    pub root_tag: Cow<'a, [u8]>,
    /// The end tag of the root and what follows it.
    pub tail: Cow<'a, [u8]>,
}

/// One byte edit of a source part: `[start, end)` becomes `text`. Edits
/// never overlap; those that insert at one offset go in as they are listed.
pub(super) struct Edit {
    start: usize,
    end: usize,
    text: String,
}

impl Edit {
    pub fn replace(child: &Child, text: String) -> Self {
        Self::at(child.start, child.end, text)
    }

    /// `[start, end)` lies inside one child: its start tag.
    pub fn at(start: usize, end: usize, text: String) -> Self {
        Self { start, end, text }
    }
}

impl PartLayout {
    /// The part `xml` around the content of its root.
    pub fn envelope<'a>(&self, xml: &'a [u8]) -> Option<Envelope<'a>> {
        let (start, end) = self.root;
        let prolog = xml.get(..start)?;
        let tag = xml.get(start..end)?;
        if !self.self_closing {
            return Some(Envelope {
                prolog,
                root_tag: tag.into(),
                tail: xml.get(self.close..)?.into(),
            });
        }
        let opened = open_up(std::str::from_utf8(tag).ok()?, "");
        let (root_tag, end_tag) = opened.split_at(opened.rfind("</")?);
        Some(Envelope {
            prolog,
            root_tag: root_tag.as_bytes().to_vec().into(),
            tail: [end_tag.as_bytes(), xml.get(end..)?].concat().into(),
        })
    }

    /// Insert `text` after the child at index `after`, or, with `None`,
    /// before every child. A self-closing root has no inside yet: see
    /// [`Self::apply`].
    pub fn insert_after(&self, after: Option<usize>, text: String) -> Edit {
        let at = match after.and_then(|i| self.children.get(i)) {
            Some(child) => child.end,
            None => self.root.1,
        };
        Edit {
            start: at,
            end: at,
            text,
        }
    }

    /// Insert `text` in front of the child at index `before`, or, with
    /// `None`, at the end of the root's content.
    pub fn insert_before(&self, before: Option<usize>, text: String) -> Edit {
        let at = match before.and_then(|i| self.children.get(i)) {
            Some(child) => child.start,
            None => self.close,
        };
        Edit {
            start: at,
            end: at,
            text,
        }
    }

    /// `xml` with `edits` made: insertions into a self-closing root open it
    /// up. `None` when two edits overlap.
    pub fn apply(&self, xml: &[u8], mut edits: Vec<Edit>) -> Option<Vec<u8>> {
        if self.self_closing {
            let inside: String = edits.drain(..).map(|e| e.text).collect();
            if inside.is_empty() {
                return Some(xml.to_vec());
            }
            let (start, end) = self.root;
            let tag = std::str::from_utf8(xml.get(start..end)?).ok()?;
            edits.push(Edit {
                start,
                end,
                text: open_up(tag, &inside),
            });
        }
        engine::sort::by_key(&mut edits, |e| (e.start, e.end));
        let mut out = Vec::with_capacity(xml.len() + 64);
        let mut cursor = 0usize;
        for e in &edits {
            if e.start < cursor {
                return None;
            }
            out.extend_from_slice(xml.get(cursor..e.start)?);
            out.extend_from_slice(e.text.as_bytes());
            cursor = e.end;
        }
        out.extend_from_slice(xml.get(cursor..)?);
        Some(out)
    }
}

/// A self-closing element (`<w:pPr w:x="1"/>`) with `children` inside.
pub(super) fn open_up(tag: &str, children: &str) -> String {
    let open = tag.trim_end_matches("/>").trim_end();
    let name_end = open
        .find(|c: char| c.is_ascii_whitespace())
        .unwrap_or(open.len());
    format!("{open}>{children}</{}>", &open[1..name_end])
}
