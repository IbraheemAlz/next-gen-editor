//! Issue #1189 — words with a small text over them in HTML, both directions:
//! `<ruby>word<rt>small</rt></ruby>`, the element every page has for them. A
//! copy of ours says the rest, how the two stand and what the small letters
//! look like, with the markup of the guide itself ([`GUIDE`]), which only the
//! file format writes and reads ([`crate::html_object`]).
//!
//! A `<ruby>` can hold several words, each in front of its `<rt>`; every one
//! becomes a guide of its own. An `<rt>` with no word of its own goes on with
//! the one in front of it, and one that stands over nothing a guide can be
//! around is text, in the brackets a page without ruby shows.

use crate::content_control as cc;
use crate::html::{HtmlTarget, escape_text_into, push_attr};
use crate::html_control::{Carried, LineControls, PASTED};
use crate::html_css::value_of;
use crate::html_object::{Objects, unpacked};
use crate::html_tags::attr;
use crate::phonetic_guide::{CLOSE, GuideAlign, MOST_GUIDE_CHARS, PhoneticGuide};
use crate::{MarkerRole, Paragraph};
use std::borrow::Cow;
use std::collections::HashMap;
use std::rc::Rc;

/// The guide an element stands for.
const GUIDE: &str = "data-nge-ruby";
/// The most bytes the markup of one is.
const MAX_GUIDE: usize = 64 << 10;
/// The most guides of one copy whose markup travels; of the others the page
/// says the texts. A paste reads no more either.
const MAX_GUIDES: usize = 500;

impl Objects<'_> {
    /// The attribute with the guide that the markup `open` begins.
    pub(crate) fn guide(&self, open: &[u8]) -> String {
        let mut out = String::new();
        let before = self.guides.get();
        if before < MAX_GUIDES
            && let Some(write) = self.write
            && let Some(markup) = write.guide(open).filter(|m| m.len() <= MAX_GUIDE)
        {
            self.guides.set(before + 1);
            push_attr(&mut out, GUIDE, &crate::base64::encode(&markup));
        }
        out
    }
}

/// What the page writes in front of a word and behind it. `attributes` are
/// what the writer adds to the element.
pub(crate) fn around_word(guide: &PhoneticGuide, attributes: &str) -> Option<(String, String)> {
    let text = guide.text();
    if text.trim().is_empty() {
        return None;
    }
    /* CSS has no word for the right side. */
    let align = match guide.align {
        GuideAlign::DistributeLetter => "space-between",
        GuideAlign::DistributeSpace => "space-around",
        GuideAlign::Left => "start",
        GuideAlign::Center | GuideAlign::Right | GuideAlign::RightVertical => "center",
    };
    let open = format!("<ruby{attributes} style=\"ruby-align:{align}\">");
    let mut close = String::from("<rt");
    if let Some(lang) = guide.lang.as_deref() {
        push_attr(&mut close, "lang", lang);
    }
    if let Some(size) = guide.size_pt {
        push_attr(&mut close, "style", &format!("font-size:{size}pt"));
    }
    close.push('>');
    escape_text_into(&text, &mut close);
    close.push_str("</rt></ruby>");
    Some((open, close))
}

/// The elements in a `<ruby>`. Each ends where the next one begins.
pub(crate) fn is_part(name: &str) -> bool {
    matches!(name, "rb" | "rt" | "rp" | "rtc")
}

/// A `<ruby>` that is open: the word whose small text is still to come.
#[derive(Debug)]
pub(crate) struct OpenRuby {
    /// The paragraph it is in ([`crate::html_reader`]).
    pub number: u32,
    /// Where the word begins, in the text and among the ends of controls.
    from: usize,
    slot: usize,
    /// It has a word with its small text already.
    has_one: bool,
    own: Option<Vec<u8>>,
    align: Option<GuideAlign>,
}

