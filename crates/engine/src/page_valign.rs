//! Issue #1080 — where the text of a section's pages stands between the top
//! and the bottom margin (`<w:sectPr><w:vAlign>`, ECMA-376 §17.6.22 and
//! §17.18.101): Word's Page Setup > Layout > "Vertical alignment".
//!
//! The value is the section's; which page it holds for is the paginator's to
//! say (`layout::paginate`), because a page can show several sections.

use serde::{Deserialize, Serialize};

/// `ST_VerticalJc` of a section.
#[derive(Serialize, Deserialize, Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum PageVAlign {
    #[default]
    Top,
    Center,
    /// Word's "Justified": a full page's paragraphs are spread from the top
    /// margin to the bottom one, any other page is [`Self::Top`].
    Both,
    Bottom,
}

impl PageVAlign {
    pub const ALL: [Self; 4] = [Self::Top, Self::Center, Self::Both, Self::Bottom];

    /// `w:val`.
    pub fn token(self) -> &'static str {
        match self {
            Self::Top => "top",
            Self::Center => "center",
            Self::Both => "both",
            Self::Bottom => "bottom",
        }
    }

    /// What `w:val` says; a value that is none of the four is the default.
    pub fn from_token(token: &str) -> Self {
        let named = |v: &Self| v.token() == token.trim();
        Self::ALL.into_iter().find(named).unwrap_or_default()
    }

    pub fn is_top(&self) -> bool {
        *self == Self::Top
    }
}
