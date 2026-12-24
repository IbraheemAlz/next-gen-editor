//! Issue #1304 - the look of one shape or text box is changed in its own
//! bytes: fill, outline, inner margins, "Resize shape to fit text".
//!
//! A file says far more of a shape than the typed model holds: its style, its
//! effects, the theme colours it names. So a change writes only the elements
//! it is about: the fill in `<wps:spPr>`, the paint, the width and the dashes
//! of its `<a:ln>` with the room it needs (`<wp:effectExtent>`, issue #1447),
//! attributes of `<wps:bodyPr>`. In an
//! `<mc:AlternateContent>` every branch that can says the same (Word 2007
//! reads the VML one), and what is VML alone is changed there. An object
//! without source bytes (made here, or read from a `.doc`) gets its markup
//! first, so there is ONE way for all of them.
//!
//! The view (`engine::Drawing`, `TextBoxStory`) is read back from the new
//! bytes: the page shows what the file says when it is opened again.

use core::ops::Range;
use std::collections::HashMap;
use std::sync::Arc;

use engine::drawing::{
    Drawing, OnResize, Shape, ShapeFill, ShapeFrame, ShapeGeometry, ShapeLine, ShapeLineCap, Turns,
};
use engine::theme_palette::palette_color;
use engine::{
    DocumentTheme, DocumentTree, FloatAnchor, InlineKind, InlineObject, ShapeOutline, TextBoxStory,
};

use crate::parts::shape::is_plain_box;
use crate::parts::shape_color::{ShapeTheme, capped, preset_dash};
use crate::parts::shape_tree::{self, Node};
use crate::parts::{shape_vml, textbox};
use crate::schema::drawing_patch::{Edits, taken, trimmed};
use crate::schema::drawing_places::{attr, with_attr, without_attr};
use crate::schema::effect_extent::with_outline;
use crate::schema::mce::branches;
use crate::schema::vml_patch::{Style, Tag, escaped, is_vml, length};
use crate::writer::{drawing_xml, is_connector};

/// The width of a line nobody gave one (ECMA-376 part 1, 20.1.2.2.24).
const LINE_EMU: i64 = 9_525;

const BLACK: Ink = Ink {
    rgb: [0, 0, 0],
    place: None,
};

/// A colour picked for a fill or an outline.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Ink {
    pub rgb: [u8; 3],
    /// Its place in the palette of a document with a theme (the column, and
    /// how many percent lighter or darker): the file names the theme's colour.
    pub place: Option<(usize, i8)>,
}

impl Ink {
    pub fn of_palette(theme: Option<&DocumentTheme>, slot: usize, percent: i8) -> Self {
        let (rgb, named) = palette_color(theme, slot, percent);
        Ink {
            rgb,
            place: named.map(|_| (slot.min(SCHEME.len() - 1), percent)),
        }
    }

    fn rgba(self) -> [u8; 4] {
        let [r, g, b] = self.rgb;
        [r, g, b, u8::MAX]
    }
}

/// The palette's columns (`theme_palette::PALETTE_SLOTS`) as DrawingML names
/// them.
const SCHEME: [&str; 10] = [
    "bg1", "tx1", "bg2", "tx2", "accent1", "accent2", "accent3", "accent4", "accent5", "accent6",
];

/// The kinds of line Word's "Dashes" list offers.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LineDash {
    Solid,
    RoundDot,
    SquareDot,
    Dash,
    DashDot,
    LongDash,
    LongDashDot,
    LongDashDotDot,
}

/// What DrawingML and VML call them. A round dot is a square one drawn with
/// round caps.
const DASHES: [(LineDash, &str, &str); 7] = [
    (LineDash::RoundDot, "sysDot", "1 1"),
    (LineDash::SquareDot, "sysDash", "3 1"),
    (LineDash::Dash, "dash", "dash"),
    (LineDash::DashDot, "dashDot", "dashDot"),
    (LineDash::LongDash, "lgDash", "longDash"),
    (LineDash::LongDashDot, "lgDashDot", "longDashDot"),
    (LineDash::LongDashDotDot, "lgDashDotDot", "longDashDotDot"),
];

