use super::*;
use crate::boxes::{LineBox, PageBox, ParaFlow, Point, Size, TableBox};
use crate::page::Margins;
use crate::paginate::{HeaderBands, PageGeometry, Paginator, split_paragraph_at_line};
use engine::BorderStyle;

const LINE: f32 = 20.0;
const WIDTH: f32 = 400.0;

fn stroke(sz: u16, space: u16) -> Option<BorderStroke> {
    Some(BorderStroke {
        style: BorderStyle::Single,
        size_eighth_pt: sz,
        space_pt: Some(space),
        ..Default::default()
    })
}

/// A 2 pt box, 4 pt above / below and 6 pt beside the text.
fn boxed() -> CellBorders {
    CellBorders {
        top: stroke(16, 4),
        left: stroke(16, 6),
        bottom: stroke(16, 4),
        right: stroke(16, 6),
        ..Default::default()
    }
}

/// [`boxed`] with a 1 pt `w:between` rule, 5 pt from the text.
fn ruled() -> CellBorders {
    CellBorders {
        inside_h: stroke(8, 5),
        ..boxed()
    }
}

fn bare(lines: usize, id: u32) -> ParagraphBox {
    ParagraphBox {
        origin: Point::default(),
        size: Size {
            width: WIDTH,
            height: lines as f32 * LINE,
        },
        lines: (0..lines)
            .map(|i| LineBox {
                origin: Point {
                    x: 0.0,
                    y: i as f32 * LINE,
                },
                baseline: 15.0,
                height: LINE,
                spare: 0.0,
                width: 200.0,
                runs: Default::default(),
                alignment: text_pipeline::Alignment::Start,
                source_start: i as u32,
                segments: Vec::new(),
                segment: 0,
                hyphen: Default::default(),
            })
            .collect(),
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
    }
}

fn fill(rgba: [u8; 4], inset: [f32; 2]) -> Option<ParagraphFill> {
    Some(ParagraphFill {
        shade: rgba.into(),
        inset,
        lines: [[0.0; 2]; 2],
        scale: 1.0,
    })
}

fn para(lines: usize, id: u32, strokes: &CellBorders) -> ParagraphBox {
    let mut p = bare(lines, id);
    p.set_borders(ParagraphBorders::new(strokes, [0.0; 2], 1.0));
    p
}

fn block(p: ParagraphBox) -> LayoutBlock {
    LayoutBlock::Paragraph(p)
}

/// Stack `paras` like a cell / band loop does, `gap` apart.
fn stack(paras: Vec<ParagraphBox>, gap: f32) -> Vec<LayoutBlock> {
    let mut out: Vec<LayoutBlock> = Vec::new();
    let mut y = 0.0;
    for p in paras {
        let mut b = block(p);
        y = join_stacked(LayoutBlock::last_shown(&mut out), &mut b, y);
        b.set_origin(Point { x: 0.0, y });
        y += b.size().height + gap;
        out.push(b);
    }
    out
}

fn as_para(b: &LayoutBlock) -> &ParagraphBox {
    b.as_paragraph().expect("a paragraph")
}

fn edges(blocks: &[LayoutBlock], i: usize) -> Vec<DecorEdge> {
    paragraph_decor(blocks, i, BorderUnits::PDF, None).edges
}

/// The rects an edge fills in PDF units.
fn rects(e: &DecorEdge) -> Vec<[f32; 4]> {
    let mut out = Vec::new();
    e.pieces([0.0; 2], BorderUnits::PDF, &mut |p| {
        let (l, t, r, b) = p.rect();
        out.push([l, t, r, b]);
    });
    out
}

fn near(a: &[f32; 4], b: [f32; 4]) -> bool {
    a.iter().zip(b).all(|(x, y)| (x - y).abs() < 1e-3)
}

#[test]
fn a_border_takes_its_space_and_width_above_and_below_the_text() {
    let mut p = bare(3, 1);
    p.set_borders(ParagraphBorders::new(&boxed(), [0.0; 2], 2.0));
    /* (4 + 2) pt at scale 2. */
    assert_eq!(p.text_top(), 12.0);
    assert_eq!(p.lines[0].origin.y, 12.0);
    assert_eq!(p.size.height, 3.0 * LINE + 24.0);
    assert_eq!(p.text_height(), 3.0 * LINE);
    assert_eq!(p.size.width, WIDTH, "left / right take no room");
    assert_eq!(p.lines[0].origin.x, 0.0, "and never move the text");
    /* Replacing the borders gives the old room back. */
    p.set_borders(None);
    assert_eq!(p.size.height, 3.0 * LINE);
    assert_eq!(p.lines[0].origin.y, 0.0);

    /* Borders that draw nothing are none; one edge takes its side only. */
    let nil = CellBorders {
        top: Some(BorderStroke {
            style: BorderStyle::None,
            space_pt: Some(9),
            ..Default::default()
        }),
        ..Default::default()
    };
    assert_eq!(ParagraphBorders::new(&nil, [0.0; 2], 1.0), None);
    let rule = CellBorders {
        bottom: stroke(8, 1),
        ..Default::default()
    };
    let p = para(1, 1, &rule);
    assert_eq!((p.text_top(), p.size.height), (0.0, LINE + 2.0));
}

