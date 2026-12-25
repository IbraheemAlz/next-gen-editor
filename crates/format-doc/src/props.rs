// Modified from WordCraft (https://github.com/storytold/wordcraft) at commit
// 3a4770ef8ce037d2650c93e2d5764536549357c7, file crates/docbin/src/fmt.rs
// (character / paragraph sprms). Copyright (c) 2026 ArtCraft Team and the
// WordCraft contributors. Licensed under the MIT License or the Apache
// License, Version 2.0, at your option. Changes: re-expressed onto this
// engine's model (`SpanStyle`, `ParaProperties`); adds the right-to-left
// sprms (sprmCFBiDi, sprmPFBiDi) and the complex-script twins (sprmCFBoldBi,
// sprmCFItalicBi, sprmCHpsBi); physical (sprmPJc80) vs logical (sprmPJc)
// justification resolved against the paragraph's CASCADED direction;
// toggle operands kept as read and resolved against the style chain once
// the run's paragraph and character styles are known (issue #575); font
// slots kept as `ftc` indices into the font table; every measure is
// clamped to the engine's Word bounds (`engine::point_bounds`,
// `engine::MIN/MAX_FONT_SIZE_PT`); borders, shading, tab stops, automatic
// and contextual spacing (issues #626, #843) and what a special character
// stands for (issue #577) are read too. See THIRD-PARTY-NOTICES.md at the
// repository root.

//! Single property modifiers onto the engine model ([MS-DOC] 2.6.1
//! Character Properties, 2.6.2 Paragraph Properties).
//!
//! The same appliers read DIRECT formatting (the FKPs' `Chpx` /
//! `PapxInFkp`, a piece's `Prm`) and a style's own formatting (its
//! `UpxChpx` / `UpxPapx`, [`crate::styles`]): a style contributes its own
//! sprms only and the engine's one cascade (`engine::StyleCascade`) folds
//! the chain, exactly like a `.docx` style's `<w:pPr>` / `<w:rPr>`.

use engine::numbering::NumberingDefinitions;
use engine::tab_stops;
use engine::text_ground::{AUTOMATIC, NO_COLOR};
use engine::{
    Alignment, BorderStroke, CellBorders, GrabBag, LineHeight, MAX_POINT_FIELD_TWIPS,
    MAX_TAB_STOPS, NumPr, ParaProperties, SpanStyle, TabKind, TabLeader, TabStop, TextDirection,
    UnderlineStyle, VertAlign,
};

use crate::borders::{brc, brc80, shd, shd80};
use crate::ffn::FontTable;
use crate::frames::Frame;
use crate::le::{u16_at, u32_at};
use crate::revisions::{Change, Mark};
use crate::sprm::Prl;

// Character sprms (2.6.1).
const C_F_BOLD: u16 = 0x0835;
const C_F_ITALIC: u16 = 0x0836;
const C_F_STRIKE: u16 = 0x0837;
const C_F_SMALL_CAPS: u16 = 0x083A;
const C_F_CAPS: u16 = 0x083B;
const C_F_VANISH: u16 = 0x083C;
const C_F_D_STRIKE: u16 = 0x2A53;
const C_KUL: u16 = 0x2A3E;
const C_ICO: u16 = 0x2A42;
const C_CV: u16 = 0x6870;
const C_HPS: u16 = 0x4A43;
const C_ISS: u16 = 0x2A48;
const C_HIGHLIGHT: u16 = 0x2A0C;
const C_ISTD: u16 = 0x4A30;
const C_ISTD_PERMUTE: u16 = 0xCA31;
const C_RG_FTC0: u16 = 0x4A4F;
const C_RG_FTC2: u16 = 0x4A51;
const C_FTC_BI: u16 = 0x4A5E;
const C_F_BIDI: u16 = 0x085A;
const C_F_BOLD_BI: u16 = 0x085C;
const C_F_ITALIC_BI: u16 = 0x085D;
const C_HPS_BI: u16 = 0x4A61;
const C_DXA_SPACE: u16 = 0x8840;
const C_HPS_POS: u16 = 0x4845;
const C_CHAR_SCALE: u16 = 0x4852;
const C_HPS_KERN: u16 = 0x484B;
const C_KCD: u16 = 0x2A34;
/// The largest operand of `sprmCHpsKern` (2.6.1).
const MAX_KERN_HALF_PT: u16 = 3276;
const C_PLAIN: u16 = 0x2A33;
const C_F_SPEC: u16 = 0x0855;
const C_F_DATA: u16 = 0x0806;
const C_PIC_LOCATION: u16 = 0x6A03;
const C_SYMBOL: u16 = 0x6A09;
const C_F_OUTLINE: u16 = 0x0838;
const C_F_SHADOW: u16 = 0x0839;
const C_F_IMPRINT: u16 = 0x0854;
const C_F_EMBOSS: u16 = 0x0858;
const C_SHD80: u16 = 0x4866;
const C_SHD: u16 = 0xCA71;
const C_F_RMARK_INS: u16 = 0x0801;
const C_IBST_RMARK: u16 = 0x4804;
const C_DTTM_RMARK: u16 = 0x6805;
const C_F_RMARK_DEL: u16 = 0x0800;
const C_IBST_RMARK_DEL: u16 = 0x4863;
const C_DTTM_RMARK_DEL: u16 = 0x6864;
const C_WALL: u16 = 0x2A83;
const C_PROP_RMARK90: u16 = 0xCA57;
const C_PROP_RMARK: u16 = 0xCA89;

