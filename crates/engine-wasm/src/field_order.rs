//! Issue #1289 — on which side of an Arabic word the page number of a header or
//! a footer stands.
//!
//! A run says how its text reads (`<w:rtl/>`), and one that says nothing reads
//! from left to right: digits behind a marked Arabic word stay on the word's
//! right side (`text_pipeline::ParagraphBidi::of_runs`). Word makes one
//! exception, measured on its own pages: in a header and in a footer the number
//! a `PAGE` or `NUMPAGES` field gives, in runs that say nothing, reads with the
//! text in front of it. The second number of `Page 2 / صفحة 2` stands on the
//! left of the Arabic word, where a reader of Arabic looks for it. In the body
//! the same field stands like typed digits, and in a header so does every other
//! field (`QUOTE`, `DATE`). `SECTION` and `SECTIONPAGES`, which nobody
//! measured, go with the page's numbers.

use super::StyleContext;
use std::ops::Range;
use text_pipeline::RunOrder;

/// The numbers of `para` that read with the text in front of them where their
/// runs say nothing.
pub(crate) fn numbers(para: &engine::Paragraph, sctx: StyleContext) -> Vec<Range<u32>> {
    match sctx.band {
        true => para.numbers_from_the_page(),
        false => Vec::new(),
    }
}

/// How the runs of one paragraph read, asked about one after the other.
pub(crate) struct Reading {
    numbers: Vec<Range<u32>>,
    /// What the text in front of the next run says.
    in_front: RunOrder,
}

impl Reading {
    pub(crate) fn of(para: &engine::Paragraph, sctx: StyleContext) -> Self {
        Reading {
            numbers: numbers(para, sctx),
            in_front: RunOrder::LeftToRight,
        }
    }

    /// The parts of `run`, whose text is in `style`, and how they read: the
    /// number it starts in like the text in front of it, where `style` says
    /// nothing, and the rest as it says.
    pub(crate) fn of_run(
        &mut self,
        style: &engine::SpanStyle,
        run: Range<u32>,
    ) -> impl Iterator<Item = (Range<u32>, RunOrder)> + use<> {
        let own = style.run_order();
        let led = match style.rtl {
            None if self.in_front.is_rtl() => self.end_of_number(run.start).min(run.end),
            _ => run.start,
        };
        let led_part = (run.start < led).then_some((run.start..led, self.in_front));
        let rest = (led < run.end || led_part.is_none()).then_some((led..run.end, own));
        if led < run.end {
            self.in_front = own;
        }
        led_part.into_iter().chain(rest)
    }

    /// Where the number that holds the byte `at` ends; `at` where none does.
    fn end_of_number(&self, at: u32) -> u32 {
        let next = self.numbers.partition_point(|r| r.end <= at);
        let number = self.numbers.get(next).filter(|r| r.start <= at);
        number.map_or(at, |r| r.end)
    }
}
