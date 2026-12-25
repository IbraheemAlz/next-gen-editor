//! Issues #1298 / #1299 — a style of one's own, made from text one has
//! formatted ([`DocumentTree::try_new_style`]), and a style brought to match
//! it ([`DocumentTree::try_update_style`]).
//!
//! # What a style takes
//!
//! The look the text has beyond the style it is based on, property by property
//! ([`UNITS`]): of the characters what ALL the text a reader sees agrees on
//! (Latin and Arabic text have a size, a face and a font of their own, and
//! only text that shows a set is asked about it), of the paragraph everything
//! it says itself, its list and its tab stops included. What is no look stays
//! with the text: language, script direction, hidden text; and the highlight,
//! which is a marker drawn over text.
//!
//! # What the text keeps
//!
//! Its look, to the letter ([`settled`]); in an updated style only what is
//! selected, the rest follows the style. Formatting the style gives now goes
//! from the text; a property only some of the words have stays on them, and so
//! does one a style cannot give here (bold in a style of bold text switches it
//! off, ECMA-376 §17.7.3; a table's style may lie between). Paragraphs selected
//! with the first one are put into the style as `ApplyStyle` puts them.
//!
//! The change of the text is recorded in review mode, a definition never is
//! (Word).
//!
//! Not measured (Word for the web, by Microsoft's help, cannot make a style):
//! which properties Word takes where the text does not agree.

use std::collections::HashSet;

use crate::builtin_styles::builtin_paragraph_style;
use crate::builtin_table_styles::{builtin_table_style_name, is_builtin_table_name};
use crate::char_styles::builtin_character_style;
use crate::clear_format::{element_name, paragraph_look_fragments};
use crate::direct_borders::removal;
use crate::format_painter::spelled;
use crate::style_gallery::{StyleGallery, is_builtin_name, style_display_name};
use crate::theme::{FontBinding, RunFontBindings};
use crate::{
    Alignment, BlockPath, BorderStroke, CellBorders, CharacterStyle, DocumentTree, GrabBag, Indent,
    LineHeight, ListItem, NumPr, ParaProperties, Paragraph, ParagraphStyle, RangeTarget,
    ReviewStamp, SpanStyle, TextDirection, mutate_format_in_top, tab_stops,
};

/// What a new style formats.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum StyleKind {
    Paragraph,
    Character,
}

/// The style [`DocumentTree::try_new_style`] makes.
#[derive(Clone, Copy, Debug)]
pub struct NewStyle<'a> {
    /// `w:styleId`, from [`DocumentTree::own_style_id`] of the DOCUMENT: a
    /// story edited as a tree of its own does not see every id.
    pub id: &'a str,
    pub name: &'a str,
    pub kind: StyleKind,
    /// `<w:basedOn>`; `None`: the style the text is in.
    pub based_on: Option<&'a str>,
    /// `<w:next>` of a paragraph style; `None`: the style itself.
    pub next: Option<&'a str>,
}

/// Why there is no such style.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum StyleRefusal {
    /// The name is empty, too long, or holds a character no name can.
    BadName,
    /// A style of the document, or one of Word's own, has the name.
    NameTaken,
    /// "Based on" or "next paragraph" names a style there is not.
    NoSuchStyle(String),
    /// Issue #1300 — a style based on itself, in however many steps.
    Circle,
    /// Issue #1300 — Word's own styles stay in every document.
    BuiltIn,
    /// Issue #1400 — and keep their names: by the name `heading 1` alone Word
    /// knows a heading, whatever its id is.
    KeepsItsName,
}

/// The longest name Word takes, and what it takes in none: a comma divides a
/// name from its aliases, the others end one in a field or a selector.
const MAX_NAME: usize = 253;
const NO_NAME: [char; 6] = [',', ';', '\\', '{', '}', '\u{FFFD}'];

/// Which text shows a property.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Slot {
    /// All text.
    Any,
    /// Text in the Latin set, and in the complex-script one
    /// ([`SpanStyle::forces_complex_script`]).
    Latin,
    Complex,
    /// All text, and no style takes it (module docs).
    TextOnly,
}

/// One property of text: the fields that only mean something together.
struct Unit {
    slot: Slot,
    same: fn(&SpanStyle, &SpanStyle) -> bool,
    /// Make the first say what the second says.
    copy: fn(&mut SpanStyle, &SpanStyle),
}

macro_rules! unit {
    ($slot:ident: $($($field:ident).+),+) => {
        Unit {
            slot: Slot::$slot,
            same: |a, b| $(a.$($field).+ == b.$($field).+)&&+,
            copy: |to, from| {
                $(to.$($field).+.clone_from(&from.$($field).+);)+
            },
        }
    };
}