// Paragraph sprms (2.6.2).
const P_ISTD: u16 = 0x4600;
const P_ISTD_PERMUTE: u16 = 0xC601;
const P_JC80: u16 = 0x2403;
const P_JC: u16 = 0x2461;
const P_F_KEEP: u16 = 0x2405;
const P_F_KEEP_FOLLOW: u16 = 0x2406;
const P_F_PAGE_BREAK_BEFORE: u16 = 0x2407;
const P_F_WIDOW_CONTROL: u16 = 0x2431;
const P_OUT_LVL: u16 = 0x2640;
const P_DXA_LEFT80: u16 = 0x840F;
const P_DXA_LEFT: u16 = 0x845E;
const P_DXA_RIGHT80: u16 = 0x840E;
const P_DXA_RIGHT: u16 = 0x845D;
const P_DXA_LEFT1_80: u16 = 0x8411;
const P_DXA_LEFT1: u16 = 0x8460;
const P_DYA_BEFORE: u16 = 0xA413;
const P_DYA_AFTER: u16 = 0xA414;
const P_DYA_LINE: u16 = 0x6412;
const P_F_BIDI: u16 = 0x2441;
const P_ILVL: u16 = 0x260A;
const P_ILFO: u16 = 0x460B;
const P_F_NO_LINE_NUMB: u16 = 0x240C;
const P_F_NO_AUTO_HYPH: u16 = 0x242A;
const P_CHG_TABS_PAPX: u16 = 0xC60D;
const P_CHG_TABS: u16 = 0xC615;
/// The top, leading, bottom, trailing and between borders ([`Edge`]), as
/// Word 97 wrote them and as later versions do.
const P_BRC_TOP80: u16 = 0x6424;
const P_BRC_BETWEEN80: u16 = 0x6428;
const P_BRC_TOP: u16 = 0xC64E;
const P_BRC_BETWEEN: u16 = 0xC652;
const P_SHD80: u16 = 0x442D;
const P_SHD: u16 = 0xC64D;
const P_F_DYA_BEFORE_AUTO: u16 = 0x245B;
const P_F_DYA_AFTER_AUTO: u16 = 0x245C;
const P_F_CONTEXTUAL_SPACING: u16 = 0x246D;
const P_WALL: u16 = 0x2664;
const P_PROP_RMARK: u16 = 0xC66F;

/// `sprmPIlfo`: "no list", as Word 97 converted it from older files.
const ILFO_NONE: i16 = -2047;
/// `sprmPIlvl`: the list skips the paragraph.
const ILVL_SKIPPED: u8 = 0x0C;
/// The deepest list level.
const MAX_ILVL: u8 = 8;
/// The styles of a paragraph and of text that name none (2.4.6.6).
const ISTD_NORMAL: u16 = 0;
const ISTD_DEFAULT_CHARACTER: u16 = 10;
/// A tab stop is taken away by a position at most this far from it.
const TAB_REACH: i32 = 25;

/// Word's 16-colour `Ico` palette (2.9.119 Ico); index 0 is "automatic".
const ICO: [[u8; 3]; 17] = [
    [0, 0, 0],
    [0, 0, 0],
    [0, 0, 255],
    [0, 255, 255],
    [0, 255, 0],
    [255, 0, 255],
    [255, 0, 0],
    [255, 255, 0],
    [255, 255, 255],
    [0, 0, 128],
    [0, 128, 128],
    [0, 128, 0],
    [128, 0, 128],
    [128, 0, 0],
    [128, 128, 0],
    [128, 128, 128],
    [192, 192, 192],
];

/// The colour of an `Ico` (2.9.119), `None` for "automatic" (0) — for
/// `sprmCHighlight`, no highlight — and for a value outside the palette.
pub(crate) fn ico_rgb(i: u8) -> Option<[u8; 4]> {
    match i {
        0 => None,
        i => ICO.get(usize::from(i)).map(|[r, g, b]| [*r, *g, *b, 255]),
    }
}

pub(crate) fn i16_of(p: &Prl) -> Option<i16> {
    crate::le::u16_at(p.operand, 0).map(|v| v as i16)
}

pub(crate) fn u16_of(p: &Prl) -> Option<u16> {
    crate::le::u16_at(p.operand, 0)
}

/// A `Bool8` operand: any nonzero byte is on.
pub(crate) fn bool8(p: &Prl) -> Option<bool> {
    p.operand.first().map(|&v| v != 0)
}

/// A ToggleOperand (2.9.327) as read: 0x00 off, 0x01 on, 0x80 "the
/// style's value", 0x81 "the opposite of the style's value". The two
/// style-relative values can only be resolved once the run's paragraph
/// and character styles are known ([`CharProps::resolve`]). Any other
/// byte is invalid; it reads as on.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Toggle {
    Off,
    On,
    Style,
    NotStyle,
}

impl Toggle {
    fn of(p: &Prl) -> Option<Toggle> {
        Some(match *p.operand.first()? {
            0x00 => Toggle::Off,
            0x80 => Toggle::Style,
            0x81 => Toggle::NotStyle,
            _ => Toggle::On,
        })
    }

