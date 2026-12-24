//! What stands in a paragraph, into HTML: the ONE walk over its runs, links,
//! fields and objects, for the clipboard ([`crate::html`]) and the exported
//! file (`format-html`). What differs between the two is theirs to say
//! ([`InlineWriter`]).

use crate::html::push_attr;
use crate::html_run::{WrittenRun, push_run};
use crate::{
    DocumentTree, Field, InlineObject, Paragraph, ParagraphLink, SpanStyle, UnderlineStyle,
};
use std::borrow::Cow;
use std::cmp::Reverse;
use std::collections::BTreeMap;

/// How a writer of HTML spells what is not text.
pub trait InlineWriter {
    /// Write what stands for `object`; `in_link`: inside an `<a>`, where no
    /// other one can be.
    fn object(&mut self, object: &InlineObject, in_link: bool, out: &mut String);

    /// The attributes of the `<a>` around the text of `link`; `None`: a
    /// reader must not be sent there, the text is all there is.
    fn link(&self, link: &ParagraphLink) -> Option<String>;

    /// The attributes of the `<span>` around the result of `field`; `None`:
    /// only its result is written.
    fn field(&self, _field: &Field) -> Option<String> {
        None
    }

    /// The content controls in the text of `p` that go along: where each
    /// begins and ends, and the attributes of the `<span>` around it, one that
    /// stands in another behind that one (issue #1088).
    fn controls(&self, _p: &Paragraph) -> Vec<(u32, u32, String)> {
        Vec::new()
    }

    /// The colour to write for text of this `look` that names none (issue
    /// #1019); `None`: the reader's own.
    fn ink(&self, _look: &SpanStyle) -> Option<[u8; 4]> {
        None
    }

    /// What is written at single places of the text of `p`, by offset.
    fn places(&self, _p: &Paragraph) -> Vec<(u32, String)> {
        Vec::new()
    }
}

/// An element around `lo..hi` of a paragraph's text; markup at one place when
/// these are the same.
struct Around {
    lo: usize,
    hi: usize,
    open: String,
    close: &'static str,
}