/// The box stands `w:space` outside the text area on every side, closed at
/// its corners, whatever thickness the painter clamps the line to.
#[test]
fn the_painted_box_keeps_its_distance_from_the_text() {
    let mut p = bare(1, 1);
    p.set_borders(ParagraphBorders::new(&boxed(), [30.0, 10.0], 1.0));
    let blocks = [block(p)];
    let e = edges(&blocks, 0);
    let got: Vec<[f32; 4]> = e.iter().flat_map(rects).collect();
    /* Text area 30..390 x 6..26. */
    assert!(near(&got[0], [22.0, 0.0, 398.0, 2.0]), "top {got:?}");
    assert!(near(&got[1], [22.0, 0.0, 24.0, 32.0]), "left {got:?}");
    assert!(near(&got[2], [396.0, 0.0, 398.0, 32.0]), "right {got:?}");
    assert!(near(&got[3], [22.0, 30.0, 398.0, 32.0]), "bottom {got:?}");

    /* A hairline (1/4 pt) drawn one unit wide: its inner side does not
    move, the extra width goes outward. */
    let hair = CellBorders {
        top: stroke(2, 1),
        ..Default::default()
    };
    let blocks = [block(para(1, 1, &hair))];
    let e = &paragraph_decor(&blocks, 0, BorderUnits::screen(1.0), None).edges[0];
    let text_top = as_para(&blocks[0]).text_top();
    assert!((text_top - 1.25).abs() < 1e-4);
    assert!((e.line[1] + 0.5 - (text_top - 1.0)).abs() < 1e-4, "{e:?}");
}

/// A rule with no line beside it ends flush with the text area.
#[test]
fn a_lone_rule_spans_exactly_the_text_width() {
    let rule = CellBorders {
        bottom: stroke(24, 2),
        ..Default::default()
    };
    let blocks = [block(para(1, 1, &rule))];
    let e = edges(&blocks, 0);
    assert_eq!(e.len(), 1);
    assert!(near(&rects(&e[0])[0], [0.0, 22.0, WIDTH, 25.0]), "{e:?}");
}

#[test]
fn identical_neighbours_paint_one_box_with_their_spacing_inside() {
    let mut paras: Vec<ParagraphBox> = (1..=3).map(|i| para(1, i, &boxed())).collect();
    for p in &mut paras {
        p.shading = fill([1, 2, 3, 255], [0.0; 2]);
    }
    let blocks = stack(paras, 10.0);
    /* 6 + line, 10, line, 10, line + 6: no border room between members. */
    let tops: Vec<f32> = blocks.iter().map(|b| b.origin().y).collect();
    assert_eq!(tops, [0.0, 36.0, 66.0]);
    let text: Vec<f32> = blocks
        .iter()
        .map(|b| b.origin().y + as_para(b).lines[0].origin.y)
        .collect();
    assert_eq!(text, [6.0, 36.0, 66.0]);
    let e = edges(&blocks, 0);
    assert_eq!(
        e.iter().map(|e| e.side).collect::<Vec<_>>(),
        [
            BorderSide::Top,
            BorderSide::Left,
            BorderSide::Right,
            BorderSide::Bottom
        ]
    );
    /* The left line runs the whole box in one piece: 0 .. 66 + 20 + 6. */
    assert!(near(&rects(&e[1])[0], [-8.0, 0.0, -6.0, 92.0]), "{e:?}");
    /* The first member paints everybody's shading, without a hole. */
    let fills = paragraph_decor(&blocks, 0, BorderUnits::PDF, None).fills;
    let bands: Vec<(f32, f32)> = fills.iter().map(|(r, _)| (r[1], r[3])).collect();
    assert_eq!(bands, [(1.0, 36.0), (36.0, 66.0), (66.0, 91.0)]);
    for i in 1..3 {
        let d = paragraph_decor(&blocks, i, BorderUnits::PDF, None);
        assert_eq!(d, ParagraphDecor::default(), "member {i} paints nothing");
    }
}

#[test]
fn the_between_rule_keeps_its_space_on_both_sides() {
    let blocks = stack(vec![para(1, 1, &ruled()), para(1, 2, &ruled())], 0.0);
    /* 6 + 20 text, 5 space, 1 rule, 5 space, 20 text, 6. */
    let second = blocks[1].origin().y + as_para(&blocks[1]).text_top();
    assert_eq!(second, 6.0 + LINE + 11.0);
    let bottom = blocks[1].origin().y + blocks[1].size().height;
    assert_eq!(bottom, second + LINE + 6.0);
    let e = edges(&blocks, 0);
    assert_eq!(e.len(), 5);
    let rule = rects(&e[4])[0];
    /* Between the two texts, from the left line's centre to the right
    one's: it never shows outside the box. */
    assert!(
        near(&rule, [-7.0, 31.0, WIDTH + 7.0, 32.0]),
        "the rule: {rule:?}"
    );
}

#[test]
fn other_borders_indents_or_a_table_start_a_new_box() {
    let two = |a: ParagraphBox, b: ParagraphBox| {
        let blocks = stack(vec![a, b], 0.0);
        (0..2).map(|i| edges(&blocks, i).len()).collect::<Vec<_>>()
    };
    assert_eq!(two(para(1, 1, &boxed()), para(1, 2, &boxed())), [4, 0]);
    let mut other = boxed();
    other.left = stroke(8, 6);
    assert_eq!(two(para(1, 1, &boxed()), para(1, 2, &other)), [4, 4]);
    let mut indented = bare(1, 2);
    indented.set_borders(ParagraphBorders::new(&boxed(), [36.0, 0.0], 1.0));
    assert_eq!(two(para(1, 1, &boxed()), indented), [4, 4]);
    assert_eq!(two(para(1, 1, &boxed()), bare(1, 2)), [4, 0]);

    let table = LayoutBlock::Table(TableBox {
        origin: Point::default(),
        size: Size {
            width: WIDTH,
            height: 10.0,
        },
        columns: Vec::new(),
        rows: Vec::new(),
        outer_borders: CellBorders::default(),
        placement_dx: 0.0,
    });
    let mut above = table;
    let mut below = block(para(1, 1, &boxed()));
    assert_eq!(join_stacked(Some(&mut above), &mut below, 10.0), 10.0);
    assert_eq!(below.size().height, LINE + 12.0, "closed on both sides");
}

