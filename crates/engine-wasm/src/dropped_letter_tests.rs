//! Issues #983 / #1192 - a dropped letter and what stands behind its text: the
//! next lines run beside it, a table begins below it, and it never hangs into
//! the margin at the foot of a page.

use super::*;
use format_docx::test_fixtures::{SHAPES_DOCUMENT_XML, docx_of};
use layout::ParagraphBox;

fn block_on<F: std::future::Future>(fut: F) -> F::Output {
    use std::task::{Context, Poll, Waker};
    let mut cx = Context::from_waker(Waker::noop());
    match Box::pin(fut).as_mut().poll(&mut cx) {
        Poll::Ready(v) => v,
        Poll::Pending => panic!("Engine::apply suspended in a native test"),
    }
}

/// Single lines of 13.8 pt, no room between paragraphs.
fn text(props: &str, text: &str) -> String {
    format!(
        "<w:p><w:pPr>{props}<w:spacing w:before=\"0\" w:after=\"0\" w:line=\"240\" \
         w:lineRule=\"auto\"/></w:pPr><w:r><w:t xml:space=\"preserve\">{text}</w:t></w:r></w:p>"
    )
}

/// The letter `O`, `lines` lines high (13.8 pt each), as Word writes it.
fn letter(kind: &str, lines: u32, rtl: bool) -> String {
    let (exact, size) = (lines * 276, lines * 25);
    let bidi = if rtl { "<w:bidi/>" } else { "" };
    format!(
        "<w:p><w:pPr><w:keepNext/><w:framePr w:dropCap=\"{kind}\" w:lines=\"{lines}\" \
         w:wrap=\"around\" w:vAnchor=\"text\" w:hAnchor=\"text\" w:hSpace=\"72\"/>{bidi}\
         <w:spacing w:after=\"0\" w:line=\"{exact}\" w:lineRule=\"exact\"/>\
         <w:textAlignment w:val=\"baseline\"/></w:pPr><w:r><w:rPr><w:sz w:val=\"{size}\"/>\
         </w:rPr><w:t>O</w:t></w:r></w:p>"
    )
}

/// Pages of 400 pt with margins of 50 pt; `sect` is put into their section.
fn open(body: &str, sect: &str) -> Engine {
    let (head, _) = SHAPES_DOCUMENT_XML.split_once("<w:body>").expect("a body");
    let xml = format!(
        "{head}<w:body>{body}<w:sectPr><w:pgSz w:w=\"8000\" w:h=\"8000\"/><w:pgMar w:top=\"1000\" \
         w:right=\"1000\" w:bottom=\"1000\" w:left=\"1000\" w:header=\"400\" w:footer=\"400\" \
         w:gutter=\"0\"/>{sect}</w:sectPr></w:body></w:document>"
    );
    let doc = format_docx::read_docx(&docx_of(&xml, &[], &[])).expect("read");
    let mut e = tests::test_engine_with_doc(doc.document);
    let cfg = e.layout_cfg.as_mut().expect("a config");
    (cfg.scale, cfg.base_scale) = (1.0, 1.0);
    e
}

fn pages_of(e: &Engine) -> Vec<PageBox> {
    let (pages, _, _, info) = e.build_pages(1.0, false, None).expect("layout");
    assert_eq!(info.degradations, [], "nothing is given up");
    pages
}

fn paragraphs(page: &PageBox) -> Vec<&ParagraphBox> {
    let blocks = page.blocks.iter();
    blocks.filter_map(LayoutBlock::as_paragraph).collect()
}

/// `[x0, y0, x1, y1]` of a letter in the text area: what it takes of the width.
fn taken(p: &ParagraphBox) -> [f32; 4] {
    let line = p.dropped_letter().expect("a letter");
    let (x, y) = (p.origin.x, p.origin.y + line.origin.y);
    let reach = line.segments[0];
    [x + reach.x0, y, x + reach.x1, y + line.height]
}

/// `(top, left, right)` of the ink of every line, in the text area.
fn lines_of(p: &ParagraphBox) -> Vec<(f32, f32, f32)> {
    let of = |l: &layout::LineBox| {
        let width = l.runs.iter().flat_map(|r| &r.glyphs).map(|g| g.x_advance);
        let (x, y) = (p.origin.x + l.origin.x, p.origin.y + l.origin.y);
        (y, x, x + width.sum::<f32>())
    };
    p.lines.iter().map(of).collect()
}

const LONG: &str = "The lines behind a short text run beside the letter as those of the text do, \
and the first one below it goes back to the whole width of the column, which is what a reader \
expects of a letter that is three lines high, whatever the paragraph is that a line belongs to.";