/// Every property of text; `every_field_is_a_unit` holds it to [`SpanStyle`].
static UNITS: &[Unit] = &[
    unit!(Latin: font_size),
    unit!(Complex: font_size_cs),
    unit!(Latin: bold),
    unit!(Complex: bold_cs),
    unit!(Latin: italic),
    unit!(Complex: italic_cs),
    unit!(Any: underline),
    unit!(Any: strike),
    unit!(Any: color, color_theme),
    unit!(Any: bg_color, bg_pattern),
    unit!(Any: caps),
    unit!(Any: small_caps),
    unit!(Any: vert_align),
    unit!(Any: advanced.spacing_twips),
    unit!(Any: advanced.scale_pct),
    unit!(Any: advanced.position_half_pt),
    unit!(Any: letters.line_color, letters.line_color_theme),
    unit!(Any: letters.double_strike),
    unit!(Any: letters.border),
    unit!(Any: letters.emphasis),
    unit!(Any: letters.outline),
    unit!(Any: letters.shadow),
    unit!(Any: letters.emboss),
    unit!(Any: letters.imprint),
    unit!(Any: typography.kern_from_half_pt),
    unit!(Any: typography.ligatures),
    Unit {
        slot: Slot::Latin,
        same: |a, b| {
            (&a.font_family, &a.raw_font_family, &a.font_theme)
                == (&b.font_family, &b.raw_font_family, &b.font_theme)
                && latin_slots(a) == latin_slots(b)
        },
        copy: |to, from| {
            to.font_family.clone_from(&from.font_family);
            to.raw_font_family.clone_from(&from.raw_font_family);
            to.font_theme.clone_from(&from.font_theme);
            let slots = from.font_bindings.as_deref().cloned().unwrap_or_default();
            bind(to, |b| {
                (b.ascii, b.h_ansi, b.east_asia) = (slots.ascii, slots.h_ansi, slots.east_asia);
            });
        },
    },
    Unit {
        slot: Slot::Complex,
        same: |a, b| a.font_family_cs == b.font_family_cs && cs_slot(a) == cs_slot(b),
        copy: |to, from| {
            to.font_family_cs.clone_from(&from.font_family_cs);
            let slot = from.font_bindings.as_deref().and_then(|b| b.cs.clone());
            bind(to, |b| b.cs = slot);
        },
    },
    unit!(TextOnly: highlight),
    unit!(TextOnly: vanish),
    unit!(TextOnly: rtl),
    unit!(TextOnly: lang),
];

fn bind(style: &mut SpanStyle, set: impl FnOnce(&mut RunFontBindings)) {
    let mut bindings = style.font_bindings.take().map(|b| *b).unwrap_or_default();
    set(&mut bindings);
    style.font_bindings = (!bindings.is_empty()).then(|| Box::new(bindings));
}

/// What the slots of Latin and East Asian text are bound to; a family named
/// alone is that of the Latin pair (`font_slots::merge`).
fn latin_slots(s: &SpanStyle) -> [Option<FontBinding>; 3] {
    let b = s.font_bindings.as_deref().cloned().unwrap_or_default();
    let alone = b.ascii.is_none() && b.h_ansi.is_none() && s.own_family().is_some();
    let named = |slot: Option<FontBinding>| slot.or(alone.then_some(FontBinding::Name));
    [named(b.ascii), named(b.h_ansi), b.east_asia]
}

fn cs_slot(s: &SpanStyle) -> Option<FontBinding> {
    let slot = s.font_bindings.as_deref().and_then(|b| b.cs.clone());
    slot.or(s.font_family_cs.is_some().then_some(FontBinding::Name))
}

impl Unit {
    fn shows(&self, complex: bool) -> bool {
        match self.slot {
            Slot::Any | Slot::TextOnly => true,
            Slot::Latin => !complex,
            Slot::Complex => complex,
        }
    }

    fn clear(&self, style: &mut SpanStyle) {
        (self.copy)(style, &SpanStyle::default());
    }
}

/// How a run looks, and whether it shows the complex-script set.
struct Voice {
    look: SpanStyle,
    complex: bool,
}

/// A property text is asked about, for a style to take.
#[derive(Clone, Copy)]
struct Asked {
    unit: &'static Unit,
    /// No text shows the set, so all of it says how it would.
    of_all: bool,
    /// All of it says the same: the style takes it.
    agreed: bool,
}

impl Asked {
    fn of(&self, complex: bool) -> bool {
        self.of_all || self.unit.shows(complex)
    }
}

/// The properties a style can take, with the first of the `voices` asked about
/// each.
fn ask(voices: &[Voice]) -> Vec<(Asked, &SpanStyle)> {
    let ask = |unit: &'static Unit| {
        let of_all = !voices.iter().any(|v| unit.shows(v.complex));
        let mut of = voices.iter().filter(|v| of_all || unit.shows(v.complex));
        let first = &of.next()?.look;
        let agreed = of.all(|v| (unit.same)(&v.look, first));
        let asked = Asked {
            unit,
            of_all,
            agreed,
        };
        Some((asked, first))
    };
    let units = UNITS.iter().filter(|u| u.slot != Slot::TextOnly);
    units.filter_map(ask).collect()
}

/// The own formatting text needs to look as it `was`, where `look` says how it
/// looks with some: `own` without the properties its styles took, and with what
/// they would take from it.
fn settled(
    own: SpanStyle,
    was: &Voice,
    asked: &[Asked],
    look: &dyn Fn(&SpanStyle) -> SpanStyle,
) -> SpanStyle {
    let of_all = |u: &Unit| asked.iter().any(|a| a.of_all && std::ptr::eq(a.unit, u));
    let shown = || UNITS.iter().filter(|u| u.shows(was.complex) || of_all(u));
    let kept = |s: &SpanStyle| {
        let now = look(s);
        shown().all(|u| (u.same)(&now, &was.look))
    };
    let mut own = own;
    let now = look(&own);
    for unit in shown().filter(|u| !(u.same)(&now, &was.look)) {
        (unit.copy)(&mut own, &was.look);
    }
    let taken = || asked.iter().filter(|a| a.agreed);
    let mut bare = own.clone();
    taken().for_each(|a| a.unit.clear(&mut bare));
    if kept(&bare) {
        return bare;
    }
    for a in taken() {
        let mut without = own.clone();
        a.unit.clear(&mut without);
        if !a.of(was.complex) || kept(&without) {
            own = without;
        }
    }
    own
}

/// A look with every property spelled, its language and direction kept.
fn whole_look(defaults: &SpanStyle, look: SpanStyle) -> SpanStyle {
    let (rtl, lang) = (look.rtl, look.lang.clone());
    SpanStyle {
        rtl,
        lang,
        ..spelled(defaults, look)
    }
}