/// Write the content of `p`, a paragraph of `doc`.
pub fn push_inline(
    p: &Paragraph,
    doc: Option<&DocumentTree>,
    writer: &mut dyn InlineWriter,
    out: &mut String,
) {
    let len = p.text.len();
    let snap = |o: u32| p.snap_offset(o) as usize;
    /* Issue #801 — a run says only the NAME of its character style. */
    let looks: Vec<Cow<'_, SpanStyle>> = p
        .spans
        .iter()
        .map(|run| match doc {
            Some(doc) => doc.run_look(p.style_id.as_deref(), &run.style),
            None => Cow::Borrowed(&run.style),
        })
        .collect();
    let elements = elements(p, &looks, writer);
    let mut cuts = vec![0, len];
    cuts.extend(p.spans.iter().flat_map(|r| [snap(r.start), snap(r.end)]));
    cuts.extend(elements.iter().flat_map(|e| [e.lo, e.hi]));
    cuts.sort_unstable();
    cuts.dedup();
    let mut elements = elements.into_iter().peekable();
    let plain = SpanStyle::default();
    let mut objects = p.inline_objects.iter().peekable();
    let mut run = 0;
    let mut open: Vec<(usize, &'static str)> = Vec::new();
    for (i, &lo) in cuts.iter().enumerate() {
        while let Some(&(hi, close)) = open.last()
            && hi <= lo
        {
            out.push_str(close);
            open.pop();
        }
        while let Some(e) = elements.next_if(|e| e.lo <= lo) {
            out.push_str(&e.open);
            if e.hi > lo {
                open.push((e.hi, e.close));
            } else {
                out.push_str(e.close);
            }
        }
        let Some(&hi) = cuts.get(i + 1) else { break };
        /* Runs are sorted and disjoint: past the ones that end here. */
        while p.spans.get(run).is_some_and(|r| snap(r.end) <= lo) {
            run += 1;
        }
        let covering = p.spans.get(run).filter(|r| snap(r.start) <= lo);
        let look = covering.map_or(&plain, |_| &looks[run]);
        let written = WrittenRun {
            look,
            own: covering
                .map(|r| &r.style)
                .filter(|_| matches!(looks[run], Cow::Owned(_))),
            ink: writer.ink(look),
            theme: doc.and_then(|doc| doc.theme.as_deref()),
        };
        let in_link = open.iter().any(|(_, close)| *close == "</a>");
        let mut from = lo;
        while let Some(object) = objects.next_if(|o| (o.at as usize) < hi) {
            let at = object.at as usize;
            if at < from {
                continue;
            }
            push_run(&p.text, (from, at), written, out);
            writer.object(object, in_link, out);
            /* Past the OBJECT REPLACEMENT CHARACTER, 3 bytes. */
            from = at.saturating_add(3).min(hi);
        }
        push_run(&p.text, (from, hi), written, out);
    }
}

/// The elements in the text of `p`, each inside the last one it begins in, in
/// the order they are written.
fn elements(p: &Paragraph, looks: &[Cow<'_, SpanStyle>], writer: &dyn InlineWriter) -> Vec<Around> {
    let snap = |o: u32| p.snap_offset(o) as usize;
    let mut found: BTreeMap<(usize, Reverse<usize>, usize), Around> = BTreeMap::new();
    let mut add = |e: Around| {
        let key = (e.lo, Reverse(e.hi), found.len());
        found.insert(key, e);
    };
    for (lo, hi, attributes) in writer.controls(p) {
        let (lo, hi) = (snap(lo), snap(hi));
        add(Around {
            lo,
            hi: hi.max(lo),
            open: format!("<span{attributes}>"),
            close: "</span>",
        });
    }
    let mut behind = 0;
    for link in p.links() {
        let (lo, hi) = (snap(link.start), snap(link.end));
        /* No `<a>` in an `<a>`. */
        if lo >= hi || lo < behind {
            continue;
        }
        let Some(mut open) = writer.link(&link) else {
            continue;
        };
        behind = hi;
        open.insert_str(0, "<a");
        push_link_look(p, looks, (lo, hi), &mut open);
        open.push('>');
        add(Around {
            lo,
            hi,
            open,
            close: "</a>",
        });
    }
    for field in &p.fields {
        let Some(attributes) = writer.field(field) else {
            continue;
        };
        let (lo, hi) = (snap(field.start), snap(field.end));
        add(Around {
            lo,
            hi: hi.max(lo),
            open: format!("<span{attributes}>"),
            close: "</span>",
        });
    }
    for (at, markup) in writer.places(p) {
        let at = snap(at);
        add(Around {
            lo: at,
            hi: at,
            open: markup,
            close: "",
        });
    }
    /* Two that cross: a link goes on in a second `<a>`, a field is one or
    none. */
    let mut nested: Vec<Around> = Vec::with_capacity(found.len());
    let mut inside: Vec<usize> = Vec::new();
    while let Some(((lo, Reverse(hi), n), mut e)) = found.pop_first() {
        while inside.last().is_some_and(|end| *end <= lo) {
            inside.pop();
        }
        if let Some(&end) = inside.last().filter(|end| **end < hi) {
            if e.close != "</a>" {
                continue;
            }
            let rest = Around {
                lo: end,
                hi,
                open: e.open.clone(),
                close: e.close,
            };
            found.insert((end, Reverse(hi), n), rest);
            e.hi = end;
        }
        if e.lo < e.hi {
            inside.push(e.hi);
        }
        nested.push(e);
    }
    nested
}

/// What an `<a>` has to say so that its text looks as it does here: a link
/// that is not dressed as one would be blue and underlined elsewhere.
fn push_link_look(
    p: &Paragraph,
    looks: &[Cow<'_, SpanStyle>],
    (lo, hi): (usize, usize),
    out: &mut String,
) {
    let (mut coloured, mut underlined, mut covered) = (true, true, lo);
    for (run, look) in p.spans.iter().zip(looks) {
        let (start, end) = (run.start as usize, run.end as usize);
        if end <= lo || start >= hi {
            continue;
        }
        if start > covered {
            (coloured, underlined) = (false, false);
        }
        covered = covered.max(end);
        coloured &= look.color.is_some();
        underlined &= look.underline.is_some_and(UnderlineStyle::is_visible);
    }
    /* A picture has no look. */
    let shows = p
        .text
        .get(lo..hi)
        .is_some_and(|t| t.chars().any(|c| c != '\u{FFFC}'));
    if !shows {
        return;
    }
    if covered < hi {
        (coloured, underlined) = (false, false);
    }
    let css = match (coloured, underlined) {
        (true, true) => return,
        (true, false) => "text-decoration:none",
        (false, true) => "color:inherit",
        (false, false) => "color:inherit;text-decoration:none",
    };
    push_attr(out, "style", css);
}
