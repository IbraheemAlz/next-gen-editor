//! Issue #1061 — how the text of a table cell runs: turned up or down
//! (`<w:textDirection>`, ECMA-376 §17.4.72), never broken into lines
//! (`<w:noWrap/>`, §17.4.30), pressed into the width of the cell
//! (`<w:tcFitText/>`, §17.4.68). A cell states them itself or takes them from
//! its table style; [`crate::resolve_table_format`] folds the two.

use serde::{Deserialize, Serialize};

/// `ST_TextDirection` (§17.18.93): the way the letters run, then the way the
/// lines follow each other. The `V` ones only turn East Asian letters another
/// way.
#[derive(Serialize, Deserialize, Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum CellTextDirection {
    #[default]
    LrTb,
    TbRl,
    BtLr,
    LrTbV,
    TbRlV,
    TbLrV,
}

/// Which way the letters of a line of turned text run on the page.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum TextTurn {
    /// From the bottom to the top, the lines from left to right.
    Up,
    /// From the top to the bottom, the lines from right to left.
    Down,
}

impl CellTextDirection {
    pub const ALL: [CellTextDirection; 6] = [
        CellTextDirection::LrTb,
        CellTextDirection::TbRl,
        CellTextDirection::BtLr,
        CellTextDirection::LrTbV,
        CellTextDirection::TbRlV,
        CellTextDirection::TbLrV,
    ];

    /// As Word writes it.
    pub fn token(self) -> &'static str {
        self.tokens()[0]
    }

    /// Word's word, then ISO 29500's.
    fn tokens(self) -> [&'static str; 2] {
        match self {
            CellTextDirection::LrTb => ["lrTb", "tb"],
            CellTextDirection::TbRl => ["tbRl", "rl"],
            CellTextDirection::BtLr => ["btLr", "lr"],
            CellTextDirection::LrTbV => ["lrTbV", "tbV"],
            CellTextDirection::TbRlV => ["tbRlV", "rlV"],
            CellTextDirection::TbLrV => ["tbLrV", "lrV"],
        }
    }

    pub fn from_token(token: &str) -> Option<CellTextDirection> {
        Self::ALL.into_iter().find(|d| d.tokens().contains(&token))
    }

    /// `None`: the text stands upright. The lines of `tbLrV` (Mongolian) are
    /// stacked like those of `tbRl`.
    pub fn turn(self) -> Option<TextTurn> {
        match self {
            CellTextDirection::LrTb | CellTextDirection::LrTbV => None,
            CellTextDirection::BtLr => Some(TextTurn::Up),
            CellTextDirection::TbRl | CellTextDirection::TbRlV | CellTextDirection::TbLrV => {
                Some(TextTurn::Down)
            }
        }
    }
}

/// What a cell, or a part of a table style, says about its text; `None` where
/// it says nothing.
#[derive(Serialize, Deserialize, Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
#[serde(default)]
pub struct CellTextFlow {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub direction: Option<CellTextDirection>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub no_wrap: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub fit: Option<bool>,
}

impl CellTextFlow {
    pub fn is_silent(&self) -> bool {
        *self == CellTextFlow::default()
    }

    /// `self` where it says something, else `base`.
    pub fn over(self, base: CellTextFlow) -> CellTextFlow {
        CellTextFlow {
            direction: self.direction.or(base.direction),
            no_wrap: self.no_wrap.or(base.no_wrap),
            fit: self.fit.or(base.fit),
        }
    }

    pub fn shown_direction(&self) -> CellTextDirection {
        self.direction.unwrap_or_default()
    }

    pub fn turn(&self) -> Option<TextTurn> {
        self.shown_direction().turn()
    }

    /// Whether the columns of a table that follow their content keep the text
    /// in one piece.
    pub fn keeps_its_lines(&self) -> bool {
        self.no_wrap == Some(true)
    }

    /// Whether each line of the text is as wide as the cell.
    pub fn fits(&self) -> bool {
        self.fit == Some(true)
    }

    /// `btLr nowrap fit`: what is said, one word each, for our own clipboard.
    pub(crate) fn to_words(self) -> String {
        let flag = |said: Option<bool>, on, off| said.map(|v| if v { on } else { off });
        let words = [
            self.direction.map(CellTextDirection::token),
            flag(self.no_wrap, "nowrap", "wrap"),
            flag(self.fit, "fit", "nofit"),
        ];
        words.into_iter().flatten().collect::<Vec<_>>().join(" ")
    }

    pub(crate) fn from_words(words: &str) -> CellTextFlow {
        let mut out = CellTextFlow::default();
        for word in words.split_ascii_whitespace() {
            match word {
                "nowrap" | "wrap" => out.no_wrap = Some(word == "nowrap"),
                "fit" | "nofit" => out.fit = Some(word == "fit"),
                _ => out.direction = CellTextDirection::from_token(word).or(out.direction),
            }
        }
        out
    }

    /// The CSS of the clipboard and of an exported page; `layout-flow` and
    /// `mso-rotate` are Word's own.
    pub(crate) fn push_css(&self, css: &mut String) {
        match self.turn() {
            Some(TextTurn::Down) => {
                css.push_str("writing-mode:vertical-rl;layout-flow:vertical;");
            }
            Some(TextTurn::Up) => {
                css.push_str("writing-mode:sideways-lr;layout-flow:vertical;mso-rotate:90;");
            }
            None => {}
        }
        if self.keeps_its_lines() {
            css.push_str("white-space:nowrap;");
        }
    }

    /// What the CSS `value` of a cell and its `nowrap` attribute say.
    pub(crate) fn from_css(value: impl Fn(&str) -> Option<String>, nowrap: bool) -> CellTextFlow {
        let value = |name| value(name).map(|v| v.trim().to_ascii_lowercase());
        let up = value("mso-rotate").as_deref() == Some("90");
        let direction = match value("writing-mode").as_deref() {
            Some("sideways-lr" | "bt-lr") => Some(CellTextDirection::BtLr),
            Some("vertical-rl" | "sideways-rl" | "tb-rl" | "tb") if !up => {
                Some(CellTextDirection::TbRl)
            }
            Some("vertical-lr" | "tb-lr") => Some(CellTextDirection::TbLrV),
            _ if value("layout-flow").is_some_and(|v| v.starts_with("vertical")) => Some(if up {
                CellTextDirection::BtLr
            } else {
                CellTextDirection::TbRl
            }),
            _ => None,
        };
        let on_one_line = nowrap || value("white-space").as_deref() == Some("nowrap");
        CellTextFlow {
            direction,
            no_wrap: on_one_line.then_some(true),
            fit: None,
        }
    }
}

#[cfg(test)]
#[path = "cell_text_tests.rs"]
mod tests;