impl LineDash {
    /// `None` for a pattern of another kind.
    fn of(line: &ShapeLine) -> Option<Self> {
        if line.dash.is_empty() {
            return Some(LineDash::Solid);
        }
        let round = line.cap == ShapeLineCap::Round;
        let is = |(kind, name, _): &&(LineDash, &str, &str)| {
            (*kind == LineDash::RoundDot) == round
                && preset_dash(name).is_some_and(|d| capped(d, line.cap) == line.dash)
        };
        DASHES.iter().find(is).map(|(kind, ..)| *kind)
    }

    fn names(self) -> Option<(&'static str, &'static str)> {
        let row = DASHES.iter().find(|(kind, ..)| *kind == self)?;
        Some((row.1, row.2))
    }
}

/// How high a text box is: as its text, or fixed.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BoxFit {
    ToText,
    Fixed { height_emu: i64 },
}

/// What is to change; `None` leaves a thing as it is.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct ShapeLookChange {
    /// `Some(None)` = no fill.
    pub fill: Option<Option<Ink>>,
    /// `Some(None)` = no outline.
    pub outline: Option<Option<Ink>>,
    pub width_emu: Option<i64>,
    pub dash: Option<LineDash>,
    /// Between the edge and the text: left, top, right, bottom.
    pub insets_emu: Option<[i64; 4]>,
    pub fit: Option<BoxFit>,
}

/// What a shape or text box looks like, as the tools show it.
#[derive(Debug, Clone, PartialEq)]
pub struct ShapeLook {
    /// `false` for a line: it has no inside.
    pub can_fill: bool,
    pub filled: bool,
    /// The one colour of the fill; `None` for a gradient or a picture too.
    pub fill: Option<[u8; 4]>,
    pub outlined: bool,
    pub outline: Option<[u8; 4]>,
    pub width_emu: i64,
    /// `None` = a pattern the tools do not offer.
    pub dash: Option<LineDash>,
    /// Left, top, right, bottom; `None` for a shape without a text of its own.
    pub insets_emu: Option<[i64; 4]>,
    /// `None` where the height cannot follow the text.
    pub fits_text: Option<bool>,
}

/// The colours and styles the shapes of a document name.
pub struct LookTheme {
    pub(crate) shapes: ShapeTheme,
    /// It has a theme: a shape may name a colour of it.
    pub(crate) is_there: bool,
}

impl LookTheme {
    /// `doc` is the document itself, not one of its stories.
    pub fn of(doc: &DocumentTree) -> Self {
        let part = doc.source_package.as_deref().and_then(|p| {
            p.entries
                .iter()
                .find(|e| e.name.starts_with("word/theme/") && e.name.ends_with(".xml"))
        });
        LookTheme {
            shapes: ShapeTheme::read(doc.theme.as_deref(), part.map(|e| e.data.as_slice())),
            is_there: doc.theme.is_some(),
        }
    }
}

/// The paint of the one shape `io` is; `None` for everything else (a picture,
/// a group, a chart, SmartArt).
fn painted(io: &InlineObject) -> Option<(ShapeFill, Option<ShapeLine>)> {
    let solid = |c: Option<[u8; 4]>| c.map_or(ShapeFill::None, ShapeFill::Solid);
    match (&io.kind, io.drawing.as_deref()) {
        (InlineKind::TextBox { .. }, Some(d)) => alone(d),
        (InlineKind::Image { rel_id, .. }, Some(d)) if rel_id.is_empty() => alone(d),
        (InlineKind::TextBox { story, .. }, None) => {
            let line = story.outline.map(|o| ShapeLine {
                width_emu: o.width_emu,
                paint: ShapeFill::Solid(o.color),
                ..Default::default()
            });
            Some((solid(story.fill), line))
        }
        _ => None,
    }
}

fn alone(d: &Drawing) -> Option<(ShapeFill, Option<ShapeLine>)> {
    let whole =
        d.unsupported.is_none() && d.on_resize == OnResize::Stretch && d.turns == Turns::AsDrawn;
    let shape = d.lone_shape().filter(|_| whole)?;
    Some((shape.fill.clone(), shape.line.clone()))
}

fn solid(paint: &ShapeFill) -> Option<[u8; 4]> {
    match paint {
        ShapeFill::Solid(c) => Some(*c),
        _ => None,
    }
}

