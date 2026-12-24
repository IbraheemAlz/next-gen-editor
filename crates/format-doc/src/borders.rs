//! Borders and shading wherever they occur: table cells, paragraphs, pages,
//! text ([MS-DOC] 2.9.16 `Brc`, 2.9.17 `Brc80`, 2.9.22 `BrcType`; 2.9.247
//! `Shd`, 2.9.248 `Shd80`, 2.9.121 `Ipat`).
//!
//! The `80` structures are Word 97's. Word 2000 and later write both, the
//! newer one behind the older one, so the last one read counts.

use engine::{BorderStroke, BorderStyle, clamp_border_eighth_pt};

use crate::le::{u16_at, u32_at};
use crate::props::ico_rgb;

/// The artwork borders a page can have: `BrcType` 0x40 and the following
/// values, by their `ST_Border` names.
const ART: [&str; 164] = [
    "apples",
    "archedScallops",
    "babyPacifier",
    "babyRattle",
    "balloons3Colors",
    "balloonsHotAir",
    "basicBlackDashes",
    "basicBlackDots",
    "basicBlackSquares",
    "basicThinLines",
    "basicWhiteDashes",
    "basicWhiteDots",
    "basicWhiteSquares",
    "basicWideInline",
    "basicWideMidline",
    "basicWideOutline",
    "bats",
    "birds",
    "birdsFlight",
    "cabins",
    "cakeSlice",
    "candyCorn",
    "celticKnotwork",
    "certificateBanner",
    "chainLink",
    "champagneBottle",
    "checkedBarBlack",
    "checkedBarColor",
    "checkered",
    "christmasTree",
    "circlesLines",
    "circlesRectangles",
    "classicalWave",
    "clocks",
    "compass",
    "confetti",
    "confettiGrays",
    "confettiOutline",
    "confettiStreamers",
    "confettiWhite",
    "cornerTriangles",
    "couponCutoutDashes",
    "couponCutoutDots",
    "crazyMaze",
    "creaturesButterfly",
    "creaturesFish",
    "creaturesInsects",
    "creaturesLadyBug",
    "crossStitch",
    "cup",
    "decoArch",
    "decoArchColor",
    "decoBlocks",
    "diamondsGray",
    "doubleD",
    "doubleDiamonds",
    "earth1",
    "earth2",
    "eclipsingSquares1",
    "eclipsingSquares2",
    "eggsBlack",
    "fans",
    "film",
    "firecrackers",
    "flowersBlockPrint",
    "flowersDaisies",
    "flowersModern1",
    "flowersModern2",
    "flowersPansy",
    "flowersRedRose",
    "flowersRoses",
    "flowersTeacup",
    "flowersTiny",
    "gems",
    "gingerbreadMan",
    "gradient",
    "handmade1",
    "handmade2",
    "heartBalloon",
    "heartGray",
    "hearts",
    "heebieJeebies",
    "holly",
    "houseFunky",
    "hypnotic",
    "iceCreamCones",
    "lightBulb",
    "lightning1",
    "lightning2",
    "mapPins",
    "mapleLeaf",
    "mapleMuffins",
    "marquee",
    "marqueeToothed",
    "moons",
    "mosaic",
    "musicNotes",
    "northwest",
    "ovals",
    "packages",
    "palmsBlack",
    "palmsColor",
    "paperClips",
    "papyrus",
    "partyFavor",
    "partyGlass",
    "pencils",
    "people",
    "peopleWaving",
    "peopleHats",
    "poinsettias",
    "postageStamp",
    "pumpkin1",
    "pushPinNote2",
    "pushPinNote1",
    "pyramids",
    "pyramidsAbove",
    "quadrants",
    "rings",
    "safari",
    "sawtooth",
    "sawtoothGray",
    "scaredCat",
    "seattle",
    "shadowedSquares",
    "sharksTeeth",
    "shorebirdTracks",
    "skyrocket",
    "snowflakeFancy",
    "snowflakes",
    "sombrero",
    "southwest",
    "stars",
    "starsTop",
    "stars3d",
    "starsBlack",
    "starsShadowed",
    "sun",
    "swirligig",
    "tornPaper",
    "tornPaperBlack",
    "trees",
    "triangleParty",
    "triangles",
    "tribal1",
    "tribal2",
    "tribal3",
    "tribal4",
    "tribal5",
    "tribal6",
    "twistedLines1",
    "twistedLines2",
    "vine",
    "waveline",
    "weavingAngles",
    "weavingBraid",
    "weavingRibbon",
    "weavingStrips",
    "whiteFlowers",
    "woodwork",
    "xIllusions",
    "zanyTriangles",
    "zigZag",
    "zigZagStitch",
];
const FIRST_ART: u8 = 0x40;

