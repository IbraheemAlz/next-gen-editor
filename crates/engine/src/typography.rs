//! Issue #912 — which pairs of letters a run kerns, which of its letters grow
//! together and which other shapes of its font it asks for, as the document
//! says it.
//!
//! Word does neither by itself: it kerns a pair only in text whose `<w:kern>`
//! names a size the text reaches, and draws a ligature that no script needs
//! (the `ti` of Calibri) only where `<w14:ligatures>` asks for it. Measured on
//! Word's own PDF (`tools/layout-compare`, probe `kern`). So the lines of a
//! document that says neither break by the plain widths of its letters: the
//! readers put [`Typography::OF_SILENCE`] under its styles
//! ([`crate::word_defaults::complete_run_defaults`]). Text that no document
//! speaks for (a chart's labels, a tree made in code) has both.
//!
//! The elements ride the grab bag as they were read; this copy follows the
//! cascade. Kerning and ligatures can be set (Word's Font dialog, Advanced):
//! the writer spells what no fragment of the bag says. The digits, the
//! stylistic sets and the contextual shapes are only read. Latin text only:
//! what a complex script is read by is never switched off.

use crate::SpanStyle;
use serde::{Deserialize, Serialize};

/// The kinds of ligatures `<w14:ligatures>` names.
#[derive(Serialize, Deserialize, Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
#[serde(from = "SavedLigatures")]
pub struct Ligatures(u8);

/// A snapshot from before the kinds says whether the standard ones form.
#[derive(Deserialize)]
#[serde(untagged)]
enum SavedLigatures {
    Joined(bool),
    Kinds(u8),
}

impl From<SavedLigatures> for Ligatures {
    fn from(saved: SavedLigatures) -> Self {
        match saved {
            SavedLigatures::Joined(true) => Ligatures::USUAL,
            SavedLigatures::Joined(false) => Ligatures::NONE,
            SavedLigatures::Kinds(kinds) => Ligatures(kinds & Ligatures::ALL.0),
        }
    }
}

impl Ligatures {
    pub const NONE: Self = Self(0);
    pub const STANDARD: Self = Self(1);
    pub const CONTEXTUAL: Self = Self(2);
    pub const HISTORICAL: Self = Self(4);
    pub const DISCRETIONAL: Self = Self(8);
    pub const ALL: Self = Self(15);
    /// What a font does by itself, and a new document of Word asks for.
    pub const USUAL: Self = Self(3);

    /// In the order their names stand in one (`standardContextual`).
    const NAMES: [(Self, &str); 4] = [
        (Self::STANDARD, "standard"),
        (Self::CONTEXTUAL, "contextual"),
        (Self::HISTORICAL, "historical"),
        (Self::DISCRETIONAL, "discretional"),
    ];

    pub fn has(self, kind: Self) -> bool {
        self.0 & kind.0 != 0
    }

    /// These and those of `kind`, where `on`.
    pub fn with(self, kind: Self, on: bool) -> Self {
        if on { Self(self.0 | kind.0) } else { self }
    }

    /// `w14:val` (`ST_Ligatures`, [MS-DOCX] 2.6.3.6).
    pub fn token(self) -> String {
        let mut out = String::new();
        for (kind, name) in Self::NAMES {
            match (self.has(kind), out.is_empty()) {
                (false, _) => {}
                (true, true) => out.push_str(name),
                (true, false) => {
                    out.push_str(&name[..1].to_ascii_uppercase());
                    out.push_str(&name[1..]);
                }
            }
        }
        match self {
            Self::NONE => "none".into(),
            Self::ALL => "all".into(),
            _ => out,
        }
    }

    /// The kinds a `w14:val` names; none for one nobody knows.
    pub fn from_token(token: &str) -> Self {
        let token = token.trim().to_ascii_lowercase();
        if token == "all" {
            return Self::ALL;
        }
        let named = |all: Self, (kind, name): (Self, &str)| all.with(kind, token.contains(name));
        Self::NAMES.into_iter().fold(Self::NONE, named)
    }
}

/// What one level of the cascade says about the letters of its font.
#[derive(Serialize, Deserialize, Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
#[serde(default)]
pub struct Typography {
    /// `<w:kern w:val>`: the smallest size, in half points, whose pairs are
    /// kerned. 0 says none is.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub kern_from_half_pt: Option<u16>,
    /// `<w14:ligatures>`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub ligatures: Option<Ligatures>,
    /// `<w14:numForm>`: digits as high as capitals (`true`) or old ones.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub lining_digits: Option<bool>,
    /// `<w14:numSpacing>`: digits of one width (`true`) or each of its own.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub tabular_digits: Option<bool>,
    /// `<w14:stylisticSets>`: bit `n - 1` for the set `n`, 1 to 20.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub stylistic_sets: Option<u32>,
    /// `<w14:cntxtAlts>`: the shapes a font has for a letter beside another.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub contextual_shapes: Option<bool>,
}

/// How many stylistic sets a font can have.
const SETS: u32 = 20;

impl Typography {
    /// What a Word document means that says nothing of either.
    pub const OF_SILENCE: Self = Self {
        kern_from_half_pt: Some(0),
        ligatures: Some(Ligatures::NONE),
        ..Self::UNSET
    };

    const UNSET: Self = Self {
        kern_from_half_pt: None,
        ligatures: None,
        lining_digits: None,
        tabular_digits: None,
        stylistic_sets: None,
        contextual_shapes: None,
    };

