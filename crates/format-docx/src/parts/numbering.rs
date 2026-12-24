//! `word/numbering.xml` — the list definitions, read into the engine's own
//! types ([`engine::numbering`]), which also count the items and render
//! their markers: an opened document and an edited one go by one rule
//! (issue #803).
//!
//! A list goes through two indirections:
//!
//! - `<w:abstractNum w:abstractNumId>` — a list definition: one `<w:lvl>`
//!   per level with its `<w:start>`, `<w:numFmt>`, `<w:lvlText>` (the marker
//!   template with `%N` placeholders), `<w:lvlRestart>`, `<w:isLgl>`, the
//!   place of the number (`<w:lvlJc>`, `<w:suff>`, issue #885), indents, tab
//!   stops and the number's own formatting (`<w:rPr>`, issue #886);
//! - `<w:num w:numId>` — what a paragraph's `<w:numPr>` names: one abstract
//!   definition, plus the `<w:lvlOverride>`s that restart or replace some of
//!   its levels.
//!
//! A list made with a Word list style takes a detour through `styles.xml`
//! (`<w:numStyleLink>`, issue #887): [`link_list_styles`].
//!
//! What a level says beyond the model (a picture bullet, the run properties
//! nothing shows, …) stays in the part: a save splices the
//! editor's own changes into the source bytes (`writer_numbering.rs`, issue
//! #765).

use crate::error::DocxError;
use crate::parts::styles::{StyleKind, StyleTable};
use crate::schema::ct_ppr::apply_ind;
use crate::schema::ct_rpr::{apply_rpr, attr_val, toggle_on};
use crate::schema::ct_tabs::TabsReader;
use engine::SpanStyle;
use engine::numbering::{
    AbstractNum, LvlAlign, LvlDef, LvlOverride, LvlSuffix, NumFmt, NumInstance,
    NumberingDefinitions,
};
use quick_xml::events::{BytesStart, Event};
use quick_xml::reader::Reader;

/// Read `word/numbering.xml`.
///
/// A definition nothing can name — no usable id — is left out, and so is a
/// num that names no abstract definition (its id is kept in
/// [`NumberingDefinitions::undefined_nums`], so no new list is given it). Of
/// two definitions with one id the last counts.
pub fn parse_numbering_xml(xml: &[u8]) -> Result<NumberingDefinitions, DocxError> {
    let mut reader = Reader::from_reader(xml);
    reader.config_mut().trim_text(false);
    let mut buf = Vec::new();
    let mut walk = Walk::default();
    loop {
        match reader.read_event_into(&mut buf)? {
            Event::Start(e) => walk.open(&e),
            Event::Empty(e) => {
                walk.open(&e);
                walk.close(e.name().as_ref());
            }
            Event::End(e) => walk.close(e.name().as_ref()),
            Event::Eof => break,
            _ => {}
        }
        buf.clear();
    }
    Ok(walk.out)
}

/// Give `lists` the nums the numbering styles of `styles.xml` name: where a
/// `<w:numStyleLink>` leads (`engine`'s `list_style_link`).
pub fn link_list_styles(lists: &mut NumberingDefinitions, styles: &StyleTable) {
    let numbering = styles
        .by_id
        .values()
        .filter(|style| style.kind == StyleKind::Numbering);
    lists.style_nums = numbering
        .filter_map(|style| Some((style.id.clone(), style.para.list_item?.num_id?)))
        .collect();
}

/// The definitions read so far, and the elements the walk stands in.
#[derive(Default)]
struct Walk {
    out: NumberingDefinitions,
    abstract_num: Option<AbstractNum>,
    num: Option<NumInstance>,
    /// The open `<w:num>` has named its abstract definition.
    bound: bool,
    level_override: Option<LvlOverride>,
    level: Option<LvlDef>,
    /// In the open level's `<w:pPr>` / `<w:rPr>`.
    in_ppr: bool,
    in_rpr: bool,
    tab_list: TabsReader,
    /// How deep the walk is in a `<w:pPrChange>` / `<w:rPrChange>`, whose
    /// content is the level's FORMER formatting.
    in_change: usize,
}

/// A `w:format` pattern shows the first numbers; Word's own are under forty
/// characters long.
const MAX_FORMAT_CHARS: usize = 255;

/// The pattern of a `<w:numFmt w:val="custom" w:format>`, a level's or the
/// notes' (issue #1339). Word writes it in an `mc:Choice`, and the nearest
/// standard format in the `mc:Fallback` behind it, for readers that do not
/// know patterns: such a `<w:numFmt>` does not replace the pattern.
pub(crate) fn custom_pattern(e: &BytesStart) -> Option<String> {
    let custom = attr_val(e, b"w:val").is_some_and(|token| token.trim() == "custom");
    let pattern = attr_val(e, b"w:format").filter(|_| custom)?;
    Some(pattern.chars().take(MAX_FORMAT_CHARS).collect())
}

/// `attr` of `e` as a number.
fn number<T: std::str::FromStr>(e: &BytesStart, attr: &[u8]) -> Option<T> {
    attr_val(e, attr)?.trim().parse().ok()
}

/// A level's first number: never below zero (MS-OI29500 §17.9.25 a).
fn start(e: &BytesStart) -> Option<i32> {
    number(e, b"w:val").map(|n: i32| n.max(0))
}

