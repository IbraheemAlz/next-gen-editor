//! Issue #1189 — phonetic guides: the small text that stands over a word and
//! says how it is read, `<w:ruby>` (ECMA-376 §17.3.3.25).
//!
//! The word is text of its paragraph, for every edit, count and search. What
//! stands over it is said by the bytes of the wrapper around the word
//! ([`crate::MarkerRole::Open`], `format_docx::schema::ruby`) and nowhere else: it is
//! read from them whenever somebody asks, as a content control is
//! ([`crate::content_control`]), so a save writes the bytes it read.

use crate::Paragraph;
use crate::content_control::{Head, is_phonetic_guide, wrapper_pairs};
use crate::font_size_bounds::{MAX_FONT_SIZE_PT, MIN_STORED_FONT_SIZE_PT};
use crate::html::{escape_attr_into, escape_text_into};
use crate::text_input::sanitize_input_text_lossy;
use std::ops::Range;

/// The most characters of a small text that are shown. What a file has beyond
/// them stays in the file.
pub const MOST_GUIDE_CHARS: usize = 400;

/// What ends every guide: the word, the guide and its run.
pub const CLOSE: &[u8] = b"</w:rubyBase></w:ruby></w:r>";

/// Where the small text and its word stand to each other (`ST_RubyAlign`,
/// §17.18.75): the narrower of the two within the width of the other.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum GuideAlign {
    #[default]
    Center,
    /// The room goes between the letters.
    DistributeLetter,
    /// The room goes between the letters, and half as much of it to each end.
    DistributeSpace,
    Left,
    Right,
    /// Beside the word, in text that runs from top to bottom. A line that
    /// runs across the page has no such place: it is centred there.
    RightVertical,
}

impl GuideAlign {
    /// All of them, by the names a file has for them.
    pub const NAMES: [(&'static str, Self); 6] = [
        ("center", Self::Center),
        ("distributeLetter", Self::DistributeLetter),
        ("distributeSpace", Self::DistributeSpace),
        ("left", Self::Left),
        ("right", Self::Right),
        ("rightVertical", Self::RightVertical),
    ];

    pub fn of_name(name: &str) -> Option<Self> {
        let named = Self::NAMES.iter().find(|(n, _)| *n == name);
        named.map(|&(_, align)| align)
    }

    pub fn name(self) -> &'static str {
        let own = Self::NAMES.iter().find(|&&(_, align)| align == self);
        own.map_or("center", |&(name, _)| name)
    }
}

/// A stretch of a small text that has one look.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct GuideRun {
    pub text: String,
    /// The bytes of its `<w:rPr>`, or none.
    pub rpr: Vec<u8>,
}

/// What a guide says.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct PhoneticGuide {
    /// The small text.
    pub runs: Vec<GuideRun>,
    pub align: GuideAlign,
    /// The size of the small letters (`w:hps`), where their own run says none.
    pub size_pt: Option<f32>,
    /// From the line the word stands on up to the one the small text stands on
    /// (`w:hpsRaise`).
    pub raise_pt: Option<f32>,
    /// The size of the word that the two are meant for (`w:hpsBaseText`).
    pub base_pt: Option<f32>,
    /// The language of the small text (`w:lid`).
    pub lang: Option<String>,
}

impl PhoneticGuide {
    /// The guide that begins with the bytes `open_xml` of a wrapper. `None`:
    /// they begin something else.
    pub fn read(open_xml: &[u8]) -> Option<Self> {
        if !is_phonetic_guide(open_xml) {
            return None;
        }
        let head = Head::of_field(open_xml);
        let ruby = head.child(0, b"ruby")?;
        let mut guide = PhoneticGuide {
            runs: small_text(&head, head.child(ruby, b"rt")),
            ..PhoneticGuide::default()
        };
        let Some(look) = head.child(ruby, b"rubyPr") else {
            return Some(guide);
        };
        for i in head.children(look) {
            let Some(said) = head.val(i) else { continue };
            match head.name(i) {
                b"rubyAlign" => guide.align = GuideAlign::of_name(said.trim()).unwrap_or_default(),
                b"hps" => guide.size_pt = font_size(&said),
                b"hpsBaseText" => guide.base_pt = font_size(&said),
                b"hpsRaise" => guide.raise_pt = half_points(&said),
                b"lid" if !said.trim().is_empty() => guide.lang = Some(said.trim().to_string()),
                _ => {}
            }
        }
        Some(guide)
    }