/// The lines of its text run across the box: only then can its height follow
/// the text.
fn text_lies_across(story: &TextBoxStory) -> bool {
    let Some(src) = story.source_xml.as_deref() else {
        return true;
    };
    let turned = |tag: &str| attr(tag, "vert").is_some_and(|v| v != "horz");
    let body = src.find(":bodyPr").and_then(|at| {
        let from = src.get(..at)?.rfind('<')?;
        src.get(from..from + src.get(from..)?.find('>')? + 1)
    });
    !body.is_some_and(turned) && !src.contains("layout-flow:vertical")
}

/// What the tools show of `io`; `None` for an object that is not one shape.
pub fn look_of(io: &InlineObject) -> Option<ShapeLook> {
    let (fill, line) = painted(io)?;
    let shape = io.drawing.as_deref().and_then(Drawing::lone_shape);
    let story = match &io.kind {
        InlineKind::TextBox { story, .. } => Some(story),
        _ => None,
    };
    Some(ShapeLook {
        can_fill: !shape.is_some_and(|s| is_connector(&s.geometry)),
        filled: fill != ShapeFill::None,
        fill: solid(&fill),
        outlined: line.is_some(),
        outline: line.as_ref().and_then(|l| solid(&l.paint)),
        width_emu: line.as_ref().map_or(LINE_EMU, |l| l.width_emu),
        dash: line.as_ref().map_or(Some(LineDash::Solid), LineDash::of),
        insets_emu: story.map(|s| {
            [
                s.inset_left_emu,
                s.inset_top_emu,
                s.inset_right_emu,
                s.inset_bottom_emu,
            ]
        }),
        fits_text: story.filter(|s| text_lies_across(s)).map(|s| s.auto_fit),
    })
}

impl ShapeLook {
    /// The width of the outline that is drawn; 0 = none.
    fn line_emu(&self) -> i64 {
        if self.outlined { self.width_emu } else { 0 }
    }
}

impl ShapeLookChange {
    fn refusal(&self, look: &ShapeLook) -> Option<&'static str> {
        if self.fill.is_some() && !look.can_fill {
            return Some("a line has no fill");
        }
        if self.insets_emu.is_some() && look.insets_emu.is_none() {
            return Some("only a text box has margins around its text");
        }
        if self.fit.is_some() && look.fits_text.is_none() {
            return Some("the height of this object cannot follow its text");
        }
        None
    }

    /// Without what `look` says already.
    fn new_in(&self, look: &ShapeLook) -> Self {
        let same = |ink: &Option<Ink>, painted: bool, now: Option<[u8; 4]>| match ink {
            None => !painted,
            /* A theme's colour may stand where its value stood. */
            Some(ink) => ink.place.is_none() && now == Some(ink.rgba()),
        };
        let fits = |fit: &BoxFit| look.fits_text == Some(*fit == BoxFit::ToText);
        ShapeLookChange {
            fill: self.fill.filter(|i| !same(i, look.filled, look.fill)),
            outline: self
                .outline
                .filter(|i| !same(i, look.outlined, look.outline)),
            width_emu: self
                .width_emu
                .filter(|w| !(look.outlined && *w == look.width_emu)),
            dash: self
                .dash
                .filter(|d| !(look.outlined && Some(*d) == look.dash)),
            insets_emu: self.insets_emu.filter(|i| Some(*i) != look.insets_emu),
            fit: self.fit.filter(|f| !fits(f)),
        }
    }

    fn of_the_line(&self) -> bool {
        self.outline.is_some() || self.width_emu.is_some() || self.dash.is_some()
    }

    fn of_the_text(&self) -> bool {
        self.insets_emu.is_some() || self.fit.is_some()
    }
}

/// `io` with the change made; `Ok(None)` when it looks like that already.
pub fn with_look(
    io: &InlineObject,
    change: &ShapeLookChange,
    theme: &LookTheme,
) -> Result<Option<InlineObject>, &'static str> {
    const NOT_ONE: &str = "only one shape or one text box can be filled and outlined";
    let look = look_of(io).ok_or(NOT_ONE)?;
    if let Some(why) = change.refusal(&look) {
        return Err(why);
    }
    let change = change.new_in(&look);
    if change == ShapeLookChange::default() {
        return Ok(None);
    }
    const UNREADABLE: &str = "the file describes this object in a way that cannot be changed here";
    let old = markup(io).ok_or(UNREADABLE)?;
    let new = rewritten(&old, &change, &look).ok_or(UNREADABLE)?;
    if new == old {
        return Ok(None);
    }
    let mut out = io.clone();
    /* The bytes made for an object name it. So does the view from now on, or a
    save takes them for another's and leaves out how it was moved since. */
    if !has_source(io)
        && let Some(anchor) = out.anchor.as_deref_mut()
    {
        anchor.doc_pr_xml = Some(io.doc_pr_xml().into_owned());
    }
    let new = match change.of_the_line() {
        true => {
            /* How wide the line is now may be the word of a style. */
            let mut seen = out.clone();
            read_back(&mut seen, new.clone(), &change, theme).ok_or(UNREADABLE)?;
            let now = look_of(&seen).ok_or(NOT_ONE)?;
            with_room(new, look.line_emu(), now.line_emu()).ok_or(UNREADABLE)?
        }
        false => new,
    };
    read_back(&mut out, new, &change, theme).ok_or(UNREADABLE)?;
    Ok(Some(out))
}