/// Two fragments of ONE paragraph stacked again (a column balance) are one
/// box without a `w:between` rule.
#[test]
fn fragments_of_one_paragraph_rejoin_without_a_rule() {
    let whole = para(4, 7, &ruled());
    let (head, tail) = split_paragraph_at_line(&whole, 6.0 + 2.0 * LINE + 6.0);
    let blocks = stack(vec![head.expect("head"), tail.expect("tail")], 0.0);
    assert_eq!(edges(&blocks, 0).len(), 4, "no rule");
    let bottom = blocks[1].origin().y + blocks[1].size().height;
    assert_eq!(bottom, whole.size.height, "the uncut paragraph again");
}

/// Issue #648 — inside a table cell a side line that fits the padding is
/// drawn; one that would leave the cell is not, and the box ends at the
/// cell edge.
#[test]
fn a_box_wider_than_its_cell_ends_at_the_cell_edge() {
    let blocks = [block(para(1, 1, &boxed()))];
    let clip = |pad: f32| Some((-pad, WIDTH + pad));
    let fits = paragraph_decor(&blocks, 0, BorderUnits::PDF, clip(8.0));
    assert_eq!(fits.edges.len(), 4);
    let cut = paragraph_decor(&blocks, 0, BorderUnits::PDF, clip(5.0));
    assert_eq!(
        cut.edges.iter().map(|e| e.side).collect::<Vec<_>>(),
        [BorderSide::Top, BorderSide::Bottom]
    );
    let top = rects(&cut.edges[0])[0];
    assert!((top[0] + 5.0).abs() < 1e-3 && (top[2] - WIDTH - 5.0).abs() < 1e-3);
}

fn sides(blocks: &[LayoutBlock], i: usize) -> Vec<BorderSide> {
    edges(blocks, i).iter().map(|e| e.side).collect()
}

/// Issue #823 — a cut box stays open, as in Word: the part above the cut
/// has no bottom border and no room for one, the part below it no top
/// border; the side lines run to the end of the text.
#[test]
fn a_cut_paragraph_stays_open_at_the_cut() {
    use BorderSide::{Bottom, Left, Right, Top};
    let p = para(5, 1, &boxed());
    let three = 6.0 + 3.0 * LINE;
    let (head, tail) = split_paragraph_at_line(&p, three);
    let (head, tail) = (head.expect("head"), tail.expect("tail"));
    assert_eq!((head.lines.len(), head.size.height), (3, three));
    assert_eq!((tail.lines.len(), tail.size.height), (2, 2.0 * LINE + 6.0));
    assert_eq!(tail.lines[0].origin.y, 0.0);
    let (upper, lower) = ([block(head)], [block(tail)]);
    assert_eq!(sides(&upper, 0), [Top, Left, Right]);
    assert_eq!(sides(&lower, 0), [Left, Right, Bottom]);
    let left = rects(&edges(&upper, 0)[1])[0];
    assert!(near(&left, [-8.0, 0.0, -6.0, three]), "{left:?}");
    let left = rects(&edges(&lower, 0)[0])[0];
    assert!(near(&left, [-8.0, 0.0, -6.0, 2.0 * LINE + 6.0]), "{left:?}");

    let (head, _) = split_paragraph_at_line(&p, three - 0.5);
    assert_eq!(head.expect("head").lines.len(), 2);
    /* The bottom border goes with the last line. */
    let (head, tail) = split_paragraph_at_line(&p, p.size.height - 0.5);
    assert_eq!(head.expect("head").lines.len(), 4);
    assert_eq!(tail.expect("tail").size.height, LINE + 6.0);
    let one = para(1, 1, &boxed());
    let (head, tail) = split_paragraph_at_line(&one, 6.0 + LINE + 5.0);
    assert!(head.is_none(), "a line without room for its border moves");
    assert_eq!(tail.expect("whole").size.height, one.size.height);
    /* A part of a part is open on both sides. */
    let (_, tail) = split_paragraph_at_line(&p, 6.0 + LINE);
    let (middle, _) = split_paragraph_at_line(&tail.expect("tail"), 2.0 * LINE);
    let middle = middle.expect("middle");
    assert_eq!((middle.lines.len(), middle.size.height), (2, 2.0 * LINE));
    assert_eq!(sides(&[block(middle)], 0), [Left, Right]);
}

/// A footnote's paragraphs have no source id: the halves of one are still
/// not two members with a rule between them, and the rest of a note that is
/// cut a second time stays open at its top.
#[test]
fn paragraphs_without_an_id_are_cut_like_the_others() {
    use BorderSide::{Bottom, Left, Right};
    const NONE: u32 = ParagraphBox::NO_SOURCE_ID;
    let (head, tail) = split_paragraph_at_line(&para(3, NONE, &ruled()), 6.0 + LINE);
    let mut head = block(head.expect("head"));
    let mut tail = block(tail.expect("tail"));
    cut_apart(Some(&mut head), &mut tail);
    assert_eq!(state_of(&head).1[1], BorderJoin::Fragment);
    assert_eq!(state_of(&tail).1[0], BorderJoin::Fragment);
    assert_eq!(head.size().height, 6.0 + LINE, "no room for a rule");
    assert_eq!(as_para(&tail).lines[0].origin.y, 0.0);

    let two = vec![para(1, NONE, &boxed()), para(2, NONE, &boxed())];
    let mut group = stack(two, 0.0);
    let mut lower = group.pop().expect("the lower member");
    cut_apart(group.last_mut(), &mut lower);
    for part in ["cut", "cut again"] {
        assert_eq!(
            sides(std::slice::from_ref(&lower), 0),
            [Left, Right, Bottom],
            "{part}"
        );
        join_stacked(None, &mut lower, 0.0);
    }
    assert_eq!(lower.size().height, 2.0 * LINE + 6.0);
}