/// The `ST_Border` token of a `BrcType` that the model keeps as
/// [`BorderStyle::Other`] — the names the `.docx` reader keeps for the
/// same line styles.
fn other_style(t: u8) -> Option<&'static str> {
    Some(match t {
        0x08 => "dotDash",
        0x09 => "dotDotDash",
        0x0A => "triple",
        0x0B => "thinThickSmallGap",
        0x0C => "thickThinSmallGap",
        0x0D => "thinThickThinSmallGap",
        0x0E => "thinThickMediumGap",
        0x0F => "thickThinMediumGap",
        0x10 => "thinThickThinMediumGap",
        0x11 => "thinThickLargeGap",
        0x12 => "thickThinLargeGap",
        0x13 => "thinThickThinLargeGap",
        0x14 => "wave",
        0x15 => "doubleWave",
        0x16 => "dashSmallGap",
        0x17 => "dashDotStroked",
        0x18 => "threeDEmboss",
        0x19 => "threeDEngrave",
        0x1A => "outset",
        0x1B => "inset",
        _ => return None,
    })
}

/// What `Brc80` (2.9.17) and `Brc` (2.9.16) both say about an edge.
struct Edge {
    brc_type: u8,
    width: u8,
    color: Option<[u8; 4]>,
    /// `dptSpace` (5 bits), `fShadow`, `fFrame`.
    flags: u8,
}

impl Edge {
    /// A `Brc80MayBeNil` (2.9.18): `0xFFFFFFFF` is nil, "no border".
    fn read80(b: &[u8]) -> Option<Edge> {
        let [width, brc_type, ico, flags]: [u8; 4] = b.get(..4)?.try_into().ok()?;
        let nil = u32_at(b, 0) == Some(u32::MAX);
        Some(Edge {
            brc_type: if nil { 0 } else { brc_type },
            width,
            color: ico_rgb(ico),
            flags: if nil { 0 } else { flags },
        })
    }

    /// A `Brc`: `cv`, `dptLineWidth`, `brcType`, then the flags.
    fn read(b: &[u8]) -> Option<Edge> {
        Some(Edge {
            color: colorref(b)?.map(|[r, g, bl]| [r, g, bl, 255]),
            width: *b.get(4)?,
            brc_type: *b.get(5)?,
            flags: *b.get(6)?,
        })
    }

    /// The stroke of an edge that is a line. `brcType` 0 is "no border": a
    /// set `None` stroke when `explicit`, else not set. 0xFF "MUST be
    /// ignored": not set.
    fn stroke(&self, explicit: bool) -> Option<BorderStroke> {
        let style = match self.brc_type {
            0x00 if explicit => {
                return Some(BorderStroke {
                    style: BorderStyle::None,
                    size_eighth_pt: 0,
                    ..Default::default()
                });
            }
            0x00 | 0xFF => return None,
            0x03 => BorderStyle::Double,
            0x06 => BorderStyle::Dotted,
            0x07 => BorderStyle::Dashed,
            t => match other_style(t) {
                Some(token) => BorderStyle::Other(token.to_string()),
                /* 0x01 single, 0x05 thin single, and the values the table
                does not list: a single line. */
                None => BorderStyle::Single,
            },
        };
        Some(self.drawn(style))
    }

    /// `dptLineWidth` is in eighths of a point, "values of less than 2 are
    /// considered to be equivalent to 2"; held to Word's 1/4 .. 6 pt.
    fn drawn(&self, style: BorderStyle) -> BorderStroke {
        let space = u16::from(self.flags & 0x1F);
        BorderStroke {
            size_eighth_pt: clamp_border_eighth_pt(&style, u16::from(self.width)),
            style,
            color: self.color,
            color_theme: None,
            space_pt: (space > 0).then_some(space),
            shadow: self.flags & 0x20 != 0,
            frame: self.flags & 0x40 != 0,
        }
    }