/* ------------------------------------------------------------------ */
/* The bytes                                                           */
/* ------------------------------------------------------------------ */

/// Issue #1447 - `src` asking for the room of an outline that was `was` EMU
/// wide and is `now` wide; VML has no word for it.
fn with_room(src: String, was: i64, now: i64) -> Option<String> {
    each_branch(&src, &|one| {
        Some(with_outline(one, was, now).unwrap_or_else(|| one.to_string()))
    })
}

/// A rectangle as large as the box, for the shape of a text box that is one.
fn plain_box(size: (i64, i64), story: &TextBoxStory) -> Drawing {
    let (width_emu, height_emu) = size;
    Drawing {
        width_emu,
        height_emu,
        shapes: vec![Shape {
            frame: ShapeFrame {
                width_emu,
                height_emu,
                ..Default::default()
            },
            geometry: ShapeGeometry::preset("rect"),
            fill: story.fill.map_or(ShapeFill::None, ShapeFill::Solid),
            line: story.outline.map(|o| ShapeLine {
                width_emu: o.width_emu,
                paint: ShapeFill::Solid(o.color),
                ..Default::default()
            }),
            own_story: true,
            ..Default::default()
        }],
        ..Default::default()
    }
}

/// `true` for an object that has bytes of its own.
fn has_source(io: &InlineObject) -> bool {
    match &io.kind {
        InlineKind::TextBox { story, .. } => story.source_xml.is_some(),
        _ => io.source_xml.is_some(),
    }
}

/// The source bytes of `io`, else the ones a save would write; the text of a
/// box is put in by the save.
pub(crate) fn markup(io: &InlineObject) -> Option<String> {
    let (size, story) = match &io.kind {
        InlineKind::Image {
            width_emu,
            height_emu,
            ..
        } => {
            if let Some(src) = &io.source_xml {
                return String::from_utf8(src.clone()).ok();
            }
            ((*width_emu, *height_emu), None)
        }
        InlineKind::TextBox {
            width_emu,
            height_emu,
            story,
        } => {
            if let Some(src) = &story.source_xml {
                return Some(src.clone());
            }
            ((*width_emu, *height_emu), Some(&**story))
        }
        _ => return None,
    };
    let said = io.doc_pr_xml().into_owned();
    let anchor = io.anchor.as_deref().map(|a| FloatAnchor {
        doc_pr_xml: Some(said.clone()),
        ..a.clone()
    });
    let made;
    let drawing = match (io.drawing.as_deref(), story) {
        (Some(d), _) => d,
        (None, Some(story)) => {
            made = plain_box(size, story);
            &made
        }
        (None, None) => return None,
    };
    let own = story.map(|s| TextBoxStory {
        body: Vec::new(),
        ..s.clone()
    });
    let xml = drawing_xml(drawing, size, anchor.as_ref(), own.as_ref(), &|_, _| {})?;
    Some(match anchor {
        Some(_) => xml,
        None => xml.replacen("<wp:docPr id=\"1\" name=\"Shape\"/>", &said, 1),
    })
}

fn rewritten(src: &str, change: &ShapeLookChange, look: &ShapeLook) -> Option<String> {
    each_branch(src, &|one| dressed(one, change, look))
}

/// `src` with `new` made of the object, of each branch of an
/// `<mc:AlternateContent>`; `None` when the branch that is read here gives none.
pub(crate) fn each_branch(src: &str, new: &dyn Fn(&str) -> Option<String>) -> Option<String> {
    let at = taken(src.as_bytes())?;
    if at == (0..src.len()) {
        return new(src);
    }
    let mut edits = Edits::of(src);
    for (start, end) in branches(src.as_bytes()) {
        let one = trimmed(src.as_bytes(), start..end);
        match new(src.get(one.clone())?) {
            Some(new) => edits.set(&one, new),
            None if one == at => return None,
            /* A branch that nobody here reads keeps its bytes. */
            None => {}
        }
    }
    edits.apply()
}