    /// Nothing set (what serde skips, so older snapshots stay as they are).
    pub fn is_unset(&self) -> bool {
        *self == Self::UNSET
    }

    /// `patch` laid over this level.
    pub fn merged_with(self, patch: Self) -> Self {
        Self {
            kern_from_half_pt: patch.kern_from_half_pt.or(self.kern_from_half_pt),
            ligatures: patch.ligatures.or(self.ligatures),
            lining_digits: patch.lining_digits.or(self.lining_digits),
            tabular_digits: patch.tabular_digits.or(self.tabular_digits),
            stylistic_sets: patch.stylistic_sets.or(self.stylistic_sets),
            contextual_shapes: patch.contextual_shapes.or(self.contextual_shapes),
        }
    }

    /// What is written of it where a person set it: kerning and ligatures.
    pub fn settable(self) -> Self {
        Self {
            kern_from_half_pt: self.kern_from_half_pt,
            ligatures: self.ligatures,
            ..Self::UNSET
        }
    }

    /// Both said, by text nobody speaks for too: it has them.
    pub(crate) fn spelled_out(self) -> Self {
        Self {
            kern_from_half_pt: self.kern_from_half_pt.or(Some(2)),
            ligatures: self.ligatures.or(Some(Ligatures::USUAL)),
            ..self
        }
    }

    /// Whether the pairs of text of `size_pt` are kerned.
    pub fn kerns(&self, size_pt: f32) -> bool {
        self.kern_from_half_pt
            .is_none_or(|from| from > 0 && size_pt * 2.0 >= f32::from(from))
    }

    /// Whether the standard ligatures form.
    pub fn joins(&self) -> bool {
        self.ligatures
            .is_none_or(|kinds| kinds.has(Ligatures::STANDARD))
    }

    /// The sets the `w14:id` attributes of `<w14:styleSet>` elements name.
    pub fn sets_of(ids: impl Iterator<Item = u32>) -> u32 {
        let known = ids.filter(|id| (1..=SETS).contains(id));
        known.fold(0, |sets, id| sets | 1 << (id - 1))
    }

    /// The OpenType features Latin text asks for beside kerning and the
    /// standard ligatures, each on or off. `apart`: its letters stand apart,
    /// so none grows together with the next.
    pub fn features(self, apart: bool) -> impl Iterator<Item = ([u8; 4], bool)> {
        let kinds = self.ligatures.unwrap_or(Ligatures::USUAL);
        let rare = |kind| (kinds.has(kind) && !apart).then_some(true);
        /* Two that exclude each other: the one asked for goes on. */
        let either = |first: Option<bool>, on: bool| first.filter(|v| *v == on).map(|_| true);
        let named = [
            (
                *b"clig",
                (!kinds.has(Ligatures::CONTEXTUAL)).then_some(false),
            ),
            (*b"hlig", rare(Ligatures::HISTORICAL)),
            (*b"dlig", rare(Ligatures::DISCRETIONAL)),
            (*b"lnum", either(self.lining_digits, true)),
            (*b"onum", either(self.lining_digits, false)),
            (*b"tnum", either(self.tabular_digits, true)),
            (*b"pnum", either(self.tabular_digits, false)),
            (*b"calt", self.contextual_shapes),
        ];
        let sets = self.stylistic_sets.unwrap_or(0);
        let named = named
            .into_iter()
            .filter_map(|(tag, on)| on.map(|on| (tag, on)));
        named.chain((0..SETS).filter(move |n| sets & (1 << n) != 0).map(|n| {
            let [tens, ones] = [(n + 1) / 10, (n + 1) % 10].map(|d| b'0' + d as u8);
            ([b's', b's', tens, ones], true)
        }))
    }
}

/// What a grab-bag fragment says of the kerning or the ligatures; `None` for
/// any other element and for a value nobody can read.
fn spelled(fragment: &[u8]) -> Option<Typography> {
    let tag = std::str::from_utf8(fragment).ok()?;
    let mut said = Typography::UNSET;
    if tag.starts_with("<w:kern") {
        said.kern_from_half_pt = Some(crate::xml_attr(tag, "w:val")?.trim().parse().ok()?);
    } else if tag.starts_with("<w14:ligatures") {
        let kinds = crate::xml_attr(tag, "w14:val")?;
        said.ligatures = Some(Ligatures::from_token(&kinds));
    } else {
        return None;
    }
    Some(said)
}

impl SpanStyle {
    fn keep_fragments(&mut self, keep: impl Fn(&[u8]) -> bool) {
        if let Some(bag) = self.grab_bag.as_deref_mut() {
            bag.fragments.retain(|f| keep(f));
            if bag.is_empty() {
                self.grab_bag = None;
            }
        }
    }

    /// The grab bag keeps how a file spells the kerning and the ligatures the
    /// text says; what it spells and the text does not say goes out of it.
    pub fn drop_stale_typography(&mut self) {
        let look = self.typography;
        self.keep_fragments(|f| spelled(f).is_none_or(|said| look.merged_with(said) == look));
    }

    /// For a comparison of looks: without how they are spelled.
    pub(crate) fn forget_spelled_typography(&mut self) {
        self.keep_fragments(|f| spelled(f).is_none());
    }
}

#[cfg(test)]
#[path = "typography_tests.rs"]
mod tests;