    /// Whether it is on where no style has a say.
    fn is_on(self) -> bool {
        matches!(self, Toggle::On | Toggle::NotStyle)
    }

    /// The value at this level: `style` is what this level starts from
    /// (`None`: whatever the levels under it give, said by saying nothing),
    /// `shown` what the text would show without this sprm.
    fn resolve(self, style: Option<bool>, shown: bool) -> Option<bool> {
        match self {
            Toggle::Off => Some(false),
            Toggle::On => Some(true),
            Toggle::Style => style,
            Toggle::NotStyle => Some(!shown),
        }
    }
}

/// The character properties ToggleOperands drive, by index.
const T_BOLD: usize = 0;
const T_ITALIC: usize = 1;
const T_STRIKE: usize = 2;
const T_BOLD_CS: usize = 3;
const T_ITALIC_CS: usize = 4;
const T_CAPS: usize = 5;
const T_SMALL_CAPS: usize = 6;
const T_VANISH: usize = 7;
const T_RTL: usize = 8;
const TOGGLED: usize = 9;

/// The engine slot of toggled property `i`.
fn toggled(s: &mut SpanStyle, i: usize) -> &mut Option<bool> {
    match i {
        T_BOLD => &mut s.bold,
        T_ITALIC => &mut s.italic,
        T_STRIKE => &mut s.strike,
        T_BOLD_CS => &mut s.bold_cs,
        T_ITALIC_CS => &mut s.italic_cs,
        T_CAPS => &mut s.caps,
        T_VANISH => &mut s.vanish,
        T_RTL => &mut s.rtl,
        _ => &mut s.small_caps,
    }
}

/// Half-points → points, held to Word's character size bounds.
fn half_points(hps: u16) -> f32 {
    engine::clamp_font_size_pt(f32::from(hps) / 2.0)
}

/// What a character stands for when it is no text (`sprmCFSpec` and the
/// sprms that go with it, 2.6.1).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(crate) struct Special {
    /// `sprmCFSpec`: the character has a meaning of its own.
    pub(crate) on: bool,
    /// `sprmCFData`: a picture character (0x01) holds other data (a form
    /// field's, a link's).
    pub(crate) data: bool,
    /// `sprmCPicLocation`: where in the Data stream the picture is.
    pub(crate) picture: Option<u32>,
    /// `sprmCSymbol`: the font (an `ftc`) and the character in it.
    pub(crate) symbol: Option<(u16, u16)>,
}

/// What the model has no field for, and the child of `<w:rPr>` that says it:
/// kept for the next save, as that of a `.docx`.
const EFFECTS: [(u16, &str); 5] = [
    (C_F_D_STRIKE, "dstrike"),
    (C_F_OUTLINE, "outline"),
    (C_F_SHADOW, "shadow"),
    (C_F_EMBOSS, "emboss"),
    (C_F_IMPRINT, "imprint"),
];

/// `<w:em w:val>` for the emphasis mark `kcd` of `sprmCKcd`; `None` for a value
/// that names none.
fn emphasis_mark(kcd: u8) -> Option<&'static str> {
    ["none", "dot", "comma", "circle", "underDot"]
        .get(usize::from(kcd))
        .copied()
}

/// The character formatting of one level (a run's direct `Chpx` and its
/// piece's `Prm`, or a style's `UpxChpx`) as read: plain values already
/// on `style`; the toggles, the fonts and the character style still as
/// their operands, which [`Self::resolve`] turns into the engine style.
#[derive(Debug, Clone, Default, PartialEq)]
pub(crate) struct CharProps {
    style: SpanStyle,
    /// The last ToggleOperand of each toggled property ([`toggled`]).
    toggles: [Option<Toggle>; TOGGLED],
    effects: [Option<Toggle>; EFFECTS.len()],
    /// `sprmCKcd`: the mark on each letter, by its name in a `.docx`.
    emphasis: Option<&'static str>,
    /// `sprmCIstd`: the character style (an `istd` into the STSH).
    pub(crate) istd: Option<u16>,
    /// `sprmCRgFtc0` (ASCII) / `sprmCRgFtc2` (other, high-ANSI) /
    /// `sprmCFtcBi` (complex script): `ftc` indices into the font table.
    /// (`sprmCRgFtc1`, the East Asian slot, has no model field.)
    ftc_ascii: Option<u16>,
    ftc_other: Option<u16>,
    ftc_bi: Option<u16>,
    /// `sprmCShd80` / `sprmCShd`: the colour behind the text where no
    /// highlight is.
    shading: Option<[u8; 4]>,
    pub(crate) special: Special,
    /// The text was inserted, was deleted, got other formatting.
    pub(crate) inserted: Mark,
    pub(crate) deleted: Mark,
    pub(crate) change: Change<CharProps>,
}

impl CharProps {
    /// The font of a list marker: the ASCII one, else another it names.
    pub(crate) fn font(&self) -> Option<u16> {
        self.ftc_ascii.or(self.ftc_other).or(self.ftc_bi)
    }