fn dressed(src: &str, change: &ShapeLookChange, look: &ShapeLook) -> Option<String> {
    if is_vml(src.as_bytes()) {
        vml(src, change, look)
    } else {
        drawing_ml(src, change, look)
    }
}

/// An element that is getting other children: each at its place among them.
pub(crate) struct Parent<'a> {
    node: &'a Node,
    at: Tag,
    /// Its new start tag.
    open: String,
    /// The children of one that closed itself.
    inside: String,
}

impl<'a> Parent<'a> {
    pub(crate) fn of(src: &str, node: &'a Node) -> Option<Self> {
        let at = Tag::of(src, node)?;
        Some(Parent {
            node,
            open: src.get(at.open.clone())?.to_string(),
            at,
            inside: String::new(),
        })
    }

    pub(crate) fn put(&mut self, edits: &mut Edits, before: Option<usize>, new: String) {
        match (before, &self.at.close) {
            (Some(at), _) => edits.insert(at, new),
            (None, Some(close)) => edits.insert(close.start, new),
            (None, None) => self.inside.push_str(&new),
        }
    }

    /// The children of rank `at` give way to `new`.
    fn child(&mut self, edits: &mut Edits, rank: fn(&Node) -> u8, at: u8, new: String) {
        let mut old = self.node.children.iter().filter(|c| rank(c) == at);
        if let Some(first) = old.next() {
            edits.set(&first.range, new);
            old.for_each(|c| edits.set(&c.range, String::new()));
            return;
        }
        let next = self.node.children.iter().find(|c| rank(c) > at);
        let before = next.map(|c| c.range.start);
        self.put(edits, before, new);
    }

    pub(crate) fn done(self, edits: &mut Edits) -> Option<()> {
        let mut open = self.open;
        if !self.inside.is_empty() {
            let tag = open.strip_suffix("/>")?.trim_end().to_string();
            let name = tag.get(1..)?.split_whitespace().next()?;
            open = format!("{tag}>{}</{name}>", self.inside);
        }
        edits.set(&self.at.open, open);
        Some(())
    }
}

/// The prefix of an element, its colon included.
pub(crate) fn prefix(node: &Node) -> String {
    let name = String::from_utf8_lossy(node.start.name().as_ref()).into_owned();
    name.split_once(':')
        .map_or_else(String::new, |(p, _)| format!("{p}:"))
}

fn one_of(node: &Node, names: &[&str]) -> bool {
    names.iter().any(|n| node.is(n))
}

const PAINTS: [&str; 6] = [
    "noFill",
    "solidFill",
    "gradFill",
    "blipFill",
    "pattFill",
    "grpFill",
];
const PATTERNS: [&str; 2] = ["prstDash", "custDash"];

/// The order of `<wps:spPr>` (`CT_ShapeProperties`).
fn shape_rank(n: &Node) -> u8 {
    match n {
        n if n.is("xfrm") => 0,
        n if one_of(n, &["custGeom", "prstGeom"]) => 1,
        n if one_of(n, &PAINTS) => 2,
        n if n.is("ln") => 3,
        _ => 4,
    }
}

/// The order of `<wps:bodyPr>` (`CT_TextBodyProperties`).
fn body_rank(n: &Node) -> u8 {
    match n {
        n if n.is("prstTxWarp") => 0,
        n if one_of(n, &["noAutofit", "normAutofit", "spAutoFit"]) => 1,
        _ => 2,
    }
}