/// One line of text beside a letter of three: the two lines that follow, of
/// one paragraph or of two, run beside it too.
#[test]
fn the_next_lines_run_beside_the_letter() {
    for rtl in [false, true] {
        let props = if rtl { "<w:bidi/>" } else { "" };
        let short = text(props, "One line");
        let opened = format!("{}{short}", letter("drop", 3, rtl));
        let many = format!("{opened}{short}{short}{short}{short}");
        for body in [format!("{opened}{}", text(props, LONG)), many] {
            let e = open(&body, "");
            let pages = pages_of(&e);
            let all = paragraphs(&pages[0]);
            let [x0, top, x1, bottom] = taken(all[0]);
            let flow: Vec<_> = all[1..].iter().flat_map(|p| lines_of(p)).collect();
            assert_eq!(top, flow[0].0);
            /* No room between the text and what follows. */
            assert_eq!(all[2].origin.y, all[1].origin.y + all[1].size.height);
            assert!(flow.len() > 4, "{} lines", flow.len());
            for (i, (y, left, right)) in flow.iter().enumerate() {
                let beside = *y < bottom - 1.0;
                assert_eq!(beside, i < 3, "line {i}");
                let clear = if rtl {
                    *right < x0 + 4.0
                } else {
                    *left > x1 - 0.1
                };
                assert_eq!(clear, beside, "line {i}: {left} .. {right}, {x0} .. {x1}");
            }
        }
    }
}

/// In the margin a letter is in nobody's way.
#[test]
fn a_letter_in_the_margin_moves_no_line() {
    let short = text("", "One line");
    let body = format!("{}{short}{}", letter("margin", 3, false), text("", LONG));
    let pages = pages_of(&open(&body, ""));
    let all = paragraphs(&pages[0]);
    assert!(
        all.iter()
            .skip(1)
            .flat_map(|p| lines_of(p))
            .all(|l| l.1 < 0.1)
    );
    assert!(pages[0].decor.letters.is_empty());
}

/// A table and another letter do not run beside a letter: they begin below it.
#[test]
fn what_cannot_run_beside_the_letter_begins_below_it() {
    let short = text("", "One line");
    let opened = format!("{}{short}", letter("drop", 3, false));
    let table = "<w:tbl><w:tblPr/><w:tblGrid><w:gridCol w:w=\"4000\"/></w:tblGrid><w:tr><w:tc>\
        <w:p><w:r><w:t>cell</w:t></w:r></w:p></w:tc></w:tr></w:tbl>";
    /* Right behind the text, and behind one more line beside the letter. */
    for between in ["", short.as_str()] {
        for next in [table, opened.as_str()] {
            let pages = pages_of(&open(&format!("{opened}{between}{next}{short}"), ""));
            let blocks = &pages[0].blocks;
            let [_, _, _, bottom] = taken(blocks[0].as_paragraph().expect("a letter"));
            let at = 2 + usize::from(!between.is_empty());
            let below = blocks[at].origin().y - bottom;
            assert!((0.0..0.1).contains(&below), "{below} below the letter");
        }
    }
}

/// Measured in Word: with room for its lines the letter stays at the foot of
/// the page, else it begins the next one with its whole text.
#[test]
fn a_letter_stands_whole_on_its_page() {
    let filler = text("", "filler");
    let fits = {
        let pages = pages_of(&open(&filler.repeat(60), ""));
        paragraphs(&pages[0]).len()
    };
    let columns = "<w:cols w:num=\"2\" w:space=\"200\"/>";
    for (lines, sect) in [(3, ""), (5, ""), (3, columns)] {
        for room in 1..=6 {
            let body = format!(
                "{}{}{}",
                filler.repeat(fits - room),
                letter("drop", lines, false),
                text("", &LONG.repeat(2))
            );
            let pages = pages_of(&open(&body, sect));
            let all = paragraphs(&pages[0]);
            let at = all.iter().position(|p| p.dropped_letter().is_some());
            let stays = room >= lines as usize;
            let same_page = at.is_some_and(|i| all[i].origin.x == 0.0);
            assert_eq!(same_page, stays, "{lines} lines, room for {room}");
            /* What stays has its text beside it; what goes takes it along. */
            if stays {
                assert!(all[at.expect("a letter") + 1].lines.len() >= 2);
            } else if sect.is_empty() {
                assert_eq!(all.len(), fits - room, "none of the text stays");
            }
            for page in &pages {
                let foot = page.size.height - page.margins.top - page.margins.bottom;
                let letters = paragraphs(page)
                    .into_iter()
                    .filter(|p| p.dropped_letter().is_some());
                for p in letters {
                    assert!(taken(p)[3] <= foot + 0.1, "{lines} lines, room for {room}");
                }
            }
        }
    }
}

