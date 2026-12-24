//! Where the ends of a source wrapper go among the ends and starts of the
//! links, changes and fields at one offset.

use super::*;

fn bounds(closes: &[(u32, u32)], opens: &[(u32, u32)]) -> Boundaries {
    let mut b = Boundaries::default();
    for &(s, e) in closes {
        b.close(s, e).push('c');
    }
    for &(s, e) in opens {
        b.open(s, e).push('o');
    }
    b
}

fn mark(pair: Option<PairEnd>, closes_after: u8, opens_before: u8) -> OutMarker<'static> {
    OutMarker {
        at: 0,
        xml: b"",
        comment: None,
        closes_after,
        opens_before,
        pair,
    }
}

fn start(pair: usize, start: usize, end: usize, opens_before: u8) -> OutMarker<'static> {
    let p = PairEnd {
        pair,
        start,
        end,
        guide: false,
        opens: true,
    };
    mark(Some(p), 0, opens_before)
}

fn end(pair: usize, start: usize, end: usize) -> OutMarker<'static> {
    let p = PairEnd {
        pair,
        start,
        end,
        guide: false,
        opens: false,
    };
    mark(Some(p), 0, 0)
}

#[test]
fn the_longer_one_is_outside_whatever_the_source_said() {
    /* A link over [3, 9), a wrapper over its first half and one that
    reaches further. */
    let b = bounds(&[], &[(3, 9)]);
    let mut sides = Sides::default();
    for said in 0..3 {
        assert_eq!(places(&b, &[start(0, 3, 6, said)], &mut sides), [1]);
        assert_eq!(places(&b, &[start(1, 3, 12, said)], &mut sides), [0]);
    }
    let b = bounds(&[(3, 9)], &[]);
    assert_eq!(places(&b, &[end(2, 5, 9)], &mut sides), [0]);
    assert_eq!(places(&b, &[end(3, 1, 9)], &mut sides), [1]);
}

#[test]
fn over_the_same_text_the_source_decides_and_the_end_follows_the_start() {
    let (open, close) = (bounds(&[], &[(3, 9)]), bounds(&[(3, 9)], &[]));
    for (said, starts_at, ends_at) in [(0, 0, 1), (1, 1, 0), (9, 1, 0)] {
        let mut sides = Sides::default();
        assert_eq!(
            places(&open, &[start(0, 3, 9, said)], &mut sides),
            [starts_at]
        );
        assert_eq!(places(&close, &[end(0, 3, 9)], &mut sides), [ends_at]);
    }
}

#[test]
fn an_inner_wrapper_never_starts_in_front_of_the_outer() {
    /* Both over the link's text; the source had the outer one inside the
    link and the slot of the inner one was lost. */
    let mut sides = Sides::default();
    let open = bounds(&[], &[(3, 9)]);
    let marks = [start(0, 3, 9, 1), start(1, 3, 9, 0)];
    assert_eq!(places(&open, &marks, &mut sides), [1, 1]);
    let close = bounds(&[(3, 9)], &[]);
    let marks = [end(1, 3, 9), end(0, 3, 9)];
    assert_eq!(places(&close, &marks, &mut sides), [0, 0]);
}

#[test]
fn an_empty_wrapper_stays_in_one_piece_and_where_it_was() {
    let mut sides = Sides::default();
    let b = bounds(&[(1, 3)], &[(3, 9)]);
    /* Its end was read with another slot than its start. */
    assert_eq!(
        places(&b, &[start(0, 3, 3, 1), end(0, 3, 3)], &mut sides),
        [2, 2]
    );
    /* Between the wrapper that ends here and the one that begins. */
    let marks = [
        end(1, 1, 3),
        start(0, 3, 3, 0),
        end(0, 3, 3),
        start(2, 3, 5, 1),
    ];
    let at = places(&b, &marks, &mut sides);
    assert!(at.is_sorted(), "{at:?}");
    assert_eq!(at[1], at[2]);
}