/* ------------------------------------------------------------------ */
/* The paginator                                                       */
/* ------------------------------------------------------------------ */

/// A page whose content area is `WIDTH` x 200 (ten lines).
fn paginator() -> Paginator<'static> {
    let geometry = PageGeometry {
        width: WIDTH + 100.0,
        height: 300.0,
        margins: Margins {
            top: 50.0,
            right: 50.0,
            bottom: 50.0,
            left: 50.0,
        },
        header_offset: 10.0,
        footer_offset: 10.0,
        exact: Default::default(),
    };
    Paginator::new(
        geometry,
        HeaderBands::default(),
        HeaderBands::default(),
        false,
        false,
    )
    .with_strict_watchdog(true)
}

fn lines_on(pages: &[PageBox]) -> Vec<Vec<usize>> {
    pages
        .iter()
        .map(|p| p.blocks.iter().map(|b| as_para(b).lines.len()).collect())
        .collect()
}

/// Every box ends inside the content area, its text between its borders,
/// and no two blocks of a page overlap.
fn assert_fits(pages: &[PageBox]) {
    for (i, page) in pages.iter().enumerate() {
        let mut bottom = 0.0_f32;
        for b in &page.blocks {
            let (y, h) = (b.origin().y, b.size().height);
            assert!(y >= bottom - 1e-3, "page {i}: overlap at {y} < {bottom}");
            bottom = y + h;
            assert!(bottom <= 200.0 + 1e-3, "page {i}: {bottom} overruns");
        }
        /* The painted boxes too. */
        for k in 0..page.blocks.len() {
            for r in edges(&page.blocks, k).iter().flat_map(rects) {
                assert!(r[1] >= -1e-3 && r[3] <= 200.0 + 1e-3, "page {i}: {r:?}");
            }
        }
    }
}

#[test]
fn a_page_break_leaves_the_box_open_on_both_pages() {
    use BorderSide::{Bottom, Left, Right, Top};
    /* Ten bare lines fill the page; under the top border's 6, nine. */
    let mut pag = paginator();
    pag.push_block(block(bare(20, 1)), 0.0, 0.0);
    assert_eq!(lines_on(&pag.finish()), [[10], [10]]);
    let mut pag = paginator();
    pag.push_block(block(para(20, 1, &boxed())), 0.0, 0.0);
    let pages = pag.finish();
    assert_eq!(lines_on(&pages), [[9], [10], [1]]);
    assert_fits(&pages);
    let painted: Vec<Vec<BorderSide>> = pages.iter().map(|p| sides(&p.blocks, 0)).collect();
    assert_eq!(
        painted,
        [
            vec![Top, Left, Right],
            vec![Left, Right],
            vec![Left, Right, Bottom]
        ]
    );
    let tops: Vec<f32> = pages
        .iter()
        .map(|p| as_para(&p.blocks[0]).text_top())
        .collect();
    assert_eq!(tops, [6.0, 0.0, 0.0]);
}

#[test]
fn a_border_group_goes_on_over_a_page_break() {
    let mut pag = paginator();
    for i in 0..8 {
        pag.push_block(block(para(1, i, &ruled())), 0.0, 0.0);
    }
    let pages = pag.finish();
    /* 6 + 6 lines + 5 rules x 11 + 6 = 187; a seventh member needs 31. */
    assert_eq!(lines_on(&pages), [vec![1; 6], vec![1; 2]]);
    assert_fits(&pages);
    for (p, members) in pages.iter().zip([6usize, 2]) {
        assert!((1..members).all(|k| edges(&p.blocks, k).is_empty()));
    }
    use BorderSide::{Bottom, Left, Right, Top};
    let rules = |n: usize| std::iter::repeat_n(Top, n);
    /* Page 1: no bottom border; the side lines run through the space the
    `w:between` rule keeps (5), the rule itself is on page 2, above. */
    let first: Vec<BorderSide> = [Top, Left, Right].into_iter().chain(rules(5)).collect();
    assert_eq!(sides(&pages[0].blocks, 0), first);
    let last = as_para(&pages[0].blocks[5]);
    assert_eq!(last.size.height - last.text_height(), 6.0 + 5.0);
    let second: Vec<BorderSide> = [Left, Right, Bottom].into_iter().chain(rules(2)).collect();
    assert_eq!(sides(&pages[1].blocks, 0), second);
    assert_eq!(as_para(&pages[1].blocks[0]).text_top(), 6.0);
    let rule = rects(&edges(&pages[1].blocks, 0)[3])[0];
    assert!(near(&rule, [-7.0, 0.0, WIDTH + 7.0, 1.0]), "{rule:?}");
}

/// Issue #923 — a paragraph whose box goes on in the next one keeps no room
/// for a bottom line that is never drawn under it; one whose box ends there
/// does, and moves its last line on when the line has no room.
#[test]
fn a_box_that_goes_on_needs_no_room_to_close() {
    let pages = |goes_on: bool, next: &CellBorders| {
        let mut pag = paginator();
        pag.push_block(block(bare(1, 0)), 0.0, 0.0);
        /* 20 + 10 + 6 + 8 lines = 196; the bottom border needs 6 more. */
        let mut p = para(8, 1, &boxed());
        p.borders.as_mut().unwrap().goes_on = goes_on;
        pag.push_block(block(p), 10.0, 0.0);
        pag.push_block(block(para(2, 2, next)), 0.0, 0.0);
        pag.finish()
    };
    let goes_on = pages(true, &boxed());
    assert_eq!(lines_on(&goes_on), [vec![1, 8], vec![2]]);
    assert_fits(&goes_on);
    let (above, below) = (&goes_on[0].blocks[1], &goes_on[1].blocks[0]);
    assert_eq!(above.size().height, 6.0 + 8.0 * LINE);
    assert_eq!(below.size().height, 2.0 * LINE + 6.0);
    let ends = pages(false, &CellBorders::default());
    assert_eq!(lines_on(&ends), [vec![1, 7], vec![1, 2]]);
    assert_fits(&ends);
}