/// One property of a level's `<w:rPr>` (issue #886). No grab bag: what the
/// model does not hold stays in the part.
fn marker_property(name: &[u8], e: &BytesStart, level: &mut LvlDef) {
    /* The face a symbol font's code has its meaning by (issue #730). */
    if name == b"w:rFonts" && level.marker_font.is_none() {
        level.marker_font = [b"w:ascii".as_slice(), b"w:hAnsi", b"w:cs", b"w:eastAsia"]
            .into_iter()
            .filter_map(|slot| attr_val(e, slot))
            .find(|face| !face.trim().is_empty());
    }
    let mut style = level.marker_style.take().unwrap_or_default();
    match name {
        b"w:rStyle" => style.char_style = attr_val(e, b"w:val").filter(|id| !id.is_empty()),
        _ => apply_rpr(name, e, &mut style),
    }
    level.marker_style = (*style != SpanStyle::default()).then_some(style);
}

impl Walk {
    fn open(&mut self, e: &BytesStart) {
        let name = e.name();
        let name = name.as_ref();
        if self.in_change > 0 || matches!(name, b"w:pPrChange" | b"w:rPrChange") {
            self.in_change += 1;
            return;
        }
        let Some(level) = self.level.as_mut() else {
            self.open_outside_a_level(name, e);
            return;
        };
        match name {
            b"w:pPr" => self.in_ppr = true,
            b"w:rPr" => self.in_rpr = !self.in_ppr,
            b"w:ind" if self.in_ppr => apply_ind(e, &mut level.indent),
            b"w:tab" if self.in_ppr => self.tab_list.tab(e, &mut level.tab_stops),
            _ if self.in_rpr => marker_property(name, e, level),
            _ if self.in_ppr => {}
            b"w:start" => level.start = start(e).unwrap_or(level.start),
            b"w:numFmt" => {
                let token = attr_val(e, b"w:val").unwrap_or_default();
                level.num_fmt = match (custom_pattern(e), &level.num_fmt) {
                    (Some(pattern), _) => NumFmt::Custom(pattern),
                    (None, NumFmt::Custom(_)) => return,
                    (None, _) if token.is_empty() => return,
                    (None, _) => NumFmt::from_token(&token),
                };
            }
            b"w:lvlText" => level.lvl_text = attr_val(e, b"w:val").unwrap_or_default(),
            b"w:lvlRestart" => level.lvl_restart = number(e, b"w:val"),
            b"w:isLgl" => level.is_legal = toggle_on(e),
            b"w:pStyle" => level.style = attr_val(e, b"w:val").filter(|id| !id.is_empty()),
            b"w:suff" => {
                let token = attr_val(e, b"w:val").unwrap_or_default();
                level.suffix = LvlSuffix::from_token(&token);
            }
            b"w:lvlJc" => {
                let token = attr_val(e, b"w:val").unwrap_or_default();
                level.align = LvlAlign::from_token(&token);
            }
            _ => {}
        }
    }

    fn open_outside_a_level(&mut self, name: &[u8], e: &BytesStart) {
        match name {
            b"w:abstractNum" => {
                self.abstract_num = number(e, b"w:abstractNumId").map(|id| AbstractNum {
                    id,
                    ..AbstractNum::default()
                });
            }
            b"w:styleLink" | b"w:numStyleLink" => {
                if let Some(definition) = self.abstract_num.as_mut() {
                    let style = attr_val(e, b"w:val").filter(|id| !id.is_empty());
                    match name {
                        b"w:styleLink" => definition.style_link = style,
                        _ => definition.num_style_link = style,
                    }
                }
            }
            b"w:num" => {
                self.bound = false;
                self.num = number(e, b"w:numId").map(|num_id| NumInstance {
                    num_id,
                    abstract_num_id: 0,
                    overrides: Vec::new(),
                });
            }
            b"w:abstractNumId" => {
                if let Some(num) = self.num.as_mut()
                    && let Some(id) = number(e, b"w:val")
                {
                    num.abstract_num_id = id;
                    self.bound = true;
                }
            }
            b"w:lvlOverride" => {
                self.level_override = number(e, b"w:ilvl").map(|ilvl| LvlOverride {
                    ilvl,
                    ..LvlOverride::default()
                });
            }
            b"w:startOverride" => {
                if let Some(level) = self.level_override.as_mut() {
                    level.start_override = start(e);
                }
            }
            b"w:lvl" => {
                self.level = number(e, b"w:ilvl").map(|ilvl| LvlDef {
                    ilvl,
                    /* ECMA-376 §17.9.25 — a level that names no start
                    starts at zero. */
                    start: 0,
                    ..LvlDef::default()
                });
            }
            _ => {}
        }
    }

    fn close(&mut self, name: &[u8]) {
        if self.in_change > 0 {
            self.in_change -= 1;
            return;
        }
        match name {
            b"w:pPr" => self.in_ppr = false,
            b"w:rPr" => self.in_rpr = false,
            b"w:tabs" => self.tab_list.end(),
            b"w:lvl" => {
                let level = self.level.take();
                if let Some(o) = self.level_override.as_mut() {
                    o.lvl = level;
                } else if let Some(a) = self.abstract_num.as_mut() {
                    a.levels.extend(level);
                }
            }
            b"w:lvlOverride" => {
                if let Some(num) = self.num.as_mut() {
                    num.overrides.extend(self.level_override.take());
                }
            }
            b"w:num" => {
                if let Some(num) = self.num.take() {
                    if self.bound {
                        self.out.num_instances.insert(num.num_id, num);
                    } else {
                        self.out.undefined_nums.insert(num.num_id);
                    }
                }
            }
            b"w:abstractNum" => {
                if let Some(a) = self.abstract_num.take() {
                    self.out.abstract_nums.insert(a.id, a);
                }
            }
            _ => {}
        }
    }
}

#[cfg(test)]
#[path = "numbering_tests.rs"]
mod tests;