/// A click and the arrow keys reach every line beside the letter, whose
/// paragraph it is does not matter.
#[test]
fn a_paragraph_without_room_beside_the_letter_moves_on() {
    let filler = text("", "filler");
    let fits = paragraphs(&pages_of(&open(&filler.repeat(60), ""))[0]).len();
    let opened = letter("drop", 3, false) + &text("", "One line");
    let columns = "<w:cols w:num=\"2\" w:space=\"200\"/>";
    for sect in ["", columns] {
        /* So many words are two lines, and three beside the letter. */
        let lines = |body: String| {
            let pages = pages_of(&open(&body, sect));
            let last = paragraphs(&pages[0]).last().expect("it").lines.len();
            last
        };
        let words = |n: usize| text("<w:keepLines/>", &"word ".repeat(n));
        let n = (5..60).find(|&n| lines(words(n)) == 2 && lines(opened.clone() + &words(n)) == 3);
        let next = words(n.expect("such a text"));
        let body = filler.repeat(fits - 3) + &opened + &next + &filler;
        let pages = pages_of(&open(&body, sect));
        let all: Vec<_> = pages.iter().flat_map(paragraphs).collect();
        let (moved, behind) = (all[fits - 1], all[fits]);
        assert_eq!(moved.lines.len(), 2, "cut by nothing");
        assert_eq!(moved.origin.y, 0.0);
        assert!(moved.lines.iter().all(|l| l.origin.x == 0.0));
        assert_eq!(behind.origin.y, moved.size.height);
        let own_page = pages[0].blocks.len() == fits - 1;
        assert_eq!(own_page, sect.is_empty(), "the next page, the next column");
        assert_eq!(moved.origin.x > 0.0, !sect.is_empty());
    }
}

#[test]
fn a_line_of_the_next_paragraph_beside_the_letter_is_clicked() {
    for rtl in [false, true] {
        let props = if rtl { "<w:bidi/>" } else { "" };
        let short = text(props, "One line");
        let body = format!("{}{short}{}", letter("drop", 3, rtl), text(props, LONG));
        let mut e = open(&body, "");
        let pages = pages_of(&e);
        let all = paragraphs(&pages[0]);
        let click = |e: &mut Engine, x: f32, y: f32| {
            let at = BridgePoint {
                x: x + pages[0].margins.left,
                y: y + pages[0].margins.top,
            };
            let evt = block_on(e.apply(Command::PlaceCaretAtPoint { page: 0, at }));
            assert!(!matches!(evt, Event::Error { .. }), "{evt:?}");
            e.selection.as_ref().expect("a caret").caret.clone()
        };
        let next = lines_of(all[2]);
        for (i, (y, left, right)) in next.iter().take(3).enumerate() {
            let at = click(&mut e, (left + right) / 2.0, y + 5.0);
            assert_eq!(at.path, bpos_top(2, 0).path, "line {i}");
        }
        /* The letter is reached beside the first of them, not beside the
        first line below it. */
        let [x0, _, x1, _] = taken(all[0]);
        let on_letter = (x0 + x1) / 2.0;
        assert_eq!(
            click(&mut e, on_letter, next[0].0 + 5.0).path,
            bpos_top(0, 0).path
        );
        assert_eq!(
            click(&mut e, on_letter, next[2].0 + 5.0).path,
            bpos_top(2, 0).path
        );
    }
}

/// A random document comes to rest with its letters as it does without them:
/// one that does not is laid out in full after every key.
#[test]
fn letters_bring_no_unrest_into_a_document() {
    use crate::varied_documents::{Rng, With, varied_document};
    let seeds = std::env::var("SEEDS").ok().and_then(|n| n.parse().ok());
    let mut unrest = Vec::new();
    for seed in 0..seeds.unwrap_or(8_u64) {
        let doc = varied_document(&mut Rng::new(seed), 30, With::EVERYTHING);
        let is_letter = |b: &engine::Block| {
            let p = b.as_paragraph();
            p.is_some_and(|p| engine::page_decor::drop_cap_from_bag(&p.props.grab_bag).is_some())
        };
        let mut without = doc.clone();
        without.blocks = doc
            .blocks
            .iter()
            .filter(|b| !is_letter(b))
            .cloned()
            .collect();
        let letters = doc.blocks.len() - without.blocks.len();
        let rests = |doc| {
            let e = tests::test_engine_with_doc(doc);
            let (_, _, _, info) = e.build_pages(2.0, false, None).expect("layout");
            let swings = LayoutDegradeReason::WrapOscillation;
            info.degradations.iter().all(|n| n.reason != swings)
        };
        let (with, bare) = (rests(doc), rests(without));
        println!("{seed}: {letters} letters, rests with them {with}, without {bare}");
        if bare && !with {
            unrest.push(seed);
        }
    }
    assert!(unrest.is_empty(), "{unrest:?}");
}
