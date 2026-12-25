//! Issue #806 — the pictures of a text copied in Word.
//!
//! Word puts a text on the clipboard as HTML, whose `<img>` name files of its
//! own computer that no web page can read, and as RTF, which holds the pictures.
//! [`RtfPictures`] reads them out of it, and [`RtfPictures::for_html`] gives
//! them to the places the HTML has for them. Nothing else of the RTF is read:
//! the text is the HTML's.
//!
//! RTF (Microsoft's "Rich Text Format Specification", 1.9.1) is groups in
//! braces, control words behind a backslash and text. The group `\pict` is a
//! picture: its text is the file in hexadecimal, or raw behind `\bin`. The same
//! picture may stand there twice, for readers of different age: what is there
//! for the old ones (`\nonshppict`, `\shprslt`) is passed over, and so is every
//! `\*` group whose word is not known here, as the specification asks.
//!
//! The RTF comes in pieces of any size ([`RtfPictures::feed`]) and is not kept.
//! It is untrusted: how deep its groups are, how many pictures it has and how
//! much they weigh is bounded, and what is over a bound is left out.

use crate::html::{BroughtPicture, css_length_to_twips, extract_attr, names_a_file};
use crate::html_css::value_of;
use crate::html_tags::{attr, next_tag};
use crate::media::sniff_image_type;
use crate::{ImageBlob, ImageCrop, ImageFraming};

/// Groups in groups; what is deeper is passed over.
const MAX_DEPTH: usize = 200;
/// Pictures read, and places looked at, of one copy.
const MAX_PICTURES: usize = 1000;
/// Letters of a control word, as the specification has it.
const MAX_WORD: usize = 32;

/// What a group holds.
#[derive(Clone, Copy, PartialEq)]
enum Kind {
    /// Text, and groups that may hold pictures.
    Text,
    /// Nothing that counts.
    Other,
    /// A picture.
    Picture,
    /// A property of a shape: its name and its value.
    Property,
    /// The name of one.
    Name,
    /// A footnote: the HTML has them behind the text.
    Note,
}

struct Group {
    kind: Kind,
    /// Nothing has said yet what it is.
    new: bool,
    /// It began with `\*`.
    optional: bool,
}

/// Between which bytes of the RTF the reader is.
enum State {
    Text,
    /// Behind a backslash.
    Escape,
    /// In the letters of a control word, or in the number behind them.
    Word,
    Number,
    /// In the two digits of `\'hh`.
    Character(u8),
    /// In the raw bytes behind `\bin`.
    Raw(usize),
}

/// A picture of the RTF, or a drawing with none to take: it has a place too.
#[derive(Default)]
struct Found {
    data: Vec<u8>,
    /// More than a picture may weigh.
    too_large: bool,
    /// `\wmetafile`: a drawing without the header a file of its own has.
    bare: bool,
    /// Width and height before it is cut and scaled, in twips.
    goal: [i64; 2],
    /// Per cent.
    scale: [Option<i64>; 2],
    /// Twips cut off: left, top, right, bottom.
    cut: [i64; 4],
    /// The size on the page a floating picture's frame says, in twips.
    frame: Option<[i64; 2]>,
}

impl Found {
    /// Its size on the page, in twips.
    fn size(&self) -> Option<[i64; 2]> {
        let side = |i: usize| {
            let seen = self.goal[i] - self.cut[i] - self.cut[i + 2];
            seen.saturating_mul(self.scale[i].unwrap_or(100)) / 100
        };
        let own = [side(0), side(1)];
        self.frame.or(Some(own)).filter(|s| s[0] > 0 && s[1] > 0)
    }

    /// How it sits in its frame, if not whole.
    fn framing(&self) -> Option<ImageFraming> {
        let part = |i: usize| {
            let of = self.goal[i % 2].max(1);
            ImageCrop::clamp_edge(self.cut[i].saturating_mul(100_000) / of)
        };
        let crop = ImageCrop {
            left: part(0),
            top: part(1),
            right: part(2),
            bottom: part(3),
        };
        (!crop.is_none() && crop.window().is_some()).then(|| ImageFraming {
            crop,
            ..ImageFraming::default()
        })
    }

    /// The file, `None` for what is none this editor knows.
    fn file(&self) -> Option<ImageBlob> {
        let mut data = self.data.clone();
        if self.bare && sniff_image_type(&data) == Some("image/x-wmf") {
            let head = placeable_header(self.goal);
            data.splice(0..0, head);
        }
        Some(ImageBlob {
            content_type: sniff_image_type(&data)?.to_owned(),
            data: data.into(),
        })
    }
}