/// A member that does not fit leaves the cursor and the box above it as if
/// it had never been tried: the same pages as with a page break before it.
#[test]
fn a_member_that_moves_on_takes_the_join_back() {
    let mut pag = paginator();
    pag.push_block(block(para(8, 1, &boxed())), 0.0, 0.0);
    pag.push_block(block(para(2, 2, &boxed())), 0.0, 0.0);
    /* 6 + 8 lines (166) + one joined line (186): one line of the follower
    stays, joined; its tail opens page 2. */
    let pages = pag.finish();
    assert_eq!(lines_on(&pages), [vec![8, 1], vec![1]]);
    assert_fits(&pages);
    assert_eq!(edges(&pages[0].blocks, 0).len(), 3, "open below");
    assert!(edges(&pages[0].blocks, 1).is_empty(), "joined");

    let mut pag = paginator();
    pag.push_block(block(para(9, 1, &boxed())), 0.0, 0.0);
    pag.push_block(block(para(2, 2, &boxed())), 0.0, 0.0);
    let pages = pag.finish();
    assert_eq!(lines_on(&pages), [[9], [2]]);
    assert_fits(&pages);
    assert_eq!(as_para(&pages[0].blocks[0]).size.height, 186.0, "open");
    assert_eq!(as_para(&pages[1].blocks[0]).size.height, 46.0, "open");
    /* Another box after the break: both are whole. */
    let mut pag = paginator();
    pag.push_block(block(para(9, 1, &boxed())), 0.0, 0.0);
    pag.push_block(block(para(2, 2, &ruled())), 0.0, 0.0);
    let pages = pag.finish();
    assert_eq!(as_para(&pages[0].blocks[0]).size.height, 192.0, "closed");
    assert_eq!(as_para(&pages[1].blocks[0]).size.height, 52.0, "closed");
}

/// Issue #87's keep-with-next chain leaving a border group: the box goes on
/// over the break between the member it stood under and the chain.
#[test]
fn a_relocated_keep_chain_leaves_the_box_open() {
    let mut pag = paginator();
    pag.push_block(block(para(5, 1, &boxed())), 0.0, 0.0);
    let mut heading = para(1, 2, &boxed());
    heading.keep_next = true;
    pag.push_block(block(heading), 0.0, 0.0);
    let mut follower = para(5, 3, &boxed());
    follower.flow.keep_lines = true;
    pag.push_block(block(follower), 0.0, 0.0);
    let pages = pag.finish();
    assert_eq!(lines_on(&pages), [vec![5], vec![1, 5]]);
    assert_fits(&pages);
    assert_eq!(as_para(&pages[0].blocks[0]).size.height, 106.0);
    assert_eq!(edges(&pages[1].blocks, 0).len(), 3);
    assert!(edges(&pages[1].blocks, 1).is_empty(), "joined on page 2");
}

/// A forced break inside a joined paragraph re-enters the flow: the join is
/// not counted twice.
#[test]
fn a_forced_break_inside_a_member_keeps_the_boxes_apart_from_the_text() {
    let mut pag = paginator();
    pag.push_block(block(para(2, 1, &boxed())), 0.0, 0.0);
    let mut broken = para(3, 2, &boxed());
    broken.page_break_after_line = vec![0];
    pag.push_block(block(broken), 0.0, 0.0);
    let pages = pag.finish();
    assert_eq!(lines_on(&pages), [vec![2, 1], vec![2]]);
    assert_fits(&pages);
    let second = &pages[0].blocks[1];
    assert_eq!(second.origin().y, 6.0 + 2.0 * LINE);
    assert_eq!(edges(&pages[0].blocks, 0).len(), 3);
}

/// A group in balanced columns: one box that goes on over the column break.
#[test]
fn a_box_goes_on_over_balanced_columns() {
    let mut pag = paginator();
    pag.set_columns(2, 0.0);
    let col = pag.column_width();
    for i in 0..6 {
        let mut p = para(1, i, &ruled());
        p.size.width = col;
        pag.push_block(block(p), 0.0, 0.0);
    }
    pag.balance_current_section_columns();
    let pages = pag.finish();
    let blocks = &pages[0].blocks;
    let xs: Vec<f32> = blocks.iter().map(|b| b.origin().x).collect();
    let first = xs.iter().filter(|x| **x == xs[0]).count();
    assert!(
        (2..=4).contains(&first),
        "both columns hold members: {xs:?}"
    );
    /* Three sides each; the rule at the break stands in column 2. */
    assert_eq!(edges(blocks, 0).len(), 3 + first - 1);
    assert_eq!(edges(blocks, first).len(), 3 + (6 - first));
    for (i, b) in blocks.iter().enumerate() {
        let next_y = blocks
            .get(i + 1)
            .filter(|n| n.origin().x == b.origin().x)
            .map(|n| n.origin().y);
        if let Some(y) = next_y {
            assert!((b.origin().y + b.size().height - y).abs() < 1e-3);
        }
    }
}

/// The part of a box above a column break has no bottom line and no room for
/// one: what follows the columns starts right under its text.
#[test]
fn a_box_open_at_a_balanced_column_break_ends_with_its_text() {
    let mut pag = paginator();
    pag.set_columns(2, 0.0);
    let col = pag.column_width();
    for (id, lines) in [(1, 2), (2, 1), (3, 1)] {
        let mut p = para(lines, id, &boxed());
        p.size.width = col;
        pag.push_block(block(p), 0.0, 0.0);
    }
    pag.balance_current_section_columns();
    pag.push_block(block(bare(1, 4)), 0.0, 0.0);
    let pages = pag.finish();
    let spans: Vec<(f32, f32)> = pages[0]
        .blocks
        .iter()
        .map(|b| (b.origin().y, b.origin().y + b.size().height))
        .collect();
    let two = 6.0 + 2.0 * LINE;
    assert_eq!(
        spans,
        [(0.0, two), (0.0, LINE), (LINE, two), (two, two + LINE)]
    );
}