/// What `para` says itself, as a style says it: without the attachments.
fn own_half(para: &Paragraph) -> ParaProperties {
    ParaProperties {
        change: None,
        grab_bag: None,
        list_item: para.direct_list_binding(),
        ..para.direct_overrides.clone()
    }
}

/// The direct properties `props` for `para`, with the children of its
/// `<w:pPr>` nobody models. The bag holds a copy of some that are modeled: such
/// a one goes when `props` does not say it, its style does.
fn beside(para: &Paragraph, props: ParaProperties) -> ParaProperties {
    let mut fragments = paragraph_look_fragments(&para.direct_overrides.grab_bag);
    fragments.retain(|f| match element_name(f) {
        b"w:outlineLvl" => props.outline_level.is_some(),
        b"w:widowControl" => props.widow_control.is_some(),
        b"w:contextualSpacing" => props.contextual_spacing.is_some(),
        b"w:suppressAutoHyphens" => props.suppress_auto_hyphens.is_some(),
        b"w:suppressLineNumbers" => props.suppress_line_numbers.is_some(),
        _ => true,
    });
    ParaProperties {
        grab_bag: (!fragments.is_empty()).then(|| Box::new(GrabBag { fragments })),
        ..props
    }
}

/// Every part of `shown` said, a zero too where `beneath` indents.
fn said_indent(shown: Indent, beneath: &Indent) -> Indent {
    let mut out = Indent::default();
    out.set_start(shown.start_twips);
    out.set_end(shown.end_twips);
    match shown.hanging_twips {
        0 => out.set_first_line(shown.first_line_twips),
        hanging => out.set_hanging(hanging),
    }
    out.zeros_over(beneath, &Indent::default())
}

/// `indent` without the zeros it says: two that set text in alike are equal.
fn bare(indent: Indent) -> Indent {
    indent.zeros_over(&Indent::default(), &Indent::default())
}

/// What a style over `base` says for its paragraphs to look like `look`, both
/// resolved. The flow of the page (keep with next, outline level, hyphenation
/// …) is no look: of that only what the paragraph says itself, `own`.
fn half_beyond(
    look: &ParaProperties,
    base: &ParaProperties,
    own: &ParaProperties,
) -> ParaProperties {
    let edges = |of: fn(&CellBorders) -> &Option<BorderStroke>| {
        let edge = |p: &ParaProperties| p.borders.as_ref().and_then(|b| of(b).clone());
        edge(look).or(edge(base).map(|_| removal()))
    };
    let borders = CellBorders {
        top: edges(|b| &b.top),
        left: edges(|b| &b.left),
        bottom: edges(|b| &b.bottom),
        right: edges(|b| &b.right),
        inside_h: edges(|b| &b.inside_h),
        inside_v: edges(|b| &b.inside_v),
        tl2br: None,
        tr2bl: None,
    };
    let bordered = look.borders.is_some() || base.borders.is_some();
    let single = LineHeight::Auto { twips: 240 };
    let off = |v: Option<bool>, base: Option<bool>| v.or(base.map(|_| false));
    let wanted = ParaProperties {
        alignment: look.alignment.or(base.alignment.map(|_| Alignment::Start)),
        direction: look
            .direction
            .or(base.direction.map(|_| TextDirection::Ltr)),
        line_height: look.line_height.or(base.line_height.map(|_| single)),
        borders: bordered.then_some(borders),
        shading: look
            .shading
            .or(base.shading.map(|_| crate::text_ground::NO_COLOR)),
        list_item: look.list_item.or(base.list_item.map(|_| NumPr::NO_LIST)),
        auto_spacing: crate::AutoSpacing {
            before: off(look.auto_spacing.before, base.auto_spacing.before),
            after: off(look.auto_spacing.after, base.auto_spacing.after),
        },
        contextual_spacing: own.contextual_spacing.or(base.contextual_spacing),
        keep_next: own.keep_next.or(base.keep_next),
        keep_lines: own.keep_lines.or(base.keep_lines),
        page_break_before: own.page_break_before.or(base.page_break_before),
        outline_level: own.outline_level.or(base.outline_level),
        widow_control: own.widow_control.or(base.widow_control),
        suppress_auto_hyphens: own.suppress_auto_hyphens.or(base.suppress_auto_hyphens),
        suppress_line_numbers: own.suppress_line_numbers.or(base.suppress_line_numbers),
        change: None,
        grab_bag: None,
        ..look.clone()
    };
    let mut half = ParaProperties::default().with_layer_delta(base, wanted);
    half.tab_stops = tab_stops::own_for(&look.tab_stops, &base.tab_stops, &[]);
    half.indent = match look.indent == base.indent {
        true => Indent::default(),
        false => said_indent(look.indent, &base.indent)
            .without_inherited(&base.indent, &Indent::default()),
    };
    let (before, after) = (look.spacing.before_twips, look.spacing.after_twips);
    (half.spacing, half.spacing_zero) = Default::default();
    if before != base.spacing.before_twips {
        half.set_space_before(before);
    }
    if after != base.spacing.after_twips {
        half.set_space_after(after);
    }
    half
}

/// Which text a style is made from.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Part {
    /// All of the paragraph.
    Whole,
    /// What is selected of it.
    Selected,
}

/// What a change of a style is about, from selection to record.
#[derive(Clone, Copy)]
struct Making<'a> {
    targets: &'a [RangeTarget],
    /// What is typed at a bare caret looks like.
    typing: Option<&'a SpanStyle>,
    /// What layout falls back to where no level names a size or a font.
    defaults: &'a SpanStyle,
    review: Option<ReviewStamp<'a>>,
}