    /// The small text without its look.
    pub fn text(&self) -> String {
        self.runs.iter().map(|r| r.text.as_str()).collect()
    }

    /// `text` over a word of `word_pt` points, in the sizes Word writes for a
    /// guide it is asked for: the letters half as large, their foot a point
    /// under the size of the word.
    pub fn over(text: &str, word_pt: f32) -> Self {
        let half = |points: f32| (points * 2.0).floor() / 2.0;
        let shown = sanitize_input_text_lossy(text);
        let shown = shown
            .chars()
            .map(|c| if breaks_a_line(c) { ' ' } else { c });
        PhoneticGuide {
            runs: vec![GuideRun {
                text: shown.take(MOST_GUIDE_CHARS).collect(),
                rpr: Vec::new(),
            }],
            align: GuideAlign::Center,
            size_pt: Some(half(word_pt / 2.0).max(MIN_STORED_FONT_SIZE_PT)),
            raise_pt: Some(raise_of(word_pt)),
            base_pt: Some(half(word_pt).max(MIN_STORED_FONT_SIZE_PT)),
            lang: Some(language_of(text).into()),
        }
    }

    /// The bytes a wrapper with this guide begins with, which [`Self::read`]
    /// reads; [`CLOSE`] ends it. In a file every measure and the language are
    /// said.
    pub fn open_xml(&self) -> Vec<u8> {
        let given = Self::over("", self.base_pt.unwrap_or(10.0));
        let half_points = |own: Option<f32>, given: Option<f32>| {
            let pt = own.or(given).unwrap_or_default();
            (pt.clamp(0.0, MAX_FONT_SIZE_PT) * 2.0).round() as u32
        };
        let size = half_points(self.size_pt, given.size_pt);
        let mut out = format!(
            "<w:r><w:ruby><w:rubyPr><w:rubyAlign w:val=\"{}\"/><w:hps w:val=\"{size}\"/>\
             <w:hpsRaise w:val=\"{}\"/><w:hpsBaseText w:val=\"{}\"/><w:lid w:val=\"",
            self.align.name(),
            half_points(self.raise_pt, given.raise_pt),
            half_points(self.base_pt, given.base_pt),
        );
        let lang = self.lang.as_deref().unwrap_or(language_of(&self.text()));
        escape_attr_into(lang, &mut out);
        out.push_str("\"/></w:rubyPr><w:rt>");
        let mut out = out.into_bytes();
        for run in &self.runs {
            out.extend_from_slice(b"<w:r>");
            if run.rpr.is_empty() {
                let own =
                    format!("<w:rPr><w:sz w:val=\"{size}\"/><w:szCs w:val=\"{size}\"/></w:rPr>");
                out.extend_from_slice(own.as_bytes());
            } else {
                out.extend_from_slice(&run.rpr);
            }
            let mut text = String::from("<w:t xml:space=\"preserve\">");
            escape_text_into(&run.text, &mut text);
            text.push_str("</w:t></w:r>");
            out.extend_from_slice(text.as_bytes());
        }
        out.extend_from_slice(b"</w:rt><w:rubyBase>");
        out
    }
}

/// How far the foot of a small text stands over that of a word of `word_pt`
/// points, where nobody says it.
pub fn raise_of(word_pt: f32) -> f32 {
    (word_pt.floor() - 1.0).max(0.0)
}

/// The language a small text is in, as far as its letters say.
fn language_of(text: &str) -> &'static str {
    let of = |c: char| match c {
        '\u{3040}'..='\u{30FF}' | '\u{31F0}'..='\u{31FF}' => Some("ja-JP"),
        '\u{02EA}' | '\u{02EB}' | '\u{3100}'..='\u{312F}' | '\u{31A0}'..='\u{31BF}' => {
            Some("zh-TW")
        }
        '\u{1100}'..='\u{11FF}' | '\u{AC00}'..='\u{D7AF}' => Some("ko-KR"),
        '\u{0600}'..='\u{06FF}' | '\u{0750}'..='\u{077F}' => Some("ar-SA"),
        '\u{0590}'..='\u{05FF}' => Some("he-IL"),
        _ => None,
    };
    text.chars().find_map(of).unwrap_or("en-US")
}