    /// Apply one character sprm (any other sprm is ignored).
    pub(crate) fn apply(&mut self, p: &Prl) {
        let toggle = Toggle::of(p);
        if let Some(i) = EFFECTS.iter().position(|(op, _)| *op == p.op) {
            self.effects[i] = toggle;
        }
        let s = &mut self.style;
        match p.op {
            C_F_BOLD => self.toggles[T_BOLD] = toggle,
            C_F_ITALIC => self.toggles[T_ITALIC] = toggle,
            C_F_STRIKE | C_F_D_STRIKE => self.toggles[T_STRIKE] = toggle,
            C_F_BOLD_BI => self.toggles[T_BOLD_CS] = toggle,
            C_F_ITALIC_BI => self.toggles[T_ITALIC_CS] = toggle,
            C_F_CAPS => self.toggles[T_CAPS] = toggle,
            C_F_SMALL_CAPS => self.toggles[T_SMALL_CAPS] = toggle,
            C_F_VANISH => self.toggles[T_VANISH] = toggle,
            C_F_BIDI => self.toggles[T_RTL] = toggle,
            /* Kul (2.9.135), mapped by meaning onto the variants the
            renderer draws — the same folding the .docx reader applies to
            `w:u/@w:val`. */
            C_KUL => {
                s.underline = Some(match p.operand.first().copied().unwrap_or(0) {
                    0x00 => UnderlineStyle::None,
                    0x03 | 0x2B => UnderlineStyle::Double,
                    0x04 | 0x14 => UnderlineStyle::Dotted,
                    0x07 | 0x09 | 0x0A | 0x17 | 0x19 | 0x1A | 0x27 | 0x37 => UnderlineStyle::Dashed,
                    0x0B | 0x1B => UnderlineStyle::Wavy,
                    _ => UnderlineStyle::Single,
                });
            }
            /* An Ico, 0 = automatic: over what a style gives (issue #1070). */
            C_ICO => {
                s.color = match p.operand.first().copied().unwrap_or(0) {
                    0 => Some(AUTOMATIC),
                    ico => ico_rgb(ico),
                }
            }
            /* COLORREF (2.9.43): red, green, blue, fAuto (0xFF = automatic). */
            C_CV => {
                if let [r, g, b, auto, ..] = p.operand {
                    let named = [*r, *g, *b, 255];
                    s.color = Some(if *auto == 0xFF { AUTOMATIC } else { named });
                }
            }
            /* sprmCHighlight: an Ico, 0 = no highlight. */
            C_HIGHLIGHT => {
                s.highlight = match p.operand.first().copied().unwrap_or(0) {
                    0 => Some(NO_COLOR),
                    ico => ico_rgb(ico),
                }
            }
            /* sprmCIss: 0 normal, 1 superscript, 2 subscript. */
            C_ISS => {
                s.vert_align = Some(match p.operand.first().copied() {
                    Some(1) => VertAlign::Superscript,
                    Some(2) => VertAlign::Subscript,
                    _ => VertAlign::Baseline,
                });
            }
            C_HPS => {
                if let Some(h) = u16_of(p) {
                    s.font_size = Some(half_points(h));
                }
            }
            C_HPS_BI => {
                if let Some(h) = u16_of(p) {
                    s.font_size_cs = Some(half_points(h));
                }
            }
            /* Issue #855 — character spacing (twips), position (half-points)
            and scale (percent). */
            C_DXA_SPACE => {
                if let Some(v) = u16_of(p) {
                    s.advanced.spacing_twips = Some(i32::from(v as i16));
                    s.advanced = s.advanced.clamped();
                }
            }
            C_HPS_POS => {
                if let Some(v) = u16_of(p) {
                    s.advanced.position_half_pt = Some(i32::from(v as i16));
                    s.advanced = s.advanced.clamped();
                }
            }
            C_CHAR_SCALE => {
                if let Some(v) = u16_of(p).and_then(|v| engine::said_char_scale(v.into())) {
                    s.advanced.scale_pct = Some(v);
                }
            }
            /* Issue #912 — the size, in half-points, from which on pairs of
            letters are kerned; 0 is never. */
            C_HPS_KERN => {
                if let Some(from) = u16_of(p).filter(|from| *from <= MAX_KERN_HALF_PT) {
                    s.typography.kern_from_half_pt = Some(from);
                }
            }
            C_KCD => {
                let mark = p.operand.first().and_then(|kcd| emphasis_mark(*kcd));
                self.emphasis = mark.or(self.emphasis);
            }
            C_SHD80 => self.shading = shd80(p.operand).flatten(),
            C_SHD => self.shading = fill_said(p),
            C_ISTD => {
                self.reset();
                self.istd = u16_of(p);
            }
            C_ISTD_PERMUTE => {
                if let Some(istd) = permuted(p, self.istd.unwrap_or(ISTD_DEFAULT_CHARACTER)) {
                    self.istd = Some(istd);
                }
            }
            C_RG_FTC0 => self.ftc_ascii = u16_of(p),
            C_RG_FTC2 => self.ftc_other = u16_of(p),
            C_FTC_BI => self.ftc_bi = u16_of(p),
            C_F_RMARK_INS => self.inserted.on = toggle.is_some_and(Toggle::is_on),
            C_IBST_RMARK => self.inserted.by.author = u16_of(p).unwrap_or(0),
            C_DTTM_RMARK => self.inserted.by.when = u32_at(p.operand, 0).unwrap_or(0),
            C_F_RMARK_DEL => self.deleted.on = toggle.is_some_and(Toggle::is_on),
            C_IBST_RMARK_DEL => self.deleted.by.author = u16_of(p).unwrap_or(0),
            C_DTTM_RMARK_DEL => self.deleted.by.when = u32_at(p.operand, 0).unwrap_or(0),
            C_WALL => {
                let mut change = std::mem::take(&mut self.change);
                change.wall(bool8(p), || self.clone());
                self.change = change;
            }
            C_PROP_RMARK | C_PROP_RMARK90 => self.change.mark(p),
            C_F_SPEC => self.special.on = toggle.is_some_and(|t| t != Toggle::Off),
            C_F_DATA => self.special.data = bool8(p).unwrap_or(false),
            C_PIC_LOCATION => self.special.picture = u32_at(p.operand, 0),
            /* CSymbolOperand (2.9.47): ftc, xchar. */
            C_SYMBOL => {
                self.special.symbol = u16_of(p).zip(crate::le::u16_at(p.operand, 2));
            }
            C_PLAIN => self.reset(),
            _ => {}
        }
    }