/// Issue #923 — a member with a follower fits a column without the bottom
/// line it never gets there: three lines under the top border are as high as
/// the two others above the bottom one.
#[test]
fn a_balanced_column_keeps_no_room_for_a_box_that_goes_on() {
    let mut pag = paginator();
    pag.set_columns(2, 0.0);
    let col = pag.column_width();
    for (id, lines) in [(1, 1), (2, 1), (3, 2)] {
        let mut p = para(lines, id, &boxed());
        p.size.width = col;
        pag.push_block(block(p), 0.0, 0.0);
    }
    pag.balance_current_section_columns();
    pag.push_block(block(bare(1, 4)), 0.0, 0.0);
    let pages = pag.finish();
    let blocks = &pages[0].blocks;
    let xs: Vec<f32> = blocks.iter().map(|b| b.origin().x).collect();
    assert_eq!(xs, [0.0, 0.0, col, 0.0]);
    let tops: Vec<f32> = blocks.iter().map(|b| b.origin().y).collect();
    assert_eq!(tops, [0.0, 6.0 + LINE, 0.0, 6.0 + 2.0 * LINE]);
}

/// The first block of a balanced section had continued the box of the
/// section above it (same column, same width): the balance closes that box
/// and the section starts below it.
#[test]
fn a_balanced_section_never_overlaps_the_box_above_it() {
    let mut pag = paginator();
    pag.set_columns(2, 0.0);
    let col = pag.column_width();
    let narrow = |id: u32| {
        let mut p = para(1, id, &ruled());
        p.size.width = col;
        block(p)
    };
    pag.push_block(narrow(1), 0.0, 0.0);
    /* A continuous break: what follows is a new two-column section. */
    pag.balance_current_section_columns();
    for id in 2..6 {
        pag.push_block(narrow(id), 0.0, 0.0);
    }
    pag.balance_current_section_columns();
    let pages = pag.finish();
    let blocks = &pages[0].blocks;
    let above = blocks[0].origin().y + blocks[0].size().height;
    assert_eq!(blocks[0].size().height, 32.0, "closed");
    for b in &blocks[1..] {
        assert!(b.origin().y >= above - 1e-3, "{} < {above}", b.origin().y);
    }
    assert_eq!(edges(blocks, 0).len(), 4);
    assert_eq!(
        edges(blocks, 1)[0].side,
        BorderSide::Top,
        "a box of its own"
    );
}

/// Issue #669's fallback: a block taller than the page's room defeats every
/// arrangement, so the flow's placement stands, its joined boxes included.
#[test]
fn a_balance_that_cannot_fit_leaves_the_joined_boxes_as_they_flowed() {
    let build = |balance: bool| {
        let mut pag = paginator().with_strict_watchdog(false);
        pag.set_columns(2, 0.0);
        let col = pag.column_width();
        let mut tall = bare(1, 90);
        tall.size = Size {
            width: col,
            height: 300.0,
        };
        tall.lines[0].height = 300.0;
        pag.push_block(block(tall), 0.0, 0.0);
        for id in 1..4 {
            let mut p = para(1, id, &ruled());
            p.size.width = col;
            pag.push_block(block(p), 0.0, 0.0);
        }
        if balance {
            pag.balance_current_section_columns();
        }
        pag.finish()
    };
    let (flowed, balanced) = (build(false), build(true));
    assert_eq!(format!("{flowed:?}"), format!("{balanced:?}"));
    let blocks = &balanced[0].blocks;
    assert_eq!(blocks.len(), 4);
    assert_eq!(edges(blocks, 1).len(), 6, "one box, two rules");
}

/* ------------------------------------------------------------------ */
/* Shading without borders (issue #822)                                */
/* ------------------------------------------------------------------ */

const YELLOW: [u8; 4] = [255, 255, 0, 255];
const GREEN: [u8; 4] = [0, 255, 0, 255];

fn shaded(id: u32, rgba: [u8; 4], inset: [f32; 2]) -> ParagraphBox {
    ParagraphBox {
        shading: fill(rgba, inset),
        ..bare(1, id)
    }
}

type Fills = Vec<([f32; 4], [u8; 4])>;

fn fills(blocks: &[LayoutBlock], clip: Option<(f32, f32)>) -> Fills {
    (0..blocks.len())
        .flat_map(|i| paragraph_decor(blocks, i, BorderUnits::PDF, clip).fills)
        .map(|(area, shade)| (area, shade.rgba))
        .collect()
}

#[test]
fn a_fill_runs_from_indent_to_indent() {
    let blocks = [block(shaded(1, YELLOW, [36.0, 20.0]))];
    assert_eq!(
        fills(&blocks, None),
        [([34.5, 0.0, WIDTH - 18.5, LINE], YELLOW)]
    );
    /* In a cell it ends at the cell's edge. */
    let blocks = [block(shaded(1, YELLOW, [0.0; 2]))];
    assert_eq!(
        fills(&blocks, Some((-1.0, WIDTH + 9.0))),
        [([-1.0, 0.0, WIDTH + 1.5, LINE], YELLOW)]
    );
    /* A hanging first line starts the fill, a first-line indent does not
    move it; right-to-left the start is on the right. */
    let ltr = ShapingDirection::Ltr;
    assert_eq!(text_inset(ltr, [36.0, 9.0, 0.0, 36.0]), [0.0, 9.0]);
    assert_eq!(text_inset(ltr, [36.0, 9.0, 18.0, 0.0]), [36.0, 9.0]);
    let rtl = ShapingDirection::Rtl;
    assert_eq!(text_inset(rtl, [36.0, 9.0, 0.0, 0.0]), [9.0, 36.0]);
}