    /// An edge of a page border: a line like every other, or a row of small
    /// pictures (then the second value is `true`), whose width is in whole
    /// points here as in `w:sz`. "None" is an edge that is not there.
    fn of_page(&self) -> Option<(BorderStroke, bool)> {
        let art = self
            .brc_type
            .checked_sub(FIRST_ART)
            .and_then(|i| ART.get(usize::from(i)));
        match art {
            Some(name) => Some((self.drawn(BorderStyle::Other((*name).to_string())), true)),
            None => Some((self.stroke(false)?, false)),
        }
    }
}

/// The stroke of a `Brc80`. A nil or "none" edge is a set `None` stroke
/// when `explicit` (it takes an inherited line away), else not set.
pub(crate) fn brc80(b: &[u8], explicit: bool) -> Option<BorderStroke> {
    Edge::read80(b)?.stroke(explicit)
}

/// [`brc80`] for a `Brc`.
pub(crate) fn brc(b: &[u8], explicit: bool) -> Option<BorderStroke> {
    Edge::read(b)?.stroke(explicit)
}

/// An edge of a page border from a `Brc80`, and whether it is artwork.
pub(crate) fn page_brc80(b: &[u8]) -> Option<(BorderStroke, bool)> {
    Edge::read80(b)?.of_page()
}

/// [`page_brc80`] for a `Brc`.
pub(crate) fn page_brc(b: &[u8]) -> Option<(BorderStroke, bool)> {
    Edge::read(b)?.of_page()
}

/// A `COLORREF` (2.9.43): red, green, blue, `fAuto` (0xFF = automatic).
fn colorref(b: &[u8]) -> Option<Option<[u8; 3]>> {
    let [r, g, bl, auto]: [u8; 4] = b.get(..4)?.try_into().ok()?;
    Some((auto != 0xFF).then_some([r, g, bl]))
}

/// The coverage of a shading pattern (`Ipat`) in thousandths: the share of
/// the foreground colour in the visible fill. Clear
/// is 0, solid 1000, the percentage patterns their percentage; the stripe
/// and cross patterns are approximated by their ink coverage (dark ones
/// about half, thin ones about a quarter). `None` for nil / unknown.
fn ipat_coverage(ipat: u16) -> Option<u32> {
    const PCT: [u32; 12] = [50, 100, 200, 250, 300, 400, 500, 600, 700, 750, 800, 900];
    const PCT_NEW: [u32; 27] = [
        25, 75, 125, 150, 175, 225, 275, 325, 350, 375, 425, 450, 475, 525, 550, 575, 625, 650,
        675, 725, 775, 825, 850, 875, 925, 950, 975,
    ];
    Some(match ipat {
        0x0000 => 0,
        0x0001 => 1000,
        0x0002..=0x000D => PCT[usize::from(ipat - 2)],
        0x000E..=0x0013 => 500,
        0x0014..=0x0019 => 250,
        0x0023..=0x003D => PCT_NEW[usize::from(ipat - 0x23)],
        _ => return None,
    })
}

/// The visible fill of a shading: the pattern's foreground (automatic =
/// black) laid over its background (automatic = white) at the pattern's
/// coverage. Clear with an automatic background is no fill; nil or an
/// unknown pattern is no fill.
fn shade(fore: Option<[u8; 3]>, back: Option<[u8; 3]>, ipat: u16) -> Option<[u8; 4]> {
    let coverage = ipat_coverage(ipat)?;
    if coverage == 0 {
        return back.map(|[r, g, b]| [r, g, b, 255]);
    }
    let f = fore.unwrap_or([0, 0, 0]);
    let b = back.unwrap_or([255, 255, 255]);
    let mix = |fc: u8, bc: u8| {
        ((u32::from(fc) * coverage + u32::from(bc) * (1000 - coverage) + 500) / 1000) as u8
    };
    Some([mix(f[0], b[0]), mix(f[1], b[1]), mix(f[2], b[2]), 255])
}

/// What a 10-byte `Shd` (2.9.247) says: `None` for `ShdNil` (all-ones
/// colours with ipatAuto, or the nil pattern) — the caller decides what
/// nil means — else the fill (`Some(None)` = no fill, `ShdAuto` among
/// them).
pub(crate) fn shd(b: &[u8]) -> Option<Option<Option<[u8; 4]>>> {
    let fore = colorref(b)?;
    let back = colorref(b.get(4..)?)?;
    let ipat = u16_at(b, 8)?;
    let nil = ipat == 0xFFFF || (b.get(..8) == Some(&[0xFF; 8][..]) && ipat == 0);
    Some((!nil).then(|| shade(fore, back, ipat)))
}