    /// Back to the paragraph style (`sprmCPlain`; `sprmCIstd` begins with
    /// it), but for what the character is, its tracked changes and the two
    /// properties the specification keeps with them.
    fn reset(&mut self) {
        let mut toggles = [None; TOGGLED];
        toggles[T_RTL] = self.toggles[T_RTL];
        *self = CharProps {
            style: SpanStyle {
                highlight: self.style.highlight,
                ..SpanStyle::default()
            },
            toggles,
            special: self.special,
            inserted: self.inserted,
            deleted: self.deleted,
            change: std::mem::take(&mut self.change),
            ..CharProps::default()
        };
    }

    /// The engine span style of this level on top of `base` (for a run: the
    /// id of its character style, `char_style`, and nothing else; 0x80, "the
    /// style's value", therefore says nothing). `shown` is everything the
    /// text shows without this level (document defaults → paragraph style
    /// chain → character style chain): what 0x81 turns around. A run's span
    /// is therefore `.docx`'s: the character style's id plus the direct
    /// formatting, the styles folded at layout (`build_style_spans`).
    pub(crate) fn resolve(
        &self,
        base: &SpanStyle,
        shown: &SpanStyle,
        fonts: &FontTable,
    ) -> SpanStyle {
        let mut own = self.style.clone();
        own.bg_color = self.shading;
        let (mut base_view, mut shown_view) = (base.clone(), shown.clone());
        for (i, t) in self.toggles.iter().enumerate() {
            if let Some(t) = t {
                let style = *toggled(&mut base_view, i);
                let on = toggled(&mut shown_view, i).unwrap_or(false);
                *toggled(&mut own, i) = t.resolve(style, on);
            }
        }
        for ((_, name), effect) in EFFECTS.iter().zip(self.effects) {
            let says = match effect {
                Some(Toggle::On | Toggle::NotStyle) => format!("<w:{name}/>"),
                Some(Toggle::Off) => format!("<w:{name} w:val=\"0\"/>"),
                Some(Toggle::Style) | None => continue,
            };
            GrabBag::push_into(&mut own.grab_bag, says.into_bytes());
        }
        let kern = own.typography.kern_from_half_pt;
        let named = [
            kern.map(|from| format!("<w:kern w:val=\"{from}\"/>")),
            self.emphasis
                .map(|mark| format!("<w:em w:val=\"{mark}\"/>")),
        ];
        for says in named.into_iter().flatten() {
            GrabBag::push_into(&mut own.grab_bag, says.into_bytes());
        }
        /* The Latin slot: the ASCII font, else the high-ANSI one (the
        `.docx` reader's `w:ascii`, else `w:hAnsi`). */
        if let Some(fam) = self
            .ftc_ascii
            .or(self.ftc_other)
            .and_then(|f| fonts.family(f))
        {
            own.font_family = Some(fam);
        }
        if let Some(fam) = self.ftc_bi.and_then(|f| fonts.family(f)) {
            own.font_family_cs = Some(fam);
        }
        base.clone().merged_with(own)
    }
}

/// The paragraph formatting of one level (a paragraph's `PapxInFkp` and
/// its piece's `Prm`, or a style's `UpxPapx`) while its sprms are applied.
#[derive(Debug, Clone, Default)]
pub(crate) struct ParaProps {
    pub(crate) props: ParaProperties,
    /// The paragraph style: `PapxInFkp`'s `istd` (2.9.112 GrpPrlAndIstd),
    /// or a later `sprmPIstd`.
    pub(crate) istd: Option<u16>,
    /// The last justification sprm: `(jc, physical)`. Resolved once the
    /// paragraph's direction is known ([`Self::finish`]): a physical
    /// value depends on it, and it may come from a later sprm or from a
    /// style.
    jc: Option<(u8, bool)>,
    /// Table membership: the paragraph's table depth and whether its
    /// mark ends a cell or a row ([`crate::table`]).
    pub(crate) table: crate::table::Membership,
    /// `sprmPIlfo` and `sprmPIlvl`, which [`Self::finish`] reads.
    ilfo: Option<i16>,
    ilvl: Option<u8>,
    /// The borders by [`P_BRC_TOP80`]'s order.
    edges: [Option<BorderStroke>; 5],
    /// What the level does to the tab stops under it.
    tabs: Vec<TabChange>,
    /// The frame the paragraph stands in.
    pub(crate) frame: Frame,
    /// The paragraph got other formatting.
    pub(crate) change: Change<ParaProps>,
}