impl HtmlTarget<'_> {
    /// The element `<ruby>` of the tag `body`, with the declarations `css`, in
    /// front of what is read into `text` and `controls` next.
    pub(crate) fn ruby(
        &mut self,
        (body, css): (&str, &str),
        number: u32,
        (text, controls): (&str, &LineControls),
    ) -> OpenRuby {
        let payload = attr(body, GUIDE).filter(|_| self.guides < MAX_GUIDES);
        self.guides += usize::from(payload.is_some());
        let own = payload.zip(self.objects).and_then(|(payload, read)| {
            let open = read.guide(&unpacked(&payload, MAX_GUIDE)?)?;
            PhoneticGuide::read(&open).map(|_| open)
        });
        let align = value_of(css, "ruby-align").and_then(|v| match v.trim() {
            "start" => Some(GuideAlign::Left),
            "center" => Some(GuideAlign::Center),
            "space-between" => Some(GuideAlign::DistributeLetter),
            "space-around" => Some(GuideAlign::DistributeSpace),
            _ => None,
        });
        OpenRuby {
            number,
            from: text.len(),
            slot: controls.count(),
            has_one: false,
            own,
            align,
        }
    }
}

/// A small text while its element is read: white space in it is one space.
pub(crate) fn push_small(small: &mut String, more: &str) {
    let room = MOST_GUIDE_CHARS.saturating_sub(small.chars().count());
    for c in more.chars().take(room) {
        match c.is_whitespace() || c.is_control() {
            true if small.is_empty() || small.ends_with(' ') => {}
            true => small.push(' '),
            false => small.push(c),
        }
    }
}

/// The guides of a paragraph that wait for the size of their words.
#[derive(Default)]
pub(crate) struct NewGuides(Vec<(u32, PhoneticGuide)>);

impl NewGuides {
    /// `small` stands over what `ruby` holds since its last one, in the
    /// paragraph whose text is `text` so far. `false`: there is nothing it can
    /// stand over.
    pub(crate) fn put(
        &mut self,
        ruby: &mut OpenRuby,
        small: &str,
        text: &str,
        controls: &mut LineControls,
    ) -> bool {
        let since = text.get(ruby.from..).unwrap_or_default();
        let word = since.trim();
        if word.is_empty() {
            let last = self.0.last_mut().filter(|_| ruby.has_one);
            let run = last.and_then(|(_, guide)| guide.runs.last_mut());
            return run.map(|run| push_small(&mut run.text, small)).is_some();
        }
        if controls.open_since(ruby.slot) {
            return false;
        }
        let from = ruby.from + (since.len() - since.trim_start().len());
        /* The two ends of a wrapper know each other by this. */
        let nth = (controls.count() as u32).wrapping_mul(0x9E37_79B9);
        let id = PASTED | ((cc::hash(small.as_bytes()) as u32 ^ nth) & (PASTED - 1));
        let open = ruby.own.take();
        if open.is_none() {
            let mut guide = PhoneticGuide::over(small, 0.0);
            guide.align = ruby.align.unwrap_or_default();
            self.0.push((id, guide));
            ruby.has_one = true;
        }
        let guide = Carried::guide(id, open.unwrap_or_default());
        controls.stand_around(ruby.slot, from..from + word.len(), Rc::new(guide));
        (ruby.from, ruby.slot) = (text.len(), controls.count());
        true
    }

    /// Write them into the markup of `p`, which is finished: `base` is what its
    /// text looks like that says nothing itself, in a character style.
    pub(crate) fn finish(self, p: &mut Paragraph, base: impl Fn(Option<&str>) -> crate::SpanStyle) {
        let Some(mut markup) = p.source_markup.take() else {
            return;
        };
        let mut waiting: HashMap<u32, PhoneticGuide> = self.0.into_iter().collect();
        for marker in &mut markup.markers {
            let MarkerRole::Open { id, .. } = &marker.role else {
                continue;
            };
            let Some(guide) = waiting.remove(id) else {
                continue;
            };
            let k = p.spans.partition_point(|r| r.end <= marker.at);
            let run = p.spans.get(k).filter(|r| r.start <= marker.at);
            let own = run.map(|r| Cow::Borrowed(&r.style)).unwrap_or_default();
            let look = base(own.char_style.as_deref());
            let size = match own.forces_complex_script() || look.forces_complex_script() {
                true => own.font_size_cs.or(look.font_size_cs),
                false => own.font_size.or(look.font_size),
            };
            let small = guide.text();
            marker.xml = PhoneticGuide {
                align: guide.align,
                ..PhoneticGuide::over(&small, size.unwrap_or(10.0))
            }
            .open_xml();
        }
        p.source_markup = Some(markup);
    }
}

impl Carried {
    /// A guide that begins with the bytes `open`.
    fn guide(id: u32, open: Vec<u8>) -> Self {
        Carried {
            id,
            open,
            close: CLOSE,
            prompt: None,
        }
    }
}
