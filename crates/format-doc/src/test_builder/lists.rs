//! Lists for the test writer ([MS-DOC] 2.9.201 `PlfLst`, 2.9.200 `PlfLfo`).

use super::sprm;

/// A level: its number format, its text (`{1}` quotes the number of level 1)
/// and what its paragraphs and its marker look like.
#[derive(Debug, Clone)]
pub struct LevelSpec {
    pub start: i32,
    /// An `MSONFC` ([MS-OSHARED] 2.2.1.3): 0 decimal, 0x17 bullet, …
    pub nfc: u8,
    pub text: String,
    /// `(left, first line)` in twips.
    pub indent: (i16, i16),
    /// The formatting of the marker.
    pub chpx: Vec<u8>,
    /// More of the formatting of its paragraphs: tab stops.
    pub papx: Vec<u8>,
    /// Which part of the number stands at the start of the line: 0 its left
    /// end, 1 its middle, 2 its right end.
    pub jc: u8,
    /// `ixchFollow`: 0 a tab behind the number, 1 a space, 2 nothing.
    pub follow: u8,
    /// `fLegal`.
    pub legal: bool,
    /// `fNoRestart` with `ilvlRestartLim`.
    pub restart_limit: Option<u8>,
}

impl LevelSpec {
    pub fn new(nfc: u8, text: &str) -> LevelSpec {
        LevelSpec {
            start: 1,
            nfc,
            text: text.to_string(),
            indent: (720, -360),
            chpx: Vec::new(),
            papx: Vec::new(),
            jc: 0,
            follow: 0,
            legal: false,
            restart_limit: None,
        }
    }

    /// The `LVL`.
    fn bytes(&self) -> Vec<u8> {
        let (mut units, mut places) = (Vec::new(), Vec::new());
        let mut text = self.text.chars();
        while let Some(c) = text.next() {
            if c == '{' {
                let level = text.next().and_then(|d| d.to_digit(10)).expect("a level");
                assert_eq!(text.next(), Some('}'));
                units.push(level as u16 - 1);
                places.push(units.len() as u8);
            } else {
                units.extend(c.encode_utf16(&mut [0; 2]).iter());
            }
        }
        places.resize(9, 0);
        let papx = [
            sprm::indent_start(self.indent.0),
            sprm::indent_first_line(self.indent.1),
            self.papx.clone(),
        ]
        .concat();
        let mut b = self.start.to_le_bytes().to_vec();
        b.push(self.nfc);
        let restarts = u8::from(self.restart_limit.is_some());
        b.push(self.jc | u8::from(self.legal) << 2 | restarts << 3);
        b.extend(places);
        b.push(self.follow);
        b.extend([0; 8]); // dxaIndentSav, unused
        b.push(self.chpx.len() as u8);
        b.push(papx.len() as u8);
        b.push(self.restart_limit.unwrap_or(0));
        b.push(0); // grfhic
        b.extend(papx);
        b.extend(&self.chpx);
        b.extend((units.len() as u16).to_le_bytes());
        b.extend(units.iter().flat_map(|u| u.to_le_bytes()));
        b
    }
}

/// What a list override changes about a level.
#[derive(Debug, Clone)]
pub enum ChangeSpec {
    Start(i32),
    Level(LevelSpec),
}

/// The lists of a document, and the overrides its paragraphs name (from 1).
#[derive(Debug, Clone, Default)]
pub struct ListsSpec {
    /// Each with one level (a simple list) or nine.
    pub lists: Vec<Vec<LevelSpec>>,
    /// The list each is over (from 0), and what it changes.
    pub overrides: Vec<(usize, Vec<(u8, ChangeSpec)>)>,
}

impl ListsSpec {
    fn lsid(list: usize) -> i32 {
        0x1234 + 7 * list as i32
    }

    /// `PlfLst` and the levels behind it, and how much of that is `PlfLst`.
    pub(super) fn plf_lst(&self) -> (Vec<u8>, usize) {
        let mut b = (self.lists.len() as u16).to_le_bytes().to_vec();
        for (i, levels) in self.lists.iter().enumerate() {
            b.extend(Self::lsid(i).to_le_bytes());
            b.extend([0; 4]); // tplc
            b.extend([0xFF, 0x0F].repeat(9)); // rgistdPara
            b.push(u8::from(levels.len() == 1));
            b.push(0); // grfhic
        }
        let cb = b.len();
        b.extend(self.lists.iter().flatten().flat_map(LevelSpec::bytes));
        (b, cb)
    }

    pub(super) fn plf_lfo(&self) -> Vec<u8> {
        let mut b = (self.overrides.len() as u32).to_le_bytes().to_vec();
        for (list, changes) in &self.overrides {
            b.extend(Self::lsid(*list).to_le_bytes());
            b.extend([0; 8]);
            b.extend([changes.len() as u8, 0, 0, 0]);
        }
        for (_, changes) in &self.overrides {
            b.extend(u32::MAX.to_le_bytes());
            for (ilvl, change) in changes {
                let (start, flags, level) = match change {
                    ChangeSpec::Start(n) => (*n, 0x10, Vec::new()),
                    ChangeSpec::Level(l) => (0, 0x30, l.bytes()),
                };
                b.extend(start.to_le_bytes());
                b.extend((u32::from(*ilvl) | flags).to_le_bytes());
                b.extend(level);
            }
        }
        b
    }
}