/// One step of `sprmPChgTabs` / `sprmPChgTabsPapx` (2.9.182, 2.9.183).
#[derive(Debug, Clone, Copy)]
enum TabChange {
    /// Take away the stops within `reach` of `at`, in twips.
    Clear {
        at: i32,
        reach: i32,
    },
    Set(TabStop),
}

/// The style that the `SPPOperand` (2.9.257) of `p` puts in the place of
/// `istd`; `None` when it leaves that one alone. The operand: a size, a byte
/// that says nothing, the first and the last style it is about, and the new
/// one of each.
fn permuted(p: &Prl, istd: u16) -> Option<u16> {
    let b = after_size(p)?;
    let (first, last) = (u16_at(b, 1)?, u16_at(b, 3)?);
    let i = istd.checked_sub(first).filter(|_| istd <= last)?;
    u16_at(b, 5 + 2 * usize::from(i))
}

/// The colour behind text a `Shd` says, a run's (issue #1026) or a paragraph's
/// (#1146): no fill is "none" over what a style gives; nil says nothing (as
/// `<w:shd>`).
fn fill_said(p: &Prl<'_>) -> Option<[u8; 4]> {
    let said = after_size(p).and_then(shd).flatten();
    said.map(|fill| fill.unwrap_or(NO_COLOR))
}

/// The bytes behind the size byte of an operand of variable size.
fn after_size<'b>(p: &Prl<'b>) -> Option<&'b [u8]> {
    p.operand.get(1..)
}

/// The steps in a `PChgTabsDel` (2.9.180; `PChgTabsDelClose`, 2.9.181, when
/// `reaches`) and the `PChgTabsAdd` (2.9.179) behind it. An operand cut short
/// ends where its bytes do.
fn tab_changes(b: &[u8], reaches: bool, out: &mut Vec<TabChange>) -> Option<()> {
    let twips = |b: &[u8], i: usize| u16_at(b, 2 * i).map(|v| i32::from(v as i16));
    let n = usize::from(*b.first()?);
    let gone = b.get(1..1 + 2 * n)?;
    let mut rest = b.get(1 + 2 * n..)?;
    let reach = match reaches {
        true => {
            let reach = rest.get(..2 * n)?;
            rest = &rest[2 * n..];
            reach
        }
        false => &[],
    };
    for i in 0..n {
        out.push(TabChange::Clear {
            at: twips(gone, i)?.clamp(-MAX_POINT_FIELD_TWIPS, MAX_POINT_FIELD_TWIPS),
            reach: twips(reach, i).unwrap_or(0).max(TAB_REACH),
        });
    }
    let n = usize::from(*rest.first()?);
    let kinds = rest.get(1 + 2 * n..1 + 3 * n)?;
    for (i, tbd) in kinds.iter().enumerate() {
        let at = twips(&rest[1..], i)?.clamp(-MAX_POINT_FIELD_TWIPS, MAX_POINT_FIELD_TWIPS);
        /* TBD (2.9.310): jc (2.9.300) in three bits, tlc (2.9.301) in the
        next three. */
        let kind = match tbd & 7 {
            1 => TabKind::Center,
            2 => TabKind::Right,
            3 => TabKind::Decimal,
            4 => TabKind::Bar,
            _ => TabKind::Left,
        };
        let leader = match (tbd >> 3) & 7 {
            _ if kind == TabKind::Bar => TabLeader::None,
            1 => TabLeader::Dot,
            2 => TabLeader::Hyphen,
            3 => TabLeader::Underscore,
            4 => TabLeader::Heavy,
            5 => TabLeader::MiddleDot,
            _ => TabLeader::None,
        };
        out.push(TabChange::Set(TabStop {
            position_pt: at as f32 / 20.0,
            kind,
            leader,
        }));
    }
    Some(())
}

/// What a level that makes `changes` to the tab stops `under` it says itself,
/// as a `.docx` does (`engine::tab_stops`): its own stops, and a cleared one
/// for each it takes away. One it does not find here is its list level's.
fn level_stops(under: &[TabStop], changes: &[TabChange]) -> Vec<TabStop> {
    let twips = |s: &TabStop| (s.position_pt * 20.0).round() as i32;
    let mut stops: Vec<TabStop> = tab_stops::shown(under).copied().collect();
    let mut elsewhere: Vec<TabStop> = Vec::new();
    for change in changes {
        match *change {
            TabChange::Clear { at, reach } => {
                let before = stops.len();
                stops.retain(|s| (twips(s) - at).abs() > reach);
                if stops.len() == before && elsewhere.len() < MAX_TAB_STOPS {
                    elsewhere.push(TabStop {
                        position_pt: at as f32 / 20.0,
                        kind: TabKind::Clear,
                        leader: TabLeader::None,
                    });
                }
            }
            TabChange::Set(stop) => {
                stops.retain(|s| twips(s) != twips(&stop));
                if stops.len() < MAX_TAB_STOPS {
                    stops.push(stop);
                }
            }
        }
    }
    elsewhere.retain(|c| !stops.iter().any(|s| twips(s) == twips(c)));
    stops.extend(elsewhere);
    tab_stops::own_for(&stops, under, &[])
}

