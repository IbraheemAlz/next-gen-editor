//! Issue #624 — the place of a table beside which the text runs ([MS-DOC]
//! 2.6.3, `sprmTPc` and its like): the `<w:tblpPr>` a `.docx` has for it, which
//! the model keeps and reads (#185). Its numbers are those of a frame
//! ([`crate::frames`]).

use std::fmt::Write;

use engine::MAX_POINT_FIELD_TWIPS;

use crate::frames::{across, down};
use crate::le::u16_at;
use crate::sprm::Prl;

const T_PC: u16 = 0x360D;
const T_DXA_ABS: u16 = 0x940E;
const T_DYA_ABS: u16 = 0x940F;
const T_DXA_FROM_TEXT: u16 = 0x9410;
const T_DYA_FROM_TEXT: u16 = 0x9411;
const T_DXA_FROM_TEXT_RIGHT: u16 = 0x941E;
const T_DYA_FROM_TEXT_BOTTOM: u16 = 0x941F;
const T_F_NO_ALLOW_OVERLAP: u16 = 0x3465;

/// What a row says about the place of its table. Rows that differ in it are
/// rows of different tables (2.4.3).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(crate) struct Place {
    /// What it is counted from (`PositionCodeOperand`): down, across.
    from: [u8; 2],
    x: i16,
    y: i16,
    /// The room to the text on the left, the right, above and below.
    room: [u16; 4],
    /// It does not lie over another such table.
    apart: bool,
}

impl Place {
    /// Apply one table sprm; `false` when it is about something else.
    pub(crate) fn apply(&mut self, p: &Prl) -> bool {
        let number = u16_at(p.operand, 0);
        let byte = p.operand.first().copied();
        let room = match p.op {
            T_PC => {
                /* 3 leaves the one there is alone. */
                for (from, at) in self.from.iter_mut().zip([4, 6]) {
                    *from = byte
                        .map(|v| v >> at & 3)
                        .filter(|&v| v < 3)
                        .unwrap_or(*from);
                }
                return true;
            }
            T_DXA_ABS => {
                self.x = number.map_or(self.x, |v| v as i16);
                return true;
            }
            T_DYA_ABS => {
                self.y = number.map_or(self.y, |v| v as i16);
                return true;
            }
            T_F_NO_ALLOW_OVERLAP => {
                self.apart = byte.is_some_and(|v| v != 0);
                return true;
            }
            T_DXA_FROM_TEXT => 0,
            T_DXA_FROM_TEXT_RIGHT => 1,
            T_DYA_FROM_TEXT => 2,
            T_DYA_FROM_TEXT_BOTTOM => 3,
            _ => return false,
        };
        self.room[room] = number.unwrap_or(self.room[room]);
        true
    }

    /// The children of a `<w:tblPr>` it is; none for a table in the text: 0
    /// down the page is no place, 1 where the page or the paragraph begins.
    pub(crate) fn xml(&self) -> Vec<String> {
        if self.y == 0 {
            return Vec::new();
        }
        let mut xml = String::from("<w:tblpPr");
        let mut say = |name: &str, value: &dyn std::fmt::Display| {
            let _ = write!(xml, " w:{name}=\"{value}\"");
        };
        let sides = [
            "leftFromText",
            "rightFromText",
            "topFromText",
            "bottomFromText",
        ];
        for (side, room) in sides.into_iter().zip(self.room) {
            if room > 0 {
                say(side, &i32::from(room).min(MAX_POINT_FIELD_TWIPS));
            }
        }
        let [from_y, from_x] = self.from.map(usize::from);
        say("vertAnchor", &["margin", "page", "text"][from_y]);
        say("horzAnchor", &["text", "margin", "page"][from_x]);
        match across(self.x) {
            Some(word) => say("tblpXSpec", &word),
            None if self.x != 0 => say("tblpX", &self.x),
            None => {}
        }
        match down(self.y) {
            Some(word) => say("tblpYSpec", &word),
            None => say("tblpY", &self.y),
        }
        xml.push_str("/>");
        let mut children = vec![xml];
        if self.apart {
            children.push("<w:tblOverlap w:val=\"never\"/>".into());
        }
        children
    }
}