/// The header a metafile has in a file of its own ([MS-WMF] 2.3.2.3): how
/// large the drawing is.
fn placeable_header(goal: [i64; 2]) -> Vec<u8> {
    const UNITS_PER_INCH: u16 = 1440;
    let [w, h] = goal.map(|side| i16::try_from(side).unwrap_or(i16::MAX) as u16);
    let words = [0xcdd7, 0x9ac6, 0, 0, 0, w, h, UNITS_PER_INCH, 0, 0];
    let sum = words.iter().fold(0, |sum, word| sum ^ word);
    let all = words.into_iter().chain([sum]);
    all.flat_map(u16::to_le_bytes).collect()
}

/// Reads the pictures out of an RTF (module docs).
pub struct RtfPictures {
    /// The most bytes of one picture, and how many are left for all.
    most: usize,
    room: usize,
    state: State,
    word: Vec<u8>,
    number: Option<i64>,
    minus: bool,
    groups: Vec<Group>,
    /// Groups that are open in one that does not count.
    passed: usize,
    /// The first digit of a byte.
    digit: Option<u8>,
    reading: Option<Found>,
    found: Vec<Found>,
    in_notes: Vec<Found>,
    /// The property of a shape that is being read.
    property: Vec<u8>,
    /// Where the frame of a floating picture is: left, top, right, bottom.
    frame: [Option<i64>; 4],
}

impl RtfPictures {
    /// `most` bytes at most of one picture, `room` of all of them.
    pub fn new(most: usize, room: usize) -> Self {
        RtfPictures {
            most,
            room,
            state: State::Text,
            word: Vec::new(),
            number: None,
            minus: false,
            groups: Vec::new(),
            passed: 0,
            digit: None,
            reading: None,
            found: Vec::new(),
            in_notes: Vec::new(),
            property: Vec::new(),
            frame: [None; 4],
        }
    }

    /// Read the next piece of the RTF.
    pub fn feed(&mut self, rtf: &[u8]) {
        let mut rest = rtf;
        while let Some((&byte, behind)) = rest.split_first() {
            if let State::Raw(left) = self.state {
                let now = left.min(rest.len());
                let (raw, behind) = rest.split_at(now);
                self.take(raw);
                self.state = match left - now {
                    0 => State::Text,
                    left => State::Raw(left),
                };
                rest = behind;
                continue;
            }
            if let State::Text = self.state {
                let sign = |b: &u8| matches!(b, b'{' | b'}' | b'\\');
                let (text, behind) =
                    rest.split_at(rest.iter().position(sign).unwrap_or(rest.len()));
                if !text.is_empty() {
                    self.text(text);
                    rest = behind;
                    continue;
                }
            }
            /* A byte that ends a word may begin the next thing. */
            if self.step(byte) {
                rest = behind;
            }
        }
    }

    /// Read `byte`; `false`: it is still to be read.
    fn step(&mut self, byte: u8) -> bool {
        match self.state {
            State::Text => match byte {
                b'{' => self.open(),
                b'}' => self.close(),
                _ => self.state = State::Escape,
            },
            State::Escape => {
                self.state = State::Text;
                match byte {
                    b'a'..=b'z' | b'A'..=b'Z' => {
                        self.word.clear();
                        self.word.push(byte);
                        (self.number, self.minus) = (None, false);
                        self.state = State::Word;
                    }
                    b'\'' => self.state = State::Character(2),
                    b'*' => {
                        if let Some(group) = self.groups.last_mut().filter(|g| g.new) {
                            group.optional = true;
                        }
                    }
                    _ => {}
                }
            }
            State::Word => match byte {
                b'a'..=b'z' | b'A'..=b'Z' => {
                    if self.word.len() <= MAX_WORD {
                        self.word.push(byte);
                    }
                }
                b'-' => (self.minus, self.state) = (true, State::Number),
                b'0'..=b'9' => {
                    self.state = State::Number;
                    return false;
                }
                _ => return self.end_word(byte),
            },
            State::Number => match byte {
                b'0'..=b'9' => {
                    let so_far = self.number.unwrap_or(0);
                    let digit = i64::from(byte - b'0');
                    self.number = Some(so_far.saturating_mul(10).saturating_add(digit));
                }
                _ => return self.end_word(byte),
            },
            State::Character(left) => {
                self.state = match left {
                    2 => State::Character(1),
                    _ => State::Text,
                }
            }
            State::Raw(_) => {}
        }
        true
    }

    /// The control word that ends in front of `byte`; a space belongs to it.
    fn end_word(&mut self, byte: u8) -> bool {
        self.state = State::Text;
        let number = self.number.take().map(|n| if self.minus { -n } else { n });
        let word = std::mem::take(&mut self.word);
        if word == b"bin" {
            let count = usize::try_from(number.unwrap_or(0)).unwrap_or(0);
            if count > 0 {
                self.state = State::Raw(count);
            }
        } else if self.passed == 0 {
            self.control(&word, number);
        }
        self.word = word;
        byte == b' '
    }