/// An `ST_HpsMeasure` in points: a count of half points, or a number with its
/// unit.
fn half_points(said: &str) -> Option<f32> {
    let said = said.trim();
    let unit = said.find(|c: char| c.is_ascii_alphabetic());
    let (number, unit) = said.split_at(unit.unwrap_or(said.len()));
    let pt = match unit {
        "" => 0.5,
        "pt" => 1.0,
        "pc" | "pi" => 12.0,
        "in" => 72.0,
        "cm" => 72.0 / 2.54,
        "mm" => 72.0 / 25.4,
        _ => return None,
    };
    let pt = number.trim().parse::<f32>().ok()? * pt;
    (pt.is_finite() && pt >= 0.0).then_some(pt.min(MAX_FONT_SIZE_PT))
}

/// The same for letters. No size is no wish.
fn font_size(said: &str) -> Option<f32> {
    half_points(said).filter(|&pt| pt >= MIN_STORED_FONT_SIZE_PT)
}

/// The text of the element `rt` of `head`, but for what is deleted there.
///
/// One pass over the elements: each knows the one around it, which stands in
/// front of it, so the work grows with the bytes and not with their nesting.
fn small_text(head: &Head<'_>, rt: Option<usize>) -> Vec<GuideRun> {
    /// What an element is for its children.
    #[derive(Clone, Copy)]
    enum Within {
        /// Nothing in it is shown.
        Nothing,
        /// The small text, or what stands around some of its runs.
        Text,
        Run(usize),
    }
    let mut runs: Vec<GuideRun> = Vec::new();
    let Some(rt) = rt else { return runs };
    let mut room = MOST_GUIDE_CHARS;
    let mut within = vec![Within::Nothing; rt];
    within.push(Within::Text);
    for i in rt + 1..head.nodes.len() {
        if room == 0 {
            break;
        }
        let around = head.nodes[i].parent.map_or(Within::Nothing, |p| within[p]);
        let mut show = |run: usize, text: &str| {
            for c in text.chars().take(room) {
                runs[run].text.push(if breaks_a_line(c) { ' ' } else { c });
                room -= 1;
            }
        };
        within.push(match (around, head.name(i)) {
            (Within::Text, b"r") => {
                runs.push(GuideRun::default());
                Within::Run(runs.len() - 1)
            }
            (Within::Text, b"del" | b"moveFrom" | b"Fallback") => Within::Nothing,
            (Within::Text, _) => Within::Text,
            (Within::Run(run), name) => {
                match name {
                    b"rPr" => runs[run].rpr = head.bytes(i).to_vec(),
                    /* Struck out together with its word. */
                    b"t" | b"delText" => show(run, &head.text(i)),
                    b"tab" | b"br" | b"cr" => show(run, " "),
                    b"noBreakHyphen" => show(run, "\u{2011}"),
                    _ => {}
                }
                Within::Nothing
            }
            (Within::Nothing, _) => Within::Nothing,
        });
    }
    runs.retain(|r| !r.text.is_empty());
    runs
}

/// A character that a small text, one line without objects, has no room for.
fn breaks_a_line(c: char) -> bool {
    c.is_control() || matches!(c, '\u{2028}' | '\u{2029}' | '\u{FFFC}')
}

impl Paragraph {
    /// Where a word of this paragraph has a guide, with the bytes that begin
    /// it ([`PhoneticGuide::read`]), in the order of the words. A guide inside
    /// the word of another, which no schema allows, is not one of them, and
    /// where the text has moved away under the offsets there is none.
    pub fn guided_words(&self) -> Vec<(Range<u32>, &[u8])> {
        let markup = self.source_markup.as_deref();
        let Some(markup) = markup.filter(|m| m.offsets_valid(self.text.len())) else {
            return Vec::new();
        };
        let markers = &markup.markers;
        if !markers.iter().any(|mk| mk.begins_a_guide()) {
            return Vec::new();
        }
        let mut words: Vec<(Range<u32>, &[u8])> = wrapper_pairs(markers)
            .into_iter()
            .filter(|&(o, c)| markers[o].begins_a_guide() && markers[o].at < markers[c].at)
            .map(|(o, c)| (markers[o].at..markers[c].at, &markers[o].xml[..]))
            .collect();
        /* The widest first where several begin. */
        words.sort_by_key(|(word, _)| (word.start, std::cmp::Reverse(word.end)));
        let mut end = 0;
        words.retain(|(word, _)| {
            let free = word.start >= end;
            end = end.max(word.end);
            free
        });
        words
    }
}

#[cfg(test)]
#[path = "phonetic_guide_tests.rs"]
mod tests;