/// `<a:solidFill>` of a colour, or `<a:noFill>`; `a` is the prefix.
fn paint_xml(a: &str, ink: Option<Ink>) -> String {
    let Some(Ink { rgb, place }) = ink else {
        return format!("<{a}noFill/>");
    };
    let color = match place {
        None => {
            let [r, g, b] = rgb;
            format!("<{a}srgbClr val=\"{r:02X}{g:02X}{b:02X}\"/>")
        }
        Some((slot, percent)) => {
            let name = SCHEME[slot.min(SCHEME.len() - 1)];
            let off = i32::from(percent.unsigned_abs().min(100)) * 1_000;
            let left = format!("<{a}lumMod val=\"{}\"/>", 100_000 - off);
            let more = match percent {
                0 => String::new(),
                1.. => format!("{left}<{a}lumOff val=\"{off}\"/>"),
                _ => left,
            };
            match more.is_empty() {
                true => format!("<{a}schemeClr val=\"{name}\"/>"),
                false => format!("<{a}schemeClr val=\"{name}\">{more}</{a}schemeClr>"),
            }
        }
    };
    format!("<{a}solidFill>{color}</{a}solidFill>")
}

/// `<a:ln>` with what is new in it; everything else it says stays.
fn line_xml(
    src: &str,
    a: &str,
    own: Option<&Node>,
    change: &ShapeLookChange,
    look: &ShapeLook,
) -> Option<String> {
    let mut tag = match own {
        Some(ln) => src.get(Tag::of(src, ln)?.open)?.to_string(),
        None => format!("<{a}ln>"),
    };
    let parts = |takes: &dyn Fn(&Node) -> bool| -> Option<String> {
        let kids = own.map_or(&[][..], |ln| ln.children.as_slice());
        let texts = kids.iter().filter(|c| takes(c));
        texts.map(|c| src.get(c.range.clone())).collect()
    };
    if let Some(w) = change.width_emu {
        tag = with_attr(&tag, "w", &w.to_string());
    }
    let paint = match change.outline {
        Some(ink) => paint_xml(a, ink),
        /* A line that gets a width or dashes is there. */
        None if !look.outlined => paint_xml(a, Some(BLACK)),
        None => parts(&|c| one_of(c, &PAINTS))?,
    };
    let dash = match change.dash {
        Some(dash) => {
            if dash == LineDash::RoundDot {
                tag = with_attr(&tag, "cap", "rnd");
            } else if look.dash == Some(LineDash::RoundDot) {
                tag = with_attr(&tag, "cap", "flat");
            }
            let name = dash.names().map_or("solid", |(name, _)| name);
            format!("<{a}prstDash val=\"{name}\"/>")
        }
        None => parts(&|c| one_of(c, &PATTERNS))?,
    };
    let rest = parts(&|c| !one_of(c, &PAINTS) && !one_of(c, &PATTERNS))?;
    let open = match tag.strip_suffix("/>") {
        Some(open) => format!("{}>", open.trim_end()),
        None => tag,
    };
    let name = open
        .get(1..)?
        .split(|c: char| c == '>' || c.is_whitespace())
        .next()?;
    Some(format!("{open}{paint}{dash}{rest}</{name}>"))
}

/// The one `<wps:wsp>` a `<w:drawing>` is.
pub(crate) fn own_shape(object: &Node) -> Option<&Node> {
    let place = object.child("inline").or_else(|| object.child("anchor"))?;
    place.at(&["graphic", "graphicData", "wsp"])
}

/// A `<w:drawing>` with the change made.
fn drawing_ml(src: &str, change: &ShapeLookChange, look: &ShapeLook) -> Option<String> {
    let top = shape_tree::parse(src.as_bytes());
    let shape = own_shape(top.first()?)?;
    let properties = shape.child("spPr")?;
    let a = properties
        .children
        .first()
        .map_or_else(|| "a:".to_string(), prefix);
    let mut edits = Edits::of(src);
    let mut own = Parent::of(src, properties)?;
    if let Some(ink) = change.fill {
        own.child(&mut edits, shape_rank, 2, paint_xml(&a, ink));
    }
    if change.of_the_line() {
        let line = line_xml(src, &a, properties.child("ln"), change, look)?;
        own.child(&mut edits, shape_rank, 3, line);
    }
    own.done(&mut edits)?;
    if change.of_the_text() {
        let mut body = Parent::of(src, shape.child("bodyPr")?)?;
        if let (Some(new), Some(old)) = (change.insets_emu, look.insets_emu) {
            for (i, side) in ["lIns", "tIns", "rIns", "bIns"].into_iter().enumerate() {
                if new[i] != old[i] {
                    body.open = with_attr(&body.open, side, &new[i].to_string());
                }
            }
        }
        if let Some(fit) = change.fit {
            let name = match fit {
                BoxFit::ToText => "spAutoFit",
                BoxFit::Fixed { .. } => "noAutofit",
            };
            body.child(&mut edits, body_rank, 1, format!("<{a}{name}/>"));
        }
        body.done(&mut edits)?;
    }
    edits.apply()
}