/// The spacing between two shaded paragraphs belongs to the upper one when
/// their indents are the same; else it stays bare.
#[test]
fn the_upper_paragraph_fills_the_gap_between_equal_indents() {
    let two = |inset: [f32; 2]| {
        let blocks = stack(
            vec![shaded(1, YELLOW, [36.0; 2]), shaded(2, GREEN, inset)],
            10.0,
        );
        fills(&blocks, None)
            .into_iter()
            .map(|(r, c)| (r[1], r[3], c))
            .collect::<Vec<_>>()
    };
    assert_eq!(
        two([36.0; 2]),
        [(0.0, 30.0, YELLOW), (30.0, 50.0, GREEN)],
        "filled in the upper colour"
    );
    assert_eq!(two([0.0, 36.0]), [(0.0, 20.0, YELLOW), (30.0, 50.0, GREEN)]);
    /* A plain or a bordered paragraph in between, or below. */
    let blocks = stack(vec![shaded(1, YELLOW, [0.0; 2]), bare(1, 2)], 10.0);
    assert_eq!(fills(&blocks, None)[0].0[3], 20.0);
    let mut boxed_below = para(1, 2, &boxed());
    boxed_below.shading = fill(GREEN, [0.0; 2]);
    let blocks = stack(vec![shaded(1, YELLOW, [0.0; 2]), boxed_below], 10.0);
    assert_eq!(fills(&blocks, None)[0].0[3], 20.0);
    /* Hidden paragraphs in between are not there (issue #857). */
    let hidden = || block(ParagraphBox::collapsed(WIDTH, ShapingDirection::Ltr));
    let mut blocks = stack(
        vec![shaded(1, YELLOW, [0.0; 2]), shaded(2, GREEN, [0.0; 2])],
        10.0,
    );
    blocks.splice(1..1, [hidden(), hidden()]);
    assert_eq!(
        fills(&blocks, None)
            .iter()
            .map(|(r, c)| (r[1], r[3], *c))
            .collect::<Vec<_>>(),
        [(0.0, 30.0, YELLOW), (30.0, 50.0, GREEN)]
    );
    /* At a column break nothing lies under it. */
    let mut blocks = stack(
        vec![shaded(1, YELLOW, [0.0; 2]), shaded(2, GREEN, [0.0; 2])],
        10.0,
    );
    blocks[0].set_origin(Point { x: 0.0, y: 100.0 });
    blocks[1].set_origin(Point { x: 500.0, y: 0.0 });
    assert_eq!(fills(&blocks, None)[0].0[3], 120.0);
}

/* ------------------------------------------------------------------ */
/* Beside a float (issue #823)                                         */
/* ------------------------------------------------------------------ */

/// Three lines, the first two shortened to `x0..x1` by a float.
fn beside_a_float(id: u32, x0: f32, x1: f32) -> ParagraphBox {
    let mut p = bare(3, id);
    for l in &mut p.lines[..2] {
        l.origin.x = x0;
        l.segments = vec![crate::boxes::LineSegment { x0, x1 }];
    }
    p
}

/// Word's own page: the top line starts at the wrapped text, no line runs
/// down between the float and the text, the left line comes back at the top
/// of the first full-width line; the right line is whole.
#[test]
fn a_box_beside_a_float_follows_the_wrapped_lines() {
    let mut p = beside_a_float(1, 100.0, WIDTH);
    p.set_borders(ParagraphBorders::new(&boxed(), [0.0; 2], 1.0));
    p.shading = fill(YELLOW, [0.0; 2]);
    let blocks = [block(p)];
    let e = edges(&blocks, 0);
    let got: Vec<[f32; 4]> = e.iter().flat_map(rects).collect();
    assert_eq!(got.len(), 4, "{got:?}");
    let full = 6.0 + 2.0 * LINE;
    assert!(near(&got[0], [98.5, 0.0, 408.0, 2.0]), "top {got:?}");
    assert!(near(&got[1], [-8.0, full, -6.0, 72.0]), "left {got:?}");
    assert!(near(&got[2], [406.0, 0.0, 408.0, 72.0]), "right {got:?}");
    assert!(near(&got[3], [-8.0, 70.0, 408.0, 72.0]), "bottom {got:?}");
    let f = fills(&blocks, None);
    assert_eq!(f.len(), 2);
    assert!(near(&f[0].0, [98.5, 1.0, 407.0, full]), "{f:?}");
    assert!(near(&f[1].0, [-7.0, full, 407.0, 71.0]), "{f:?}");

    /* On the right, with shading alone. */
    let mut p = beside_a_float(1, 0.0, 300.0);
    p.shading = fill(YELLOW, [0.0; 2]);
    let f = fills(&[block(p)], None);
    assert!(near(&f[0].0, [-1.5, 0.0, 301.5, 2.0 * LINE]), "{f:?}");
    assert!(
        near(&f[1].0, [-1.5, 2.0 * LINE, WIDTH + 1.5, 60.0]),
        "{f:?}"
    );

    /* The paragraph's own indents are no float: with one on the right, a
    hanging and a first-line indent keep the left line whole. */
    for (indents, first, later) in [
        ([36.0, 0.0, 0.0, 36.0], 0.0, 36.0),
        ([0.0, 0.0, 24.0, 0.0], 24.0, 0.0),
    ] {
        let mut p = bare(3, 1);
        for (i, l) in p.lines[..2].iter_mut().enumerate() {
            let x0 = if i == 0 { first } else { later };
            l.segments = vec![crate::boxes::LineSegment { x0, x1: 300.0 }];
        }
        let ltr = ShapingDirection::Ltr;
        p.set_borders(ParagraphBorders::around_indents(
            &boxed(),
            ltr,
            indents,
            1.0,
        ));
        p.shading = Some(ParagraphFill::around_indents(YELLOW, ltr, indents, 1.0));
        let e = edges(&[block(p.clone())], 0);
        let left = e.iter().find(|e| e.side == BorderSide::Left).expect("left");
        assert_eq!((left.line[1], left.line[3]), (1.0, 71.0), "{indents:?}");
        p.set_borders(None);
        let f = fills(&[block(p)], None);
        assert_eq!(f.len(), 2, "{f:?}");
        assert_eq!((f[0].0[0], f[1].0[0]), (-1.5, -1.5), "{indents:?}");
        assert_eq!((f[0].0[2], f[1].0[2]), (301.5, WIDTH + 1.5));
    }

    /* A float the text runs around on both sides leaves the box whole. */
    let mut p = bare(1, 1);
    p.lines[0].segments = [(0.0, 100.0), (250.0, WIDTH)]
        .map(|(x0, x1)| crate::boxes::LineSegment { x0, x1 })
        .to_vec();
    p.set_borders(ParagraphBorders::new(&boxed(), [0.0; 2], 1.0));
    assert_eq!(
        edges(&[block(p)], 0),
        edges(&[block(para(1, 1, &boxed()))], 0)
    );
}

