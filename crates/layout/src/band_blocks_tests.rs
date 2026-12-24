//! Issue #1379 — [`BandBlocks`].

use super::*;
use crate::boxes::{HeaderFooterBox, ParaFlow, ParagraphBox, Point, Size};
use std::sync::atomic::{AtomicU32, Ordering};
use text_pipeline::ShapingDirection;

/// `n` lines without text.
fn lines(n: u32) -> Vec<LayoutBlock> {
    let paragraph = |id| ParagraphBox {
        origin: Point { x: 0.0, y: 0.0 },
        size: Size {
            width: 200.0,
            height: 16.0,
        },
        lines: Vec::new(),
        direction: ShapingDirection::Ltr,
        marker: None,
        source_paragraph_id: id,
        fields: Vec::new(),
        page_break_after_line: Vec::new(),
        borders: None,
        shading: None,
        bars: Vec::new(),
        keep_next: false,
        flow: ParaFlow::default(),
        review_mark: None,
        source: None,
    };
    let block = |id| LayoutBlock::Paragraph(paragraph(id));
    (0..n).map(block).collect()
}

/// `n` lines laid out when they are read, and how often that was done.
fn later(n: u32) -> (BandBlocks, impl Fn() -> u32) {
    let times = Arc::new(AtomicU32::new(0));
    let count = Arc::clone(&times);
    let blocks = BandBlocks::later(move || {
        count.fetch_add(1, Ordering::Relaxed);
        lines(n)
    });
    (blocks, move || times.load(Ordering::Relaxed))
}

#[test]
fn a_header_is_laid_out_when_it_is_read_and_only_once() {
    let (blocks, times) = later(2);
    let copy = blocks.clone();
    let band = HeaderFooterBox {
        blocks,
        source_rid: None,
    };
    assert_eq!(times(), 0, "a page that holds it asks for nothing");

    assert_eq!(band.blocks.len(), 2);
    assert_eq!(band.content_height(), 16.0);
    assert_eq!(times(), 1);
    let read = band.clone();
    assert_eq!(read, band);
    assert_eq!(times(), 1, "a copy has what was read");

    assert_eq!(copy, BandBlocks::from(lines(2)));
    assert_eq!(times(), 2, "one made before that has not");
    assert_ne!(copy, BandBlocks::from(lines(1)));
}

#[test]
fn what_is_changed_in_it_stays() {
    let (mut blocks, times) = later(2);
    blocks.pop();
    assert_eq!((blocks.len(), times()), (1, 1));
    assert_eq!(blocks.clone().into_vec(), lines(1));
    assert_eq!(later(3).0.into_vec(), lines(3));
    assert_eq!(times(), 1);
}