fn css_color(ink: Ink) -> String {
    let [r, g, b] = ink.rgb;
    format!("#{r:02x}{g:02x}{b:02x}")
}

/// A `<w:pict>` with the change made.
fn vml(src: &str, change: &ShapeLookChange, look: &ShapeLook) -> Option<String> {
    let top = shape_tree::parse(src.as_bytes());
    let shape = shape_vml::first_shape(top.first()?)?;
    let mut edits = Edits::of(src);
    let mut own = Parent::of(src, shape)?;
    if let Some(ink) = change.fill {
        own.open = with_attr(&own.open, "filled", if ink.is_some() { "t" } else { "f" });
        if let Some(ink) = ink {
            own.open = with_attr(&own.open, "fillcolor", &css_color(ink));
            /* A gradient, a pattern, a transparency. */
            if let Some(fill) = shape.child("fill") {
                edits.set(&fill.range, String::new());
            }
        }
    }
    if change.of_the_line() {
        vml_line(src, shape, change, look, &mut own, &mut edits)?;
    }
    if change.of_the_text() {
        let text = shape.child("textbox")?;
        let at = Tag::of(src, text)?;
        let mut tag = src.get(at.open.clone())?.to_string();
        if let Some(insets) = change.insets_emu {
            tag = with_attr(&tag, "inset", &insets.map(length).join(","));
            own.open = without_attr(&own.open, "o:insetmode");
        }
        if let Some(fit) = change.fit {
            const FIT: &str = "mso-fit-shape-to-text";
            let mut style = Style::of(text.attr("style").unwrap_or_default());
            match fit {
                BoxFit::ToText => style.set(FIT, "t"),
                BoxFit::Fixed { .. } => style.drop(FIT),
            }
            tag = match style.text() {
                style if style.is_empty() => without_attr(&tag, "style"),
                style => with_attr(&tag, "style", &escaped(&style)),
            };
        }
        edits.set(&at.open, tag);
    }
    /* The same shape in DrawingML, packed: it says the old look. */
    own.open = without_attr(&own.open, "o:gfxdata");
    own.done(&mut edits)?;
    edits.apply()
}

/// The outline of a VML shape: attributes of its own, the rest in its
/// `<v:stroke>`.
fn vml_line(
    src: &str,
    shape: &Node,
    change: &ShapeLookChange,
    look: &ShapeLook,
    own: &mut Parent,
    edits: &mut Edits,
) -> Option<()> {
    let ink = match change.outline {
        Some(ink) => Some(ink),
        None if !look.outlined => Some(Some(BLACK)),
        None => None,
    };
    if let Some(ink) = ink {
        own.open = with_attr(&own.open, "stroked", if ink.is_some() { "t" } else { "f" });
        if let Some(ink) = ink {
            own.open = with_attr(&own.open, "strokecolor", &css_color(ink));
        }
    }
    if let Some(w) = change.width_emu {
        own.open = with_attr(&own.open, "strokeweight", &length(w));
    }
    let detail = shape.child("stroke");
    let at = match detail {
        Some(n) => Some(Tag::of(src, n)?.open),
        None => None,
    };
    let mut tag = match &at {
        Some(at) => src.get(at.clone())?.to_string(),
        None => format!("<{}stroke/>", prefix(shape)),
    };
    let mut gone: Vec<&str> = Vec::new();
    if matches!(ink, Some(Some(_))) {
        gone.extend(["on", "color", "filltype", "opacity", "color2", "src"]);
    }
    if change.width_emu.is_some() {
        gone.push("weight");
    }
    for name in gone {
        tag = without_attr(&tag, name);
    }
    if let Some(dash) = change.dash {
        tag = match dash.names() {
            Some((_, name)) => with_attr(&tag, "dashstyle", name),
            None => without_attr(&tag, "dashstyle"),
        };
        if dash == LineDash::RoundDot {
            tag = with_attr(&tag, "endcap", "round");
        } else if look.dash == Some(LineDash::RoundDot) {
            tag = without_attr(&tag, "endcap");
        }
    }
    match at {
        Some(at) => edits.set(&at, tag),
        None if change.dash.is_some_and(|d| d != LineDash::Solid) => {
            let first = shape.children.first().map(|c| c.range.start);
            own.put(edits, first, tag);
        }
        None => {}
    }
    Some(())
}