    fn open(&mut self) {
        let closed = self.groups.last().is_some_and(|g| g.kind == Kind::Other);
        if self.passed > 0 || closed || self.groups.len() >= MAX_DEPTH {
            self.passed += 1;
            return;
        }
        self.groups.push(Group {
            kind: Kind::Text,
            new: true,
            optional: false,
        });
    }

    fn close(&mut self) {
        if self.passed > 0 {
            self.passed -= 1;
            return;
        }
        match self.groups.pop().map(|group| group.kind) {
            Some(Kind::Picture) => {
                self.digit = None;
                if let Some(found) = self.reading.take() {
                    self.keep(found);
                }
            }
            /* What comes behind it is no value of it. */
            Some(Kind::Property) => self.property.clear(),
            _ => {}
        }
    }

    fn keep(&mut self, found: Found) {
        let in_a_note = self.groups.iter().any(|g| g.kind == Kind::Note);
        if self.found.len() + self.in_notes.len() < MAX_PICTURES {
            match in_a_note {
                true => self.in_notes.push(found),
                false => self.found.push(found),
            }
        }
    }

    fn kind(&self) -> Kind {
        self.groups.last().map_or(Kind::Other, |g| g.kind)
    }

    fn text(&mut self, text: &[u8]) {
        if self.passed > 0 {
            return;
        }
        match self.kind() {
            Kind::Picture => {
                let mut bytes = Vec::with_capacity(text.len() / 2 + 1);
                for digit in text.iter().filter_map(|b| char::from(*b).to_digit(16)) {
                    match self.digit.take() {
                        None => self.digit = Some(digit as u8),
                        Some(high) => bytes.push(high << 4 | digit as u8),
                    }
                }
                self.take(&bytes);
            }
            Kind::Name => {
                let room = MAX_WORD.saturating_sub(self.property.len());
                self.property.extend(text.iter().take(room));
            }
            _ => {}
        }
    }

    /// `bytes` of the picture that is being read.
    fn take(&mut self, bytes: &[u8]) {
        let of_a_picture = self.passed == 0 && self.kind() == Kind::Picture;
        let Some(picture) = self.reading.as_mut().filter(|_| of_a_picture) else {
            return;
        };
        if picture.too_large {
            return;
        }
        if bytes.len() > self.room || picture.data.len() + bytes.len() > self.most {
            picture.too_large = true;
            self.room += picture.data.len();
            picture.data = Vec::new();
            return;
        }
        self.room -= bytes.len();
        picture.data.extend_from_slice(bytes);
    }

    fn control(&mut self, word: &[u8], number: Option<i64>) {
        let named = self.property.as_slice() == b"pib";
        let Some(group) = self.groups.last_mut() else {
            return;
        };
        if group.new {
            group.new = false;
            group.kind = match word {
                b"pict" => Kind::Picture,
                b"footnote" => Kind::Note,
                b"sp" => Kind::Property,
                b"sn" => Kind::Name,
                /* Of a shape's properties only the picture it is. */
                b"sv" if !named => Kind::Other,
                b"shppict" | b"shpinst" | b"sv" => Kind::Text,
                b"nonshppict" | b"shprslt" | b"shpgrp" | b"fonttbl" | b"colortbl"
                | b"stylesheet" | b"info" | b"header" | b"headerl" | b"headerr" | b"headerf"
                | b"footer" | b"footerl" | b"footerr" | b"footerf" => Kind::Other,
                _ if group.optional => Kind::Other,
                _ => Kind::Text,
            };
            match word {
                b"pict" => {
                    self.reading = Some(Found {
                        frame: self.framed(),
                        ..Found::default()
                    });
                }
                b"sp" | b"sn" => self.property.clear(),
                b"shpinst" => self.frame = [None; 4],
                /* A drawing of several shapes is one picture in the HTML. */
                b"shpgrp" => self.keep(Found::default()),
                _ => {}
            }
            return;
        }
        let number = number.unwrap_or(0).clamp(-100_000, 1_000_000);
        if let (Kind::Picture, Some(picture)) = (group.kind, self.reading.as_mut()) {
            match word {
                b"picwgoal" => picture.goal[0] = number,
                b"pichgoal" => picture.goal[1] = number,
                b"picscalex" => picture.scale[0] = Some(number),
                b"picscaley" => picture.scale[1] = Some(number),
                b"piccropl" => picture.cut[0] = number,
                b"piccropt" => picture.cut[1] = number,
                b"piccropr" => picture.cut[2] = number,
                b"piccropb" => picture.cut[3] = number,
                b"wmetafile" => picture.bare = true,
                _ => {}
            }
            return;
        }
        match word {
            b"shpleft" => self.frame[0] = Some(number),
            b"shptop" => self.frame[1] = Some(number),
            b"shpright" => self.frame[2] = Some(number),
            b"shpbottom" => self.frame[3] = Some(number),
            _ => {}
        }
    }

