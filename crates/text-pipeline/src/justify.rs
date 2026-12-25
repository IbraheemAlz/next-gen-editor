//! Where the lines of a paragraph go, and how a line gives away the room it
//! has to spare.

/// `w:jc`. `Start` and `End` go by the paragraph's direction.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Alignment {
    Start,
    End,
    Center,
    /// `both`: a line that wrapped goes from margin to margin, by its spaces,
    /// in Arabic text as in any other.
    Justify,
    /// `distribute`: every line does, the last one too, and where the letters
    /// do not join they give way as well.
    Distribute,
    /// `lowKashida`: like `Justify`, but by drawing the letters of Arabic
    /// words out.
    LowKashida,
    /// `mediumKashida`: the same with more room for it.
    MediumKashida,
    /// `highKashida`: with the most.
    HighKashida,
}

impl Alignment {
    /// The lines go from margin to margin.
    pub fn is_justified(self) -> bool {
        !matches!(self, Self::Start | Self::End | Self::Center)
    }

    /// Issue #1271 — the letters of Arabic words are drawn out.
    pub fn draws_out(self) -> bool {
        matches!(
            self,
            Self::LowKashida | Self::MediumKashida | Self::HighKashida
        )
    }

    /// A line may squeeze its spaces to take one more word (issue #1241).
    /// Word never does where it draws letters out.
    pub fn squeezes(self) -> bool {
        matches!(self, Self::Justify | Self::Distribute)
    }

    /// Issue #1271 — how much of a line its words may take: the rest is kept
    /// for the strokes. Read from Word's own PDF (`tools/layout-compare`,
    /// `make_probes.py`, `justify-arabic`): of 28 lines the fullest that did
    /// not wrap and the emptiest that did leave 1/1.10 to 1/1.12 and 1/1.248
    /// to 1/1.253. Word's HTML says the same: `text-kashida:10%` and `20%`.
    pub fn fill(self) -> f32 {
        match self {
            Self::MediumKashida => 0.9,
            Self::HighKashida => 0.8,
            _ => 1.0,
        }
    }
}