/* ------------------------------------------------------------------ */
/* The lines of bar tab stops (issue #880)                              */

fn bars(blocks: &[LayoutBlock], i: usize, clip: Option<(f32, f32)>) -> Vec<[f32; 4]> {
    let decor = paragraph_decor(blocks, i, BorderUnits::PDF, clip);
    decor.bars.iter().flat_map(rects).collect()
}

/// `lines` lines at `(x, y)` with a bar at 100 and the spacing `(before,
/// after)`.
fn barred(lines: usize, id: u32, (x, y): (f32, f32), (before, after): (f32, f32)) -> LayoutBlock {
    let mut p = bare(lines, id);
    p.bars = vec![100.0];
    p.flow.space_before = before;
    p.flow.space_after = after;
    p.origin = Point { x, y };
    block(p)
}

/// The line covers the paragraph and its own spacing, so two paragraphs with
/// the same bar show one: whichever of them asks for the larger gap covers
/// it.
#[test]
fn a_bar_covers_the_paragraph_and_its_own_spacing() {
    let blocks = [
        barred(2, 0, (0.0, 10.0), (10.0, 6.0)),
        barred(1, 1, (0.0, 58.0), (8.0, 0.0)),
    ];
    assert_eq!(bars(&blocks, 0, None), [[100.0, 0.0, 100.5, 56.0]]);
    assert_eq!(bars(&blocks, 1, None), [[100.0, 50.0, 100.5, 78.0]]);
}

/// A paragraph that opens a column or a page does so without its
/// space-before: the line starts with it, not in what is above.
#[test]
fn a_bar_at_the_top_of_a_column_does_not_reach_up() {
    let narrow = |mut b: LayoutBlock| {
        if let LayoutBlock::Paragraph(p) = &mut b {
            p.size.width = 190.0;
        }
        b
    };
    let blocks = [
        barred(1, 0, (0.0, 0.0), (10.0, 0.0)),
        narrow(barred(3, 1, (0.0, 20.0), (0.0, 0.0))),
        narrow(barred(3, 2, (210.0, 20.0), (10.0, 0.0))),
    ];
    assert_eq!(bars(&blocks, 0, None), [[100.0, 0.0, 100.5, 20.0]]);
    assert_eq!(bars(&blocks, 2, None), [[310.0, 20.0, 310.5, 80.0]]);
}

/// Mirrored in a right-to-left paragraph; not drawn past the cell's edge.
#[test]
fn a_bar_is_measured_from_the_leading_side_and_stays_in_its_cell() {
    let mut rtl = [barred(1, 0, (0.0, 0.0), (0.0, 0.0))];
    if let LayoutBlock::Paragraph(p) = &mut rtl[0] {
        p.direction = ShapingDirection::Rtl;
    }
    let x = WIDTH - 100.0;
    assert_eq!(bars(&rtl, 0, None), [[x - 0.5, 0.0, x, 20.0]]);

    let ltr = [barred(1, 0, (0.0, 0.0), (0.0, 0.0))];
    assert_eq!(bars(&ltr, 0, Some((-5.0, 100.5))).len(), 1);
    assert_eq!(bars(&ltr, 0, Some((-5.0, 100.2))).len(), 0);
}

/// Every member of a run of identically bordered paragraphs draws its own
/// bar, the border room included; both halves of a cut paragraph do.
#[test]
fn a_bar_is_drawn_by_every_member_of_a_border_group_and_by_both_halves() {
    let with_bar = |id: u32| {
        let mut p = para(1, id, &boxed());
        p.bars = vec![100.0];
        p
    };
    let blocks = stack(vec![with_bar(0), with_bar(1)], 0.0);
    assert!(
        edges(&blocks, 1).is_empty(),
        "the first one painted the box"
    );
    let (upper, lower) = (bars(&blocks, 0, None), bars(&blocks, 1, None));
    assert_eq!(upper, [[100.0, 0.0, 100.5, 26.0]]);
    assert_eq!(lower, [[100.0, 26.0, 100.5, 52.0]]);

    let mut whole = bare(3, 0);
    whole.bars = vec![100.0];
    let (head, tail) = split_paragraph_at_line(&whole, LINE);
    assert_eq!(head.expect("a head").bars, [100.0]);
    assert_eq!(tail.expect("a tail").bars, [100.0]);
}
