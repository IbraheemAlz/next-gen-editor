//! Issues #47 / #67 — the wire shapes of the review tools: how the page
//! shows tracked changes, which one to go to, and the bars beside changed
//! lines.

use serde::{Deserialize, Serialize};
use tsify_next::Tsify;

use crate::common::Rect;

/// How the page shows tracked changes ([`crate::Command::SetMarkupView`]).
#[derive(Serialize, Deserialize, Tsify, Clone, Copy, Debug, Default, PartialEq, Eq)]
#[cfg_attr(feature = "arbitrary", derive(arbitrary::Arbitrary))]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
pub enum MarkupView {
    /// Every change marked in the text.
    #[default]
    AllMarkup,
    /// The document with every change accepted, a bar beside changed lines.
    SimpleMarkup,
    /// The document with every change accepted.
    NoMarkup,
    /// The document with every change rejected. Nothing can be edited in it.
    Original,
}

impl MarkupView {
    /// What [`crate::Event::SelectionChanged`] leaves out.
    pub fn is_default(&self) -> bool {
        *self == Self::default()
    }
}

/// Which tracked change [`crate::Command::GoToChange`] goes to.
#[derive(Serialize, Deserialize, Tsify, Clone, Copy, Debug, Default, PartialEq, Eq)]
#[cfg_attr(feature = "arbitrary", derive(arbitrary::Arbitrary))]
#[serde(tag = "type", rename_all = "SCREAMING_SNAKE_CASE")]
pub enum ChangeTarget {
    /// The next one after the selection, the first after the last.
    #[default]
    Next,
    /// The one before the selection, the last before the first.
    Previous,
    /// The one the record with this `revision_id` is part of (a card of the
    /// review pane).
    Change { id: u32 },
}

/// The bar beside consecutive changed lines ([`crate::Event::ChangeBars`]).
#[derive(Serialize, Deserialize, Tsify, Clone, Copy, Debug, PartialEq)]
pub struct ChangeBar {
    /// In absolute document device px, as `SelectionChanged.rects`.
    pub rect: Rect,
    /// The page it is on, from 0.
    pub page: u32,
}