/// A 2-byte `Shd80` (2.9.248): icoFore, icoBack (5 bits each), ipat (6
/// bits). `Shd80Nil` (all bits of the three set) is no shading.
pub(crate) fn shd80(b: &[u8]) -> Option<Option<[u8; 4]>> {
    let v = u16_at(b, 0)?;
    let (fore, back, ipat) = (v & 0x1F, (v >> 5) & 0x1F, v >> 10);
    if fore == 0x1F && back == 0x1F && ipat == 0x3F {
        return Some(None);
    }
    let rgb = |i: u16| ico_rgb(i as u8).map(|[r, g, b, _]| [r, g, b]);
    Some(shade(rgb(fore), rgb(back), ipat))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn shading_blends_the_pattern_over_its_background() {
        assert_eq!(shade(None, None, 0), None, "clear, automatic: no fill");
        assert_eq!(shade(None, Some([1, 2, 3]), 0), Some([1, 2, 3, 255]));
        assert_eq!(
            shade(None, None, 1),
            Some([0, 0, 0, 255]),
            "solid auto = black"
        );
        assert_eq!(
            shade(None, None, 5),
            Some([191, 191, 191, 255]),
            "Gray-25%: black at 25 % over white"
        );
        assert_eq!(shade(Some([255, 0, 0]), None, 0xFFFF), None, "nil");
        /* Shd80 Nil, and an ico 7 (yellow) background under clear. */
        assert_eq!(shd80(&[0xFF, 0xFF]), Some(None));
        assert_eq!(
            shd80(&(7u16 << 5).to_le_bytes()),
            Some(Some([255, 255, 0, 255]))
        );
    }

    #[test]
    fn borders_map_brc_types_and_clamp_widths() {
        /* Brc80: 1 pt single in red (ico 6), 2 pt of space. */
        let b = brc80(&[8, 0x01, 6, 2], false).unwrap();
        assert_eq!(b.style, BorderStyle::Single);
        assert_eq!(b.size_eighth_pt, 8);
        assert_eq!(b.color, Some([255, 0, 0, 255]));
        assert_eq!(b.space_pt, Some(2));
        /* A width past 6 pt is held to it; a thin one to 1/4 pt. */
        assert_eq!(brc80(&[200, 0x03, 0, 0], false).unwrap().size_eighth_pt, 96);
        assert_eq!(brc80(&[0, 0x01, 0, 0], false).unwrap().size_eighth_pt, 2);
        assert_eq!(
            brc80(&[4, 0x14, 0, 0], false).unwrap().style,
            BorderStyle::Other("wave".into())
        );
        /* None and nil: not set in a TC80, a set none stroke in TSetBrc. */
        assert_eq!(brc80(&[0, 0, 0, 0], false), None);
        assert_eq!(brc80(&[0xFF; 4], false), None);
        assert_eq!(brc80(&[0xFF; 4], true).unwrap().style, BorderStyle::None);
        /* Brc: a COLORREF, then width and type. */
        let b = brc(&[0x12, 0x34, 0x56, 0, 12, 0x07, 0x20, 0], false).unwrap();
        assert_eq!(
            (b.style, b.size_eighth_pt, b.color, b.shadow),
            (BorderStyle::Dashed, 12, Some([0x12, 0x34, 0x56, 255]), true)
        );
    }

    #[test]
    fn a_page_edge_can_be_artwork() {
        let (b, art) = page_brc(&[0, 0, 0, 0xFF, 20, 0x40, 0x04, 0]).unwrap();
        assert!(art);
        assert_eq!(b.style, BorderStyle::Other("apples".into()));
        assert_eq!((b.size_eighth_pt, b.space_pt), (20, Some(4)));
        let (b, _) = page_brc80(&[10, 0xE3, 0, 0]).unwrap();
        assert_eq!(b.style, BorderStyle::Other("zigZagStitch".into()));
        let (b, art) = page_brc80(&[8, 0x01, 2, 24]).unwrap();
        assert!(!art);
        assert_eq!((b.style, b.space_pt), (BorderStyle::Single, Some(24)));
        assert_eq!(page_brc80(&[8, 0, 0, 0]), None);
    }
}