    /// The size of the frame the picture that begins here is in: it is the
    /// value of a property of a shape.
    fn framed(&self) -> Option<[i64; 2]> {
        if self.property.as_slice() != b"pib" {
            return None;
        }
        let [left, top, right, bottom] = self.frame;
        Some([right? - left?, bottom? - top?])
    }
}

/// A picture of the HTML: the file it names, if no page can read it, and its
/// size on the page, in twips.
struct Place {
    file: Option<String>,
    size: Option<[i64; 2]>,
}

fn places(html: &str) -> Vec<Place> {
    let mut out = Vec::new();
    let mut at = 0;
    while let Some(tag) = next_tag(html, at) {
        at = tag.after;
        if tag.end || tag.name != "img" {
            continue;
        }
        if out.len() == MAX_PICTURES {
            break;
        }
        let css = attr(tag.body, "style").unwrap_or_default();
        let side = |name: &str| {
            let said = value_of(&css, name).and_then(css_length_to_twips);
            let said = said.or_else(|| css_length_to_twips(&attr(tag.body, name)?));
            said.map(i64::from).filter(|side| *side > 0)
        };
        let file = extract_attr(tag.body, "src").filter(|src| names_a_file(src));
        let size = side("width").zip(side("height"));
        out.push(Place {
            file,
            size: size.map(|(w, h)| [w, h]),
        });
    }
    out
}

/// Whether both are of one size, as far as they say: the HTML counts in whole
/// pixels, the RTF in whole per cent.
fn alike(place: &Place, picture: &Found) -> bool {
    let (Some(a), Some(b)) = (place.size, picture.size()) else {
        return true;
    };
    a.iter()
        .zip(b)
        .all(|(a, b)| (a - b).abs() <= 40.max(a / 25))
}

/// Which of the `pictures` each of the `places` shows. Both are in the order of
/// the text: as many of the one as of the other belong together one by one.
/// Else the sizes decide, and only where there is one way to see it.
fn matched(places: &[Place], pictures: &[Found]) -> Vec<Option<usize>> {
    let (n, m) = (places.len(), pictures.len());
    if n == m && places.iter().zip(pictures).all(|(a, b)| alike(a, b)) {
        return (0..n).map(Some).collect();
    }
    /* The most pairs in order there are behind place i and picture j. */
    let mut most = vec![0u16; (n + 1) * (m + 1)];
    let at = |i: usize, j: usize| i * (m + 1) + j;
    for i in (0..n).rev() {
        for j in (0..m).rev() {
            let pair = most[at(i + 1, j + 1)] + 1;
            let without = most[at(i + 1, j)].max(most[at(i, j + 1)]);
            most[at(i, j)] = match alike(&places[i], &pictures[j]) {
                true => pair.max(without),
                false => without,
            };
        }
    }
    /* The way that takes every picture as early as it can, and the one that
    takes it as late as it can. */
    let way = |late: bool| {
        let mut out = vec![None; n];
        let (mut i, mut j) = (0, 0);
        while i < n && j < m {
            let here = most[at(i, j)];
            let pairs = alike(&places[i], &pictures[j]) && most[at(i + 1, j + 1)] + 1 == here;
            let waits = most[at(i, j + 1)] == here || most[at(i + 1, j)] == here;
            if pairs && !(late && waits) {
                out[i] = Some(j);
                (i, j) = (i + 1, j + 1);
            } else if most[at(i, j + 1)] == here {
                j += 1;
            } else {
                i += 1;
            }
        }
        out
    };
    let early = way(false).into_iter();
    let sure = early.zip(way(true));
    sure.map(|(a, b)| a.filter(|a| b == Some(*a))).collect()
}

impl RtfPictures {
    /// The pictures for the places in `html` that name a file no page can read,
    /// each by the name it has there.
    pub fn for_html(mut self, html: &str) -> Vec<BroughtPicture> {
        self.found.append(&mut self.in_notes);
        let places = places(html);
        let matched = matched(&places, &self.found);
        let mut out: Vec<BroughtPicture> = Vec::new();
        for (place, picture) in places.into_iter().zip(matched) {
            let (Some(name), Some(picture)) = (place.file, picture) else {
                continue;
            };
            if out.iter().any(|p| p.name == name) {
                continue;
            }
            if let Some(blob) = self.found[picture].file() {
                out.push(BroughtPicture {
                    name,
                    fingerprint: None,
                    framing: self.found[picture].framing(),
                    blob,
                });
            }
        }
        out
    }
}

#[cfg(test)]
#[path = "rtf_pictures_tests.rs"]
mod tests;
