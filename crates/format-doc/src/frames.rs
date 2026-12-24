//! Frames ([MS-DOC] 2.6.2): a paragraph that stands beside the text of the
//! page, a drop cap among them. The model keeps one as the `<w:framePr>` a
//! `.docx` has for it (`engine::page_decor`), which the engine lays out where
//! it is a drop cap and writes back as it is otherwise.

use std::fmt::Write;

use crate::le::u16_at;
use crate::props::{bool8, u16_of};
use crate::sprm::Prl;

const P_PC: u16 = 0x261B;
const P_DXA_ABS: u16 = 0x8418;
const P_DYA_ABS: u16 = 0x8419;
const P_DXA_WIDTH: u16 = 0x841A;
const P_WR: u16 = 0x2423;
const P_W_HEIGHT_ABS: u16 = 0x442B;
const P_DCS: u16 = 0x442C;
const P_DYA_FROM_TEXT: u16 = 0x842E;
const P_DXA_FROM_TEXT: u16 = 0x842F;
const P_F_LOCKED: u16 = 0x2430;

/// Most lines a drop cap is high.
const MAX_LINES: u16 = 10;
/// `sprmPWHeightAbs`: the frame is at least as high.
const AT_LEAST: u16 = 0x8000;

/// A place across the page that is no distance.
pub(crate) fn across(x: i16) -> Option<&'static str> {
    Some(match x {
        -4 => "center",
        -8 => "right",
        -12 => "inside",
        -16 => "outside",
        _ => return None,
    })
}

/// A place down the page that is no distance.
pub(crate) fn down(y: i16) -> Option<&'static str> {
    Some(match y {
        -4 => "top",
        -8 => "center",
        -12 => "bottom",
        -16 => "inside",
        -20 => "outside",
        _ => return None,
    })
}

/// What one level says about the frame of a paragraph; what it does not say
/// the level under it does.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(crate) struct Frame {
    /// What its place is counted from (2.9.206 `PositionCodeOperand`).
    from_y: Option<u8>,
    from_x: Option<u8>,
    x: Option<i16>,
    y: Option<i16>,
    width: Option<u16>,
    height: Option<u16>,
    wrap: Option<u8>,
    beside: Option<u16>,
    above: Option<u16>,
    /// `DCS` (2.9.50): what kind of drop cap, how many lines high.
    cap: Option<u16>,
    locked: Option<bool>,
}

impl Frame {
    /// Apply one paragraph sprm; `false` when it is about something else.
    pub(crate) fn apply(&mut self, p: &Prl) -> bool {
        let signed = |p: &Prl| u16_at(p.operand, 0).map(|v| v as i16);
        match p.op {
            P_PC => {
                /* 3 leaves the one there is alone. */
                let code = |at: u32| p.operand.first().map(|v| v >> at & 3).filter(|&v| v < 3);
                self.from_y = code(4).or(self.from_y);
                self.from_x = code(6).or(self.from_x);
            }
            P_DXA_ABS => self.x = signed(p),
            P_DYA_ABS => self.y = signed(p),
            P_DXA_WIDTH => self.width = u16_of(p),
            P_W_HEIGHT_ABS => self.height = u16_of(p),
            P_WR => self.wrap = p.operand.first().copied(),
            P_DXA_FROM_TEXT => self.beside = u16_of(p),
            P_DYA_FROM_TEXT => self.above = u16_of(p),
            P_DCS => self.cap = u16_of(p),
            P_F_LOCKED => self.locked = bool8(p),
            _ => return false,
        }
        true
    }

    /// This level over the one under it.
    pub(crate) fn over(self, under: Frame) -> Frame {
        Frame {
            from_y: self.from_y.or(under.from_y),
            from_x: self.from_x.or(under.from_x),
            x: self.x.or(under.x),
            y: self.y.or(under.y),
            width: self.width.or(under.width),
            height: self.height.or(under.height),
            wrap: self.wrap.or(under.wrap),
            beside: self.beside.or(under.beside),
            above: self.above.or(under.above),
            cap: self.cap.or(under.cap),
            locked: self.locked.or(under.locked),
        }
    }

    /// The `<w:framePr>` it is; `None` for a paragraph that stands in the
    /// text. Word writes a place into a `.docx` as it keeps it: 1 is where
    /// the page or the paragraph begins, and 0 is no place at all.
    pub(crate) fn xml(&self) -> Option<String> {
        let some = |v: Option<u16>| v.filter(|&v| v > 0);
        let cap = match self.cap.unwrap_or(0) {
            v if v & 7 == 1 => Some(("drop", v >> 3 & 0x1F)),
            v if v & 7 == 2 => Some(("margin", v >> 3 & 0x1F)),
            _ => None,
        };
        let (x, y) = (self.x.unwrap_or(0), self.y.unwrap_or(0));
        let (width, height) = (some(self.width), some(self.height));
        let from = (self.from_x.unwrap_or(0), self.from_y.unwrap_or(0));
        let wrap = self.wrap.unwrap_or(0);
        let is_frame = cap.is_some()
            || (x, y) != (0, 0)
            || width.or(height).is_some()
            || from != (0, 0)
            || wrap != 0;
        if !is_frame {
            return None;
        }
        let mut xml = String::from("<w:framePr");
        let mut say = |name: &str, value: &dyn std::fmt::Display| {
            let _ = write!(xml, " w:{name}=\"{value}\"");
        };
        if let Some((kind, lines)) = cap {
            say("dropCap", &kind);
            say("lines", &lines.clamp(1, MAX_LINES));
        }
        if let Some(width) = width {
            say("w", &width);
        }
        if let Some(height) = height {
            say("h", &(height & !AT_LEAST));
        }
        if let Some(gap) = some(self.above) {
            say("vSpace", &gap);
        }
        if let Some(gap) = some(self.beside) {
            say("hSpace", &gap);
        }
        let wraps = ["auto", "notBeside", "around", "none", "tight", "through"];
        say("wrap", wraps.get(usize::from(wrap)).unwrap_or(&"around"));
        say("vAnchor", &["margin", "page", "text"][usize::from(from.1)]);
        say("hAnchor", &["text", "margin", "page"][usize::from(from.0)]);
        match across(x) {
            Some(word) => say("xAlign", &word),
            None if x != 0 => say("x", &x),
            None => {}
        }
        match down(y) {
            Some(word) => say("yAlign", &word),
            None if y != 0 => say("y", &y),
            None => {}
        }
        if let Some(height) = height {
            let rule = match height & AT_LEAST {
                0 => "exact",
                _ => "atLeast",
            };
            say("hRule", &rule);
        }
        if self.locked == Some(true) {
            say("anchorLock", &1);
        }
        xml.push_str("/>");
        Some(xml)
    }
}