/// Where a style stands in the gallery: among the first.
const OWN_GALLERY: StyleGallery = StyleGallery {
    ui_priority: Some(1),
    q_format: true,
    semi_hidden: false,
    unhide_when_used: false,
    hidden: false,
};

/// The toggle properties no level says are off.
fn toggles_spelled(mut look: SpanStyle) -> SpanStyle {
    for toggle in [
        &mut look.bold,
        &mut look.bold_cs,
        &mut look.italic,
        &mut look.italic_cs,
        &mut look.strike,
        &mut look.caps,
        &mut look.small_caps,
    ] {
        toggle.get_or_insert(false);
    }
    look
}

/// Make `styles` say each property the text agrees on that is not `under` them
/// already; what was asked, for the text to give up.
fn take(voices: &[Voice], under: &SpanStyle, styles: &mut [&mut SpanStyle]) -> Vec<Asked> {
    let said = |(asked, look): (Asked, &SpanStyle)| {
        if asked.agreed && !(asked.unit.same)(look, under) {
            styles.iter_mut().for_each(|s| (asked.unit.copy)(s, look));
        }
        asked
    };
    ask(voices).into_iter().map(said).collect()
}

impl DocumentTree {
    /// Issue #1298 — `new`, made from the selection `targets` and put on it
    /// (module docs). `typing`: the formatting of what is typed at a bare
    /// caret; `defaults`: what layout falls back to where no level names a
    /// size or a font.
    pub fn try_new_style(
        &self,
        targets: &[RangeTarget],
        new: &NewStyle<'_>,
        typing: Option<&SpanStyle>,
        defaults: &SpanStyle,
        review: Option<ReviewStamp<'_>>,
    ) -> Result<Self, StyleRefusal> {
        let name = self.free_style_name(new.name, None)?;
        let making = Making {
            targets,
            typing,
            defaults,
            review,
        };
        match new.kind {
            StyleKind::Paragraph => self.new_paragraph_style(making, name, new),
            StyleKind::Character => self.new_character_style(making, name, new),
        }
    }

    /// Issue #1299 — the style `id` with the look of the selection `targets`,
    /// which is put into it (module docs); all other text of the style follows.
    /// `None` when that changes nothing, or there is no such style.
    pub fn try_update_style(
        &self,
        targets: &[RangeTarget],
        id: &str,
        typing: Option<&SpanStyle>,
        defaults: &SpanStyle,
        review: Option<ReviewStamp<'_>>,
    ) -> Option<Self> {
        let making = Making {
            targets,
            typing,
            defaults,
            review,
        };
        let (doc, own) = self.with_style_for(id);
        if doc.styles.contains_key(&own) {
            return doc.update_paragraph_style(self, making, &own);
        }
        let (doc, own) = self.with_char_style_for(id);
        let style = doc.char_styles.get(&own).filter(|s| !s.is_default)?;
        match style.link.clone().filter(|l| doc.styles.contains_key(l)) {
            /* The two halves of a linked style are one style. */
            Some(linked) => doc.update_paragraph_style(self, making, &linked),
            None => doc.update_character_style(self, making, &own),
        }
    }

    /// The `w:styleId` a new style named `name` gets: the Latin letters and
    /// digits of the name, as Word makes it, `Style1` when it has none. No
    /// style has it, in whatever case, nor one of Word's own, nor does text
    /// name it without a definition.
    pub fn own_style_id(&self, name: &str) -> String {
        style_id_for(name, &self.style_ids_taken())
    }

    /// The ids a new style cannot have, in lower case.
    pub(crate) fn style_ids_taken(&self) -> HashSet<String> {
        let mut taken: HashSet<String> = HashSet::new();
        let mut take = |id: &str| {
            taken.insert(id.to_ascii_lowercase());
        };
        self.styles.keys().for_each(|id| take(id));
        self.char_styles.keys().for_each(|id| take(id));
        self.table_styles.keys().for_each(|id| take(id));
        self.used_paragraph_styles().into_iter().for_each(&mut take);
        self.named_character_styles()
            .into_iter()
            .for_each(&mut take);
        self.named_table_styles().into_iter().for_each(&mut take);
        for id in self.ids_in_source() {
            take(&id);
        }
        taken
    }

    /// The style ids of the opened file, the ones the model leaves out
    /// (numbering styles) too: one namespace (ECMA-376 §17.7.4.17).
    fn ids_in_source(&self) -> Vec<String> {
        const ID: &[u8] = b"styleId=\"";
        let parts = self.source_package.iter().flat_map(|p| &p.entries);
        let mut ids = Vec::new();
        for part in parts.filter(|e| e.name.ends_with("styles.xml")) {
            let mut rest = part.data.as_slice();
            while let Some(at) = rest.windows(ID.len()).position(|w| w == ID) {
                rest = &rest[at + ID.len()..];
                let end = rest.iter().position(|&b| b == b'"').unwrap_or(rest.len());
                ids.push(String::from_utf8_lossy(&rest[..end]).into_owned());
            }
        }
        ids
    }