impl ParaProps {
    /// The tab stops this level sets by itself.
    pub(crate) fn own_tab_stops(&self) -> Vec<TabStop> {
        let own = level_stops(&[], &self.tabs);
        tab_stops::shown(&own).copied().collect()
    }

    /// Nothing but the paragraph style `istd`.
    pub(crate) fn of_style(istd: Option<u16>) -> ParaProps {
        ParaProps {
            istd,
            ..ParaProps::default()
        }
    }

    /// Take the paragraph style `istd` (`sprmPIstd`): the style brings all
    /// of its formatting, so what the paragraph said of its own before is
    /// gone (issue #1093), but for its place in a table and how it was before
    /// a tracked change.
    fn take_style(&mut self, istd: u16) {
        *self = ParaProps {
            table: self.table,
            change: std::mem::take(&mut self.change),
            ..ParaProps::of_style(Some(istd))
        };
    }

    /// Apply one paragraph sprm (any other sprm is ignored).
    pub(crate) fn apply(&mut self, p: &Prl) {
        let props = &mut self.props;
        let signed = |p: &Prl| {
            i16_of(p).map(|v| i32::from(v).clamp(-MAX_POINT_FIELD_TWIPS, MAX_POINT_FIELD_TWIPS))
        };
        let unsigned = |p: &Prl| u16_of(p).map(|v| i32::from(v).min(MAX_POINT_FIELD_TWIPS));
        match p.op {
            P_ISTD => {
                if let Some(istd) = u16_of(p) {
                    self.take_style(istd);
                }
            }
            P_ISTD_PERMUTE => {
                if let Some(istd) = permuted(p, self.istd.unwrap_or(ISTD_NORMAL)) {
                    self.take_style(istd);
                }
            }
            P_WALL => {
                let mut change = std::mem::take(&mut self.change);
                change.wall(bool8(p), || self.clone());
                self.change = change;
            }
            P_PROP_RMARK => self.change.mark(p),
            P_JC80 => self.jc = p.operand.first().map(|&v| (v, true)),
            P_JC => self.jc = p.operand.first().map(|&v| (v, false)),
            P_F_KEEP => props.keep_lines = bool8(p),
            P_F_KEEP_FOLLOW => props.keep_next = bool8(p),
            P_F_PAGE_BREAK_BEFORE => props.page_break_before = bool8(p),
            P_F_WIDOW_CONTROL => props.widow_control = bool8(p),
            /* sprmPOutLvl: 0-8 an outline level, 9 body text — the values
            OOXML's `w:outlineLvl` takes. */
            P_OUT_LVL => props.outline_level = p.operand.first().map(|&v| v.min(9)),
            /* The logical (leading / trailing) indents; the 80 forms are
            Word 97's spelling of the same values. */
            P_DXA_LEFT | P_DXA_LEFT80 => {
                if let Some(v) = signed(p) {
                    props.indent.set_start(v);
                }
            }
            P_DXA_RIGHT | P_DXA_RIGHT80 => {
                if let Some(v) = signed(p) {
                    props.indent.set_end(v);
                }
            }
            /* dxaLeft1: the first line's offset from the left indent; a
            negative value is a hanging indent. */
            P_DXA_LEFT1 | P_DXA_LEFT1_80 => {
                if let Some(v) = signed(p) {
                    if v < 0 {
                        props.indent.set_hanging(-v);
                    } else {
                        props.indent.set_first_line(v);
                    }
                }
            }
            P_DYA_BEFORE => {
                if let Some(v) = unsigned(p) {
                    props.set_space_before(v);
                }
            }
            P_DYA_AFTER => {
                if let Some(v) = unsigned(p) {
                    props.set_space_after(v);
                }
            }
            /* LSPD (2.9.150): dyaLine (i16) then fMultLinespace (i16). A
            multiple is in 240ths of a line, exactly OOXML's `auto` rule;
            otherwise twips, "at least" when positive, "exactly" (the
            magnitude) when negative. */
            P_DYA_LINE => {
                if let Some(v) = i16_of(p) {
                    let mult = crate::le::u16_at(p.operand, 2) == Some(1);
                    let v = i32::from(v);
                    props.line_height = Some(if mult {
                        LineHeight::Auto {
                            twips: v.abs().clamp(15, MAX_POINT_FIELD_TWIPS),
                        }
                    } else if v < 0 {
                        LineHeight::Exact {
                            twips: v.abs().min(MAX_POINT_FIELD_TWIPS),
                        }
                    } else {
                        LineHeight::AtLeast {
                            twips: v.min(MAX_POINT_FIELD_TWIPS),
                        }
                    });
                }
            }
            P_F_BIDI => {
                props.direction = Some(match p.operand.first().copied() {
                    Some(0) | None => TextDirection::Ltr,
                    Some(_) => TextDirection::Rtl,
                });
            }
            P_ILFO => self.ilfo = i16_of(p),
            P_ILVL => self.ilvl = p.operand.first().copied(),
            /* The number beside an automatic gap does not count. */
            P_F_DYA_BEFORE_AUTO => props.auto_spacing.before = bool8(p),
            P_F_DYA_AFTER_AUTO => props.auto_spacing.after = bool8(p),
            P_F_CONTEXTUAL_SPACING => props.contextual_spacing = bool8(p),
            P_F_NO_LINE_NUMB => props.suppress_line_numbers = bool8(p),
            P_F_NO_AUTO_HYPH => props.suppress_auto_hyphens = bool8(p),
            P_SHD80 => props.shading = shd80(p.operand).flatten(),
            P_SHD => props.shading = fill_said(p),
            P_BRC_TOP80..=P_BRC_BETWEEN80 => {
                self.edges[usize::from(p.op - P_BRC_TOP80)] = brc80(p.operand, true);
            }
            P_BRC_TOP..=P_BRC_BETWEEN => {
                let stroke = after_size(p).and_then(|b| brc(b, true));
                self.edges[usize::from(p.op - P_BRC_TOP)] = stroke;
            }
            P_CHG_TABS_PAPX | P_CHG_TABS => {
                if let Some(b) = after_size(p) {
                    tab_changes(b, p.op == P_CHG_TABS, &mut self.tabs);
                }
            }
            _ => {
                if !self.frame.apply(p) {
                    self.table.apply(p);
                }
            }
        }
    }