/* ------------------------------------------------------------------ */
/* The view                                                            */
/* ------------------------------------------------------------------ */

/// `io` with the bytes `new`, and what they say of the parts that changed.
fn read_back(
    io: &mut InlineObject,
    new: String,
    change: &ShapeLookChange,
    theme: &LookTheme,
) -> Option<()> {
    let (mut fill, mut line) = painted(io)?;
    let at: Range<usize> = taken(new.as_bytes())?;
    let own = new.get(at)?;
    if is_vml(own.as_bytes()) {
        by_hand(change, &mut fill, &mut line);
    } else {
        let top = shape_tree::parse(own.as_bytes());
        let own = own_shape(top.first()?)?;
        let read = theme.shapes.paint(own, &HashMap::new(), None);
        if change.fill.is_some() {
            fill = read.0;
        }
        if change.of_the_line() {
            line = read.1;
        }
    }
    let repaint = |drawing: &mut Drawing| {
        if let Some(shape) = drawing.shapes.first_mut() {
            (shape.fill, shape.line) = (fill.clone(), line.clone());
        }
        drawing.repair_bounds();
    };
    match &mut io.kind {
        InlineKind::TextBox {
            width_emu,
            height_emu,
            story,
        } => {
            if let Some([left, top, right, bottom]) = change.insets_emu {
                (story.inset_left_emu, story.inset_top_emu) = (left, top);
                (story.inset_right_emu, story.inset_bottom_emu) = (right, bottom);
            }
            match change.fit {
                Some(BoxFit::ToText) => story.auto_fit = true,
                Some(BoxFit::Fixed { height_emu: h }) => {
                    story.auto_fit = false;
                    *height_emu = h;
                }
                None => {}
            }
            if let ShapeFill::Solid(_) | ShapeFill::None = &fill {
                story.fill = solid(&fill);
            }
            story.outline = match &line {
                None => None,
                Some(l) => solid(&l.paint).map_or(story.outline, |color| {
                    Some(ShapeOutline {
                        color,
                        width_emu: l.width_emu,
                    })
                }),
            };
            /* The markup made for a box without any holds no text yet. */
            story.dirty |= story.source_xml.is_none();
            story.host_range = None;
            story.story_ranges = textbox::element_ranges(new.as_bytes(), b"w:txbxContent")
                .into_iter()
                .map(|(s, e)| (s as u32, e as u32))
                .collect();
            story.source_xml = Some(new);
            let mut drawing = match io.drawing.as_deref() {
                Some(d) => d.clone(),
                None => plain_box((*width_emu, *height_emu), story),
            };
            repaint(&mut drawing);
            io.drawing = (!is_plain_box(&drawing, story)).then(|| Arc::new(drawing));
        }
        InlineKind::Image { .. } => {
            let mut drawing = io.drawing.as_deref()?.clone();
            repaint(&mut drawing);
            io.drawing = Some(Arc::new(drawing));
            io.source_xml = Some(new.into_bytes());
        }
        _ => return None,
    }
    Some(())
}

/// What the change makes of a paint; VML has no theme to ask.
fn by_hand(change: &ShapeLookChange, fill: &mut ShapeFill, line: &mut Option<ShapeLine>) {
    let paint = |ink: Ink| ShapeFill::Solid(ink.rgba());
    if let Some(ink) = change.fill {
        *fill = ink.map_or(ShapeFill::None, paint);
    }
    if change.outline == Some(None) {
        *line = None;
        return;
    }
    if !change.of_the_line() {
        return;
    }
    let line = line.get_or_insert_with(|| ShapeLine {
        width_emu: LINE_EMU,
        paint: paint(BLACK),
        ..Default::default()
    });
    if let Some(Some(ink)) = change.outline {
        line.paint = paint(ink);
    }
    if let Some(w) = change.width_emu {
        line.width_emu = w;
    }
    if let Some(dash) = change.dash {
        if dash == LineDash::RoundDot {
            line.cap = ShapeLineCap::Round;
        } else if LineDash::of(line) == Some(LineDash::RoundDot) {
            line.cap = ShapeLineCap::Flat;
        }
        let pattern = dash.names().and_then(|(name, _)| preset_dash(name));
        line.dash = pattern.map_or_else(Vec::new, |d| capped(d, line.cap));
    }
}