    /// `name` as a new style gets it, or the style `renamed`: one it can have,
    /// and no other style has.
    pub(crate) fn free_style_name<'n>(
        &self,
        name: &'n str,
        renamed: Option<&str>,
    ) -> Result<&'n str, StyleRefusal> {
        let name = name.trim();
        let bad = |c: char| c.is_control() || NO_NAME.contains(&c);
        if name.is_empty() || name.chars().count() > MAX_NAME || name.contains(bad) {
            return Err(StyleRefusal::BadName);
        }
        if is_reserved_name(name) || self.style_named(name, renamed) {
            return Err(StyleRefusal::NameTaken);
        }
        Ok(name)
    }

    /// Whether a style of the document, `but` that one, is named `name`, or
    /// shown so; two names that differ in case only are one.
    pub(crate) fn style_named(&self, name: &str, but: Option<&str>) -> bool {
        let is = |id: &str, own: &str| but != Some(id) && is_named(id, own, name);
        self.styles.values().any(|s| is(&s.id, &s.name))
            || self.char_styles.values().any(|s| is(&s.id, &s.name))
            || self.table_styles.values().any(|s| is(&s.id, &s.name))
    }

    /// The paragraph style `id` names, defined where it is one of Word's.
    pub(crate) fn paragraph_style_for(&mut self, id: &str) -> Result<String, StyleRefusal> {
        let (doc, id) = self.with_style_for(id);
        if !doc.styles.contains_key(&id) {
            return Err(StyleRefusal::NoSuchStyle(id));
        }
        *self = doc;
        Ok(id)
    }

    /// [`Self::paragraph_style_for`] for a character style.
    pub(crate) fn character_style_for(&mut self, id: &str) -> Result<String, StyleRefusal> {
        let (doc, id) = self.with_char_style_for(id);
        if !doc.char_styles.contains_key(&id) {
            return Err(StyleRefusal::NoSuchStyle(id));
        }
        *self = doc;
        Ok(id)
    }

    /// The own formatting of the text in `[lo, hi)` of `para` that a reader
    /// sees and that is no object, run by run; none for other text.
    fn seen_runs(&self, target: &RangeTarget, para: &Paragraph, part: Part) -> Vec<SpanStyle> {
        let mut skipped = para.object_extents();
        let shown = self.hidden_on_screen().visible_at(self, &target.path, para);
        skipped.extend(shown.hidden());
        crate::sort::by_key(&mut skipped, |&(a, _)| a);
        let (lo, hi) = match part {
            Part::Whole => (0, para.text.len() as u32),
            Part::Selected => (para.snap_offset(target.lo), para.snap_offset(target.hi)),
        };
        let mut edges = vec![lo, hi];
        edges.extend(para.spans.iter().flat_map(|s| [s.start, s.end]));
        edges.extend(skipped.iter().flat_map(|&(a, b)| [a, b]));
        edges.retain(|&e| lo <= e && e <= hi);
        crate::sort::natural(&mut edges);
        edges.dedup();
        let mut runs: Vec<SpanStyle> = Vec::new();
        let (mut span, mut skip) = (0, 0);
        for piece in edges.windows(2) {
            let at = piece[0];
            while skipped.get(skip).is_some_and(|&(_, b)| b <= at) {
                skip += 1;
            }
            if skipped.get(skip).is_some_and(|&(a, _)| a <= at) {
                continue;
            }
            while para.spans.get(span).is_some_and(|s| s.end <= at) {
                span += 1;
            }
            let own = para.spans.get(span).filter(|s| s.start <= at);
            let own = own.map(|s| s.style.clone()).unwrap_or_default();
            if runs.last() != Some(&own) {
                runs.push(own);
            }
        }
        runs
    }

    /// How the text of `target`'s paragraph looks as its paragraph style gives
    /// it, run by run: the character styles it names and a table around it left
    /// out. A paragraph without text a reader sees looks like its mark.
    fn paragraph_voices(
        &self,
        making: Making<'_>,
        target: &RangeTarget,
        para: &Paragraph,
        part: Part,
    ) -> Vec<Voice> {
        let mut runs = self.seen_runs(target, para, part);
        if runs.is_empty() {
            let mark = || para.mark_style.as_deref().cloned();
            runs.push(making.typing.cloned().or_else(mark).unwrap_or_default());
        }
        let cascade = self.style_cascade();
        let base = cascade.run(&self.style_run_defaults, para.style_id.as_deref());
        let voice = |own: SpanStyle| {
            let own = SpanStyle {
                char_style: None,
                ..own
            };
            let look = base.clone().merged_with(own);
            Voice {
                complex: look.forces_complex_script(),
                look: whole_look(making.defaults, look),
            }
        };
        runs.into_iter().map(voice).collect()
    }

    fn new_paragraph_style(
        &self,
        making: Making<'_>,
        name: &str,
        new: &NewStyle<'_>,
    ) -> Result<Self, StyleRefusal> {
        let making = Making {
            targets: self.paragraph_targets(making.targets),
            ..making
        };
        let mut doc = self.clone();
        let Some((from, para)) = self.source_of(making.targets) else {
            return Ok(doc);
        };
        let applied = self.style_cascade().applied_style(para.style_id.as_deref());
        let beneath = match applied.map(|s| s.id.clone()) {
            Some(id) => id,
            None => doc.paragraph_style_for("Normal")?,
        };
        let parent = match new.based_on {
            Some(id) => doc.paragraph_style_for(id)?,
            None => beneath.clone(),
        };
        let next = new.next.map(|id| doc.paragraph_style_for(id)).transpose()?;
        let cascade = doc.style_cascade();
        let under = cascade.run(&doc.style_run_defaults, Some(&parent));
        let under = whole_look(making.defaults, under);
        let mut run = SpanStyle::default();
        let voices = self.paragraph_voices(making, &making.targets[from], para, Part::Whole);
        let asked = take(&voices, &under, &mut [&mut run]);
        let own = own_half(para);
        let half = match parent == beneath {
            true => own,
            false => {
                let base = cascade.para(&doc.style_defaults, Some(&parent));
                half_beyond(&para.props, &base, &own)
            }
        };
        let id = new.id.to_owned();
        doc.styles.insert(
            id.clone(),
            ParagraphStyle {
                id: id.clone(),
                name: name.to_owned(),
                based_on: Some(parent),
                para: half,
                run,
                next,
                gallery: OWN_GALLERY,
                ..ParagraphStyle::default()
            },
        );
        doc.claim_list_level(&id);
        doc.keep_list_indent(&id, para);
        /* Issue #1399 — a centred heading is a heading for some words too. */
        if doc.formats_text(&id) {
            doc.add_character_half(&id);
        }
        doc.styles_dirty = true;
        Ok(doc.put_paragraphs_in(self, making, from, &id, &asked).0)
    }

    /// Which of `targets` a style is made from, and its paragraph.
    fn source_of(&self, targets: &[RangeTarget]) -> Option<(usize, &Paragraph)> {
        let from = self.first_seen(targets)?;
        Some((from, self.paragraph_at_path(&targets[from].path)?))
    }

    /// Issue #1398 — the level the style `id` says it stands on in its list
    /// belongs to it ([`NumberingDefinitions::give_level`]).
    ///
    /// [`NumberingDefinitions::give_level`]: crate::numbering::NumberingDefinitions::give_level
    fn claim_list_level(&mut self, id: &str) {
        /* One that says only its level has the list of the style beneath it. */
        let own = self.styles.get(id).and_then(|s| s.para.list_item);
        let item = own.and_then(|_| self.list_of_style(id));
        let Some(ListItem { num_id: num, ilvl }) = item else {
            return;
        };
        let num_id = self.numbering_mut().give_level(num, ilvl, id);
        if num_id != num
            && let Some(style) = self.styles.get_mut(id)
        {
            style.para.list_item = Some(ListItem { num_id, ilvl }.into());
        }
    }

    /// A list a paragraph names itself sets it in over its style, a style's
    /// list under it ([`Paragraph::shown_indent`]): where the style `id` took
    /// the list of `para`, it says the indent the paragraph shows if that would
    /// change.
    fn keep_list_indent(&mut self, id: &str, para: &Paragraph) {
        let Some(level) = para.resolved_list_indent else {
            return;
        };
        if self
            .styles
            .get(id)
            .is_none_or(|s| s.para.list_item.is_none())
        {
            return;
        }
        let cascade = self.style_cascade();
        let now = cascade.para(&self.style_defaults, Some(id)).indent;
        let now = now.over(level);
        let shown = para.shown_indent();
        if bare(now) != bare(shown)
            && let Some(style) = self.styles.get_mut(id)
        {
            style.para.indent = said_indent(shown, &now);
        }
    }

    /// The paragraphs selected in the paragraph style `id`, which has taken the
    /// look of number `from` of them, of its characters what they agreed on when
    /// `asked`; and whether that changed one. `before` is the document as it
    /// was. A paragraph that was in the style follows it, but for the text the
    /// look is from.
    fn put_paragraphs_in(
        &self,
        before: &DocumentTree,
        making: Making<'_>,
        from: usize,
        id: &str,
        asked: &[Asked],
    ) -> (Self, bool) {
        let all = |t: &RangeTarget| {
            let hi = before.paragraph_at_path(&t.path)?.text.len() as u32;
            let (path, lo, mark) = (t.path.clone(), 0, true);
            Some(RangeTarget { path, lo, hi, mark })
        };
        let whole: Vec<RangeTarget> = making.targets.iter().filter_map(all).collect();
        let paths: Vec<BlockPath> = whole.iter().map(|t| t.path.clone()).collect();
        let source = before.paragraph_at_path(&making.targets[from].path);
        let taken = source.and_then(|p| p.list_item).map(|item| item.num_id);
        let source = source.map(own_half).unwrap_or_default();
        /* Issue #1398 — text stays in its list where the style got another, and
        names it then, the list its old style put it in too. */
        let list = self.styles.get(id).and_then(|s| s.para.list_item?.num_id);
        let elsewhere = |own: &NumPr| {
            let num = own.num_id.filter(|&num| num != 0);
            num.is_some() && list.is_some() && num != list
        };
        let in_old_list = |k: usize| {
            let was = before.paragraph_at_path(&paths[k])?;
            let item = was.list_item.filter(|item| taken == Some(item.num_id))?;
            Some(NumPr::from(item)).filter(&elsewhere)
        };
        let cascade = self.style_cascade();
        let mut blocks = self.blocks.clone();
        let changed = mutate_format_in_top(&mut blocks, &paths, |k, para| {
            let applied = cascade.applied_style(para.style_id.as_deref());
            let in_style = applied.is_some_and(|s| s.id == id);
            let own = own_half(para);
            if k == from || in_style {
                let looks = before.looks_at(&paths[k], para.style_id.as_deref(), making.defaults);
                let shows = self.looks_at(&paths[k], Some(id), making.defaults);
                let keep = |own: SpanStyle| {
                    let was = match k == from {
                        true => looks(&own),
                        false => shows(&own),
                    };
                    settled(own, &was, asked, &|own| shows(own).look)
                };
                let text = match in_style {
                    true => &making.targets[k],
                    false => &whole[k],
                };
                *para = para.restyle_with(text.lo, text.hi, keep);
                if let Some(mark) = para.mark_style.as_deref().filter(|_| text.mark) {
                    para.mark_style = Some(Box::new(keep(mark.clone())));
                }
            } else {
                self.take_out_of_linked_halves(para, &whole[k]);
                *para = para.reset_direct_formatting_for_style();
            }
            /* What it says and the source does not. */
            let own_list = own.list_item.filter(&elsewhere);
            let by_style = (k == from || !in_style).then_some(k);
            let own_list = own_list.or_else(|| in_old_list(by_style?));
            let mut own = match k == from {
                true => ParaProperties::default(),
                false => ParaProperties::default().with_layer_delta(&source, own),
            };
            own.list_item = own_list.or(own.list_item);
            /* Its level would set it in over the style, and stands under it in
            the style's own list. */
            let was = own_list
                .filter(|own| own.num_id == taken)
                .map(|_| &paths[k]);
            let was = was.and_then(|path| before.paragraph_at_path(path));
            if let Some(level) = was.and_then(|p| p.resolved_list_indent) {
                let style = cascade.para(&self.style_defaults, Some(id)).indent;
                let (shown, now) = (style.over(level), level.over(style));
                if bare(shown) != bare(now) {
                    let said = said_indent(shown, &now);
                    let said = said.without_inherited(&now, &Indent::default());
                    own.indent = own.indent.over(said);
                }
            }
            let own = beside(para, own);
            para.restate_properties(&cascade, &self.style_defaults, Some(id.to_owned()), own);
        });
        let out = self.with_blocks(blocks).with_list_markers_refreshed();
        let out = out.settle_moved_formatting(before, &whole, making.review);
        (out, changed)
    }

    /// How text of a `style_id` paragraph at `path` looks with some formatting
    /// of its own.
    fn looks_at<'a>(
        &'a self,
        path: &BlockPath,
        style_id: Option<&str>,
        defaults: &'a SpanStyle,
    ) -> impl Fn(&SpanStyle) -> Voice + use<'a> {
        let base = self.run_cascade_at(path, style_id);
        let cascade = self.style_cascade();
        move |own| {
            let look = cascade.text_style(&base, Some(own));
            Voice {
                complex: look.forces_complex_script(),
                look: whole_look(defaults, look),
            }
        }
    }

    /// `self`, which defines the paragraph style `id`, with it brought to match
    /// the selection.
    fn update_paragraph_style(
        &self,
        before: &DocumentTree,
        making: Making<'_>,
        id: &str,
    ) -> Option<Self> {
        let making = Making {
            targets: self.paragraph_targets(making.targets),
            ..making
        };
        let (from, para) = before.source_of(making.targets)?;
        let target = &making.targets[from];
        let current = self.styles.get(id)?;
        let mut def = current.clone();
        let mut half = self.character_half(id).cloned();
        let cascade = self.style_cascade();
        let under = cascade.run(&self.style_run_defaults, Some(id));
        let under = whole_look(making.defaults, under);
        let voices = before.paragraph_voices(making, target, para, Part::Selected);
        let mut halves = vec![&mut def.run];
        halves.extend(half.as_mut().map(|h| &mut h.run));
        let asked = take(&voices, &under, &mut halves);
        let applied = before
            .style_cascade()
            .applied_style(para.style_id.as_deref());
        let in_style = applied.is_some_and(|s| s.id == id);
        /* Some words of another paragraph take the style as `ApplyStyle` gives
        it to them: through its character half. */
        let words = !in_style
            && making.targets.len() == 1
            && target.lo < target.hi
            && !target.includes_paragraph(para);
        let words = half.as_ref().filter(|_| words).map(|h| h.id.clone());
        if words.is_none() {
            let own = own_half(para);
            let mut says = match in_style {
                true => own,
                false => {
                    let base = cascade.para(&self.style_defaults, Some(id));
                    half_beyond(&para.props, &base, &own)
                }
            };
            if para.list_item.is_none() {
                says.list_item = None;
            }
            /* Typing decides it, paragraph by paragraph (issue #731). */
            says.direction = None;
            def.para = def.para.merged_with(says);
        }
        let mut doc = self.clone();
        doc.styles.insert(id.to_owned(), def);
        if words.is_none() {
            if doc.styles[id].para.list_item != current.para.list_item {
                doc.claim_list_level(id);
            }
            doc.keep_list_indent(id, para);
        }
        if let Some(half) = half {
            doc.char_styles.insert(half.id.clone(), half);
        }
        doc.renew_halves_over(id, self);
        let mut changed = !self.styles.same(&before.styles) || doc.styles[id] != *current;
        if changed {
            doc.styles_dirty = true;
            doc = doc.with_styles_applied();
        }
        let (doc, moved) = match words {
            Some(half) => doc.put_text_in(before, making, &half, &asked),
            None => doc.put_paragraphs_in(before, making, from, id, &asked),
        };
        changed |= moved;
        changed.then_some(doc)
    }

    /// What the character styles and the own formatting give text that says
    /// `own`: nothing of its paragraph.
    fn character_level(&self, own: &SpanStyle) -> SpanStyle {
        let cascade = self.style_cascade();
        toggles_spelled(cascade.text_style(&SpanStyle::default(), Some(own)))
    }

    /// [`Self::paragraph_voices`] of the selected text alone, as a character
    /// style gives it.
    fn character_voices(&self, making: Making<'_>) -> Vec<Voice> {
        let mut voices = Vec::new();
        let mut empty = None;
        for target in making.targets {
            let Some(para) = self.paragraph_at_path(&target.path) else {
                continue;
            };
            let looks = self.looks_at(&target.path, para.style_id.as_deref(), making.defaults);
            let voice = |own: SpanStyle| Voice {
                complex: looks(&own).complex,
                look: self.character_level(&own),
            };
            let runs = self.seen_runs(target, para, Part::Selected);
            if runs.is_empty() && empty.is_none() {
                let mark = || para.mark_style.as_deref().cloned();
                let own = making.typing.cloned().or_else(mark).unwrap_or_default();
                empty = Some(voice(own));
            }
            voices.extend(runs.into_iter().map(voice));
        }
        if voices.is_empty() {
            voices.extend(empty);
        }
        voices
    }

    fn new_character_style(
        &self,
        making: Making<'_>,
        name: &str,
        new: &NewStyle<'_>,
    ) -> Result<Self, StyleRefusal> {
        let wanted = match new.based_on {
            Some(id) => id,
            None => self
                .char_style_over(making.targets)
                .unwrap_or(crate::char_styles::DEFAULT_CHARACTER_STYLE),
        };
        let mut doc = self.clone();
        let parent = doc.character_style_for(wanted)?;
        let voices = self.character_voices(making);
        let under = doc.character_level(&SpanStyle::char_style_patch(Some(&parent)));
        let mut run = SpanStyle::default();
        let asked = take(&voices, &under, &mut [&mut run]);
        doc.char_styles.insert(
            new.id.to_owned(),
            CharacterStyle {
                id: new.id.to_owned(),
                name: name.to_owned(),
                based_on: Some(parent),
                run,
                gallery: OWN_GALLERY,
                ..CharacterStyle::default()
            },
        );
        doc.styles_dirty = true;
        Ok(doc.put_text_in(self, making, new.id, &asked).0)
    }

    /// `self`, which defines the character style `id`, with it brought to match
    /// the selection.
    fn update_character_style(
        &self,
        before: &DocumentTree,
        making: Making<'_>,
        id: &str,
    ) -> Option<Self> {
        let current = self.char_styles.get(id)?;
        let mut def = current.clone();
        let under = self.character_level(&SpanStyle::char_style_patch(Some(id)));
        let voices = before.character_voices(making);
        let asked = take(&voices, &under, &mut [&mut def.run]);
        let mut changed = !self.char_styles.same(&before.char_styles) || def != *current;
        let mut doc = self.clone();
        doc.char_styles.insert(id.to_owned(), def);
        if changed {
            doc.styles_dirty = true;
            doc.refold_derived_char_styles();
        }
        let (doc, moved) = doc.put_text_in(before, making, id, &asked);
        changed |= moved;
        changed.then_some(doc)
    }

    /// The selected text in the character style `id`, which gives now what the
    /// text agreed on when `asked`, and whether that changed some. Objects are no
    /// text: a note's number keeps its own.
    fn put_text_in(
        &self,
        before: &DocumentTree,
        making: Making<'_>,
        id: &str,
        asked: &[Asked],
    ) -> (Self, bool) {
        let targets = making.targets;
        let paths: Vec<BlockPath> = targets.iter().map(|t| t.path.clone()).collect();
        let mut blocks = self.blocks.clone();
        let changed = mutate_format_in_top(&mut blocks, &paths, |k, para| {
            let style_id = para.style_id.clone();
            let looks = before.looks_at(&paths[k], style_id.as_deref(), making.defaults);
            let shows = self.looks_at(&paths[k], style_id.as_deref(), making.defaults);
            let keep = |own: SpanStyle| {
                let was = looks(&own);
                let named = SpanStyle {
                    char_style: Some(id.to_owned()),
                    ..own
                };
                settled(named, &was, asked, &|own| shows(own).look)
            };
            let objects = para.object_extents();
            let edges: Vec<u32> = objects.iter().flat_map(|&(a, b)| [a, b]).collect();
            let RangeTarget { lo, hi, mark, .. } = targets[k];
            *para = para.restyle_pieces(lo, hi, &edges, |at, own| {
                match objects.iter().any(|&(a, b)| a <= at && at < b) {
                    true => own,
                    false => keep(own),
                }
            });
            if mark {
                let own = para.mark_style.as_deref().cloned().unwrap_or_default();
                para.mark_style = Some(Box::new(keep(own)));
            }
        });
        let out = self.with_blocks(blocks);
        let out = out.settle_moved_formatting(before, targets, making.review);
        (out, changed)
    }
}