    /// The final properties of this level over `under`, what the styles
    /// under it give, in a document with these `lists`. A logical value
    /// (sprmPJc) is relative to the reading order, like the engine's `Start`
    /// / `End`; a physical one (sprmPJc80) is turned around for a
    /// right-to-left paragraph. The two have the first four in common: behind
    /// them the older one counts how far punctuation is compressed (issue
    /// #1271).
    pub(crate) fn finish(
        mut self,
        under: &ParaProperties,
        lists: &NumberingDefinitions,
    ) -> ParaProps {
        let direction = self.props.direction.or(under.direction);
        let rtl = direction == Some(TextDirection::Rtl);
        self.props.list_item = self.list(lists);
        self.props.tab_stops = level_stops(&under.tab_stops, &self.tabs);
        if self.edges.iter().any(Option::is_some) {
            /* The leading edge is the right one of a right-to-left
            paragraph. */
            let [top, leading, bottom, trailing, between] = std::mem::take(&mut self.edges);
            let (left, right) = match rtl {
                true => (trailing, leading),
                false => (leading, trailing),
            };
            self.props.borders = Some(CellBorders {
                top,
                left,
                bottom,
                right,
                inside_h: between,
                ..CellBorders::default()
            });
        }
        if let Some((jc, physical)) = self.jc {
            let flip = physical && rtl;
            self.props.alignment = Some(match jc {
                1 => Alignment::Center,
                0 if flip => Alignment::End,
                2 if flip => Alignment::Start,
                2 => Alignment::End,
                4 if !physical => Alignment::Distribute,
                5 if !physical => Alignment::MediumKashida,
                7 if !physical => Alignment::HighKashida,
                8 if !physical => Alignment::LowKashida,
                3..=9 => Alignment::Justify,
                _ => Alignment::Start,
            });
        }
        self
    }

    /// The list this level puts the paragraph in, or takes it out of. A
    /// negative index is one whose level leaves the paragraph's own indents
    /// alone, which own indents always are here.
    fn list(&self, lists: &NumberingDefinitions) -> Option<NumPr> {
        if self.ilvl == Some(ILVL_SKIPPED) || matches!(self.ilfo, Some(0 | ILFO_NONE)) {
            return Some(NumPr::NO_LIST);
        }
        let num_id = self.ilfo.map(|v| u32::from(v.unsigned_abs()));
        let list = NumPr {
            num_id: num_id.filter(|id| lists.num_instances.contains_key(id)),
            ilvl: self.ilvl.filter(|&l| l <= MAX_ILVL),
        };
        (list != NumPr::default()).then_some(list)
    }

    /// `true` for a paragraph in a list the document does not define.
    pub(crate) fn has_lost_list(&self, lists: &NumberingDefinitions) -> bool {
        self.ilfo.is_some_and(|v| {
            v != 0 && v != ILFO_NONE && !lists.num_instances.contains_key(&v.unsigned_abs().into())
        })
    }

    /// The properties as a paragraph's own. Those a `.docx` paragraph keeps
    /// as the bytes it was read from
    /// (`format_docx::schema::ct_ppr::ppr_child_is_read_only`) get theirs, or
    /// a save would lose them.
    pub(crate) fn direct(self) -> ParaProperties {
        let mut props = self.props;
        let bag = &mut props.grab_bag;
        let mut on_off = |name: &str, value: Option<bool>| {
            let off = match value {
                None => return,
                Some(true) => "",
                Some(false) => " w:val=\"0\"",
            };
            GrabBag::push_into(bag, format!("<w:{name}{off}/>").into_bytes());
        };
        on_off("widowControl", props.widow_control);
        on_off("suppressLineNumbers", props.suppress_line_numbers);
        on_off("suppressAutoHyphens", props.suppress_auto_hyphens);
        on_off("contextualSpacing", props.contextual_spacing);
        if let Some(level) = props.outline_level {
            let xml = format!("<w:outlineLvl w:val=\"{level}\"/>");
            GrabBag::push_into(bag, xml.into_bytes());
        }
        if let Some(frame) = self.frame.xml() {
            GrabBag::push_into(bag, frame.into_bytes());
        }
        props
    }
}