/// Whether the style `id`, whose `<w:name>` is `own`, is called `name`, as a
/// file or as a menu spells it.
pub(crate) fn is_named(id: &str, own: &str, name: &str) -> bool {
    let wanted = name.trim().to_lowercase();
    let names = [own.trim(), &style_display_name(id, own)];
    names.map(str::to_lowercase).contains(&wanted)
}

/// Whether a file can have a style called `name`.
pub(crate) fn is_style_name(name: &str) -> bool {
    !name.is_empty() && name.chars().count() <= MAX_NAME && !name.contains(char::is_control)
}

/// Whether `id` is the id Word has for one of its own styles, which every
/// document knows.
pub fn is_style_of_word(id: &str) -> bool {
    builtin_paragraph_style(id, "").is_some()
        || builtin_character_style(id, "").is_some()
        || builtin_table_style_name(id).is_some()
}

/// Whether a new style may have the id `id`, when the ids in `taken` are;
/// `of_word`: it is the style Word has that id for.
pub(crate) fn may_be_its_id(id: &str, of_word: bool, taken: &HashSet<String>) -> bool {
    is_style_name(id)
        && !taken.contains(&id.to_ascii_lowercase())
        && (of_word || !is_style_of_word(id))
}

/// The id of a new style called `name`: its Latin letters and digits, as Word
/// makes it, with a number behind them where `taken` has that.
pub(crate) fn style_id_for(name: &str, taken: &HashSet<String>) -> String {
    let kept: String = name.chars().filter(char::is_ascii_alphanumeric).collect();
    let stem = match kept.is_empty() {
        true => "Style",
        false => &kept,
    };
    let plain = (!kept.is_empty()).then(|| kept.clone());
    plain
        .into_iter()
        .chain((1u32..).map(|n| format!("{stem}{n}")))
        .find(|id| may_be_its_id(id, false, taken))
        .unwrap_or_default()
}

/// Whether Word keeps `name` for a style of its own.
fn is_reserved_name(name: &str) -> bool {
    is_builtin_name(name) || is_builtin_table_name(name)
}
