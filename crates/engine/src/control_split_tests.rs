//! Issue #273 — Enter in a content control of the line, and the way back.

use super::*;
use crate::content_control::PlacedControl;
use crate::{Block, BlockPath, LogicalPos};

const CLOSE: &str = "</w:sdtContent></w:sdt>";

fn head(inner: &str) -> String {
    format!("<w:sdt><w:sdtPr>{inner}</w:sdtPr><w:sdtContent>")
}

fn rich(id: i32) -> String {
    head(&format!("<w:alias w:val=\"A{id}\"/><w:id w:val=\"{id}\"/>"))
}

/// A paragraph whose text is `line` without its brackets; each pair of them is
/// one of `controls`, in order.
fn para(line: &str, controls: &[String]) -> Paragraph {
    let (mut text, mut markers, mut open) = (String::new(), Vec::new(), Vec::new());
    let mut next = controls.iter().zip(100u32..);
    for ch in line.chars() {
        let at = text.len() as u32;
        match ch {
            '[' => {
                let (xml, id) = next.next().expect("a control for every bracket");
                open.push(id);
                markers.push(SourceMarker {
                    at,
                    xml: xml.clone().into_bytes(),
                    role: MarkerRole::Open {
                        id,
                        close_xml: CLOSE.into(),
                    },
                    ..SourceMarker::default()
                });
            }
            ']' => markers.push(SourceMarker {
                at,
                xml: CLOSE.into(),
                role: MarkerRole::Close {
                    id: open.pop().expect("an open one"),
                },
                ..SourceMarker::default()
            }),
            _ => text.push(ch),
        }
    }
    Paragraph {
        source_markup: Some(Box::new(SourceMarkup {
            text_len: text.len() as u32,
            markers,
            ..SourceMarkup::default()
        })),
        text,
        ..Paragraph::default()
    }
}

fn doc(paragraphs: impl IntoIterator<Item = Paragraph>) -> DocumentTree {
    let mut d = DocumentTree::from_text("");
    d.blocks = paragraphs.into_iter().map(Block::Paragraph).collect();
    d
}

fn at(block: u32, offset: u32) -> LogicalPos {
    LogicalPos::new(BlockPath::top(block), offset)
}

/// Every paragraph with its controls in brackets, one that stands around
/// paragraphs in braces.
fn shown(d: &DocumentTree) -> Vec<String> {
    let mut lines: Vec<String> = d
        .blocks
        .iter()
        .map(|b| b.as_paragraph().expect("a paragraph").text.clone())
        .collect();
    /* Behind each other at one place: what ends, what is empty, what begins. */
    let mut signs: Vec<(LogicalPos, u8, &str)> = Vec::new();
    for c in d.content_controls() {
        let (from, to, empty) = match c.is_run_level() {
            true => ("[", "]", "[]"),
            false => ("{", "}", "{}"),
        };
        if c.start == c.end {
            signs.push((c.start.clone(), 1, empty));
        } else {
            signs.push((c.end.clone(), 0, to));
            signs.push((c.start.clone(), 2, from));
        }
    }
    signs.sort_by_key(|(p, turn, _)| std::cmp::Reverse((p.offset, *turn)));
    for (p, _, sign) in signs {
        let line = &mut lines[p.path.last_block_index().unwrap_or(0) as usize];
        line.insert_str(p.offset as usize, sign);
    }
    lines
}

fn ids(d: &DocumentTree) -> Vec<i64> {
    let controls = d.content_controls().into_iter();
    controls.map(|c| c.control.id.expect("an id")).collect()
}

fn xml(d: &DocumentTree, c: &PlacedControl) -> String {
    let mut out = String::new();
    let _ = d.with_control_bytes(c, |x| {
        assert!(x.starts_with(b"<w:sdt>"));
        None
    });
    let mut found = Vec::new();
    cc::walk(
        d.blocks.iter(),
        cc::Reach::default(),
        &mut Vec::new(),
        &mut found,
    );
    for f in found {
        if f.site == c.site {
            out = String::from_utf8_lossy(f.xml).into_owned();
        }
    }
    out
}

/// The two paragraphs from `block` on are one again, as Backspace at the start
/// of the second one makes them.
fn joined(d: &DocumentTree, block: u32) -> DocumentTree {
    let len = d
        .paragraph_at_path(&BlockPath::top(block))
        .unwrap()
        .text
        .len();
    d.delete_range(at(block, len as u32), at(block + 1, 0))
}

/// The markup of the first paragraph, but for the numbers that only pair the
/// ends of a control.
fn markup(d: &DocumentTree) -> (Vec<(u32, String, bool)>, bool) {
    let p = d.blocks[0].as_paragraph().expect("a paragraph");
    let markers = p.source_markup.as_deref().map_or(&[][..], |m| &m.markers);
    let markers = markers.iter().map(|m| {
        let opens = matches!(m.role, MarkerRole::Open { .. });
        (m.at, String::from_utf8_lossy(&m.xml).into_owned(), opens)
    });
    (markers.collect(), p.body_xml.is_none())
}

#[test]
fn a_control_that_is_the_whole_paragraph_takes_the_new_one_in() {
    for (line, cut, want) in [
        ("[one two]", 4, ["{one ", "two}"]),
        ("[one two]", 7, ["{one two", "}"]),
        ("[]", 0, ["{", "}"]),
        ("[[one two]]", 3, ["{{one", " two}}"]),
    ] {
        let before = doc([para(line, &[rich(5), rich(6)])]);
        let after = before.split_paragraph(at(0, cut));
        assert_eq!(shown(&after), want, "{line} at {cut}");
        assert_eq!(ids(&after), ids(&before), "no control is new");
        let back = joined(&after, 0);
        assert_eq!(markup(&back), markup(&before), "{line} at {cut}, and back");
    }
}

#[test]
fn it_holds_every_paragraph_that_is_typed_in_it() {
    let before = doc([para("[one two]", &[rich(5)]), para("next", &[])]);
    let mut d = before.split_paragraph(at(0, 3));
    d = d.split_paragraph(at(1, 2));
    d = d.split_paragraph(at(2, 2));
    assert_eq!(shown(&d), ["{one", " t", "wo", "}", "next"]);
    let gone = d.delete_range(at(0, 2), at(3, 0));
    assert_eq!(shown(&gone), ["[on]", "next"], "in the line again");
}

#[test]
fn enter_in_front_of_a_control_moves_it_down() {
    let line = "ab[cd]ef";
    let d = doc([para(line, &[rich(5)])]);
    assert_eq!(shown(&d.split_paragraph(at(0, 2))), ["ab", "[cd]ef"]);
    assert_eq!(shown(&d.split_paragraph(at(0, 4))), ["ab[cd]", "ef"]);
    assert_eq!(shown(&d.split_paragraph(at(0, 1))), ["a", "b[cd]ef"]);
    let whole = doc([para("[ab]", &[rich(5)])]);
    assert_eq!(shown(&whole.split_paragraph(at(0, 0))), ["", "[ab]"]);
    /* An empty one goes with the caret, which is in it. */
    let empty = doc([para("ab[]cd", &[rich(5)])]);
    assert_eq!(shown(&empty.split_paragraph(at(0, 2))), ["ab", "[]cd"]);
    for (d, cut) in [(&d, 2), (&d, 4), (&whole, 0), (&empty, 2)] {
        let back = joined(&d.split_paragraph(at(0, cut)), 0);
        assert_eq!(markup(&back), markup(d));
    }
}

#[test]
fn a_control_with_text_beside_it_becomes_two() {
    let bound = head(
        "<w:rPr><w:b/></w:rPr><w:alias w:val=\"A5\"/><w:tag w:val=\"t\"/><w:id w:val=\"5\"/>\
         <w:dataBinding w:xpath=\"/a\" w:storeItemID=\"{1}\"/><w15:color w:val=\"FF0000\"/>\
         <w15:dataBinding w:xpath=\"/a\"/>",
    );
    let before = doc([
        para("ab[cdef]gh", std::slice::from_ref(&bound)),
        para("[x]", &[rich(6)]),
    ]);
    let after = before.split_paragraph(at(0, 4));
    assert_eq!(shown(&after), ["ab[cd]", "[ef]gh", "[x]"]);
    let controls = after.content_controls();
    assert_eq!(
        xml(&after, &controls[0]),
        bound,
        "the first one is as it was"
    );
    let id = controls[1].control.id.expect("an id of its own");
    assert!(id > 0 && ![5, 6].contains(&id), "{id}");
    assert_eq!(
        xml(&after, &controls[1]),
        head(&format!(
            "<w:rPr><w:b/></w:rPr><w:alias w:val=\"A5\"/><w:tag w:val=\"t\"/>\
             <w:id w:val=\"{id}\"/><w15:color w:val=\"FF0000\"/>"
        )),
        "the second one fills itself"
    );
    assert_eq!(
        ids(&after),
        ids(&before.split_paragraph(at(0, 4))),
        "a replay gives the same ids"
    );
    assert_eq!(markup(&joined(&after, 0)), markup(&before));
}

#[test]
fn the_pieces_of_one_control_are_one_wherever_they_meet() {
    let before = doc([para("a[bcdefg]h", &[rich(5)])]);
    let three = before.split_paragraph(at(0, 3)).split_paragraph(at(1, 2));
    assert_eq!(shown(&three), ["a[bc]", "[de]", "[fg]h"]);
    let mut all = ids(&three);
    all.dedup();
    assert_eq!(all.len(), 3, "{all:?}");
    /* The middle one goes, and the others meet. */
    let met = three.delete_range(at(0, 3), at(2, 0));
    assert_eq!(shown(&met), ["a[bcfg]h"]);
    assert_eq!(ids(&met), [5]);
    let two = joined(&joined(&three, 0), 0);
    assert_eq!(markup(&two), markup(&before));
    /* Another control does not become one with them. */
    let other = doc([para("a[bc]", &[rich(5)]), para("[de]f", &[rich(6)])]);
    assert_eq!(shown(&joined(&other, 0)), ["a[bc][de]f"]);
    let same = doc([para("[bc]", &[rich(5)]), para("[de]", &[rich(5)])]);
    assert_eq!(shown(&joined(&same, 0)), ["[bc][de]"]);
}

#[test]
fn controls_in_controls_are_cut_together() {
    let two = [rich(5), rich(6)];
    let before = doc([para("a[b[cd]e]f", &two)]);
    let after = before.split_paragraph(at(0, 3));
    assert_eq!(shown(&after), ["a[b[c]]", "[[d]e]f"]);
    let mut all = ids(&after);
    all.sort_unstable();
    all.dedup();
    assert_eq!(all.len(), 4);
    assert_eq!(markup(&joined(&after, 0)), markup(&before));
    /* The outer one takes the paragraph in, the inner one is cut. */
    let before = doc([para("[a[bc]d]", &two)]);
    let after = before.split_paragraph(at(0, 2));
    assert_eq!(shown(&after), ["{a[b]", "[c]d}"]);
    assert_eq!(markup(&joined(&after, 0)), markup(&before));
    /* One that holds no paragraphs is not around any. */
    let text = head("<w:id w:val=\"5\"/><w:text/>");
    let d = doc([para("[[bc]]", &[text, rich(6)])]);
    assert_eq!(shown(&d.split_paragraph(at(0, 1))), ["[[b]]", "[[c]]"]);
}

#[test]
fn a_temporary_control_goes_with_the_first_enter() {
    let temporary = head("<w:id w:val=\"5\"/><w:temporary/>");
    for (line, cut, want) in [
        ("[abcd]", 2, ["ab", "cd"]),
        ("[abcd]", 4, ["abcd", ""]),
        ("a[bc]d", 2, ["ab", "cd"]),
        ("a[bc]d", 3, ["a[bc]", "d"]),
    ] {
        let d = doc([para(line, std::slice::from_ref(&temporary))]);
        assert_eq!(shown(&d.split_paragraph(at(0, cut))), want, "{line}");
    }
}

/// Markup nobody sees beside the control keeps its place, so the control is
/// cut like one with text beside it.
#[test]
fn a_bookmark_beside_the_control_keeps_its_place() {
    let mut p = para("[abcd]", &[rich(5)]);
    let markers = &mut p.source_markup.as_deref_mut().unwrap().markers;
    let mark = |at: u32, xml: &str| SourceMarker::verbatim(at, xml.into());
    markers.insert(0, mark(0, "<w:bookmarkStart w:id=\"1\" w:name=\"b\"/>"));
    markers.insert(2, mark(0, "<w:proofErr w:type=\"spellStart\"/>"));
    markers.push(mark(4, "<w:bookmarkEnd w:id=\"1\"/>"));
    let before = doc([p]);
    for (cut, want) in [
        (0, ["", "[abcd]"]),
        (2, ["[ab]", "[cd]"]),
        (4, ["[abcd]", ""]),
    ] {
        let after = before.split_paragraph(at(0, cut));
        assert_eq!(shown(&after), want);
        assert_eq!(markup(&joined(&after, 0)), markup(&before), "at {cut}");
    }
}

/// What a deletion over two paragraphs leaves of a control stays in it, and
/// the control does not reach for the text that comes up.
#[test]
fn a_deletion_leaves_each_control_its_own_text() {
    let d = doc([
        para("a[bcd]", &[rich(5)]),
        para("x", &[]),
        para("e[fgh]i", &[rich(6)]),
    ]);
    let cut = |from, to| shown(&d.delete_range(from, to));
    assert_eq!(cut(at(0, 2), at(2, 0)), ["a[b]e[fgh]i"]);
    assert_eq!(cut(at(0, 2), at(2, 2)), ["a[b][gh]i"]);
    assert_eq!(cut(at(0, 1), at(2, 2)), ["a[gh]i"], "one goes whole");
    assert_eq!(cut(at(0, 1), at(2, 4)), ["ai"], "both go whole");
    assert_eq!(cut(at(0, 2), at(1, 1)), ["a[b]", "e[fgh]i"]);
}

/// Backspace at the start of a paragraph keeps what stands there.
#[test]
fn what_begins_a_paragraph_outlives_its_mark() {
    let mut p = para("[]cd[ef]", &[rich(5), rich(6)]);
    let markers = &mut p.source_markup.as_deref_mut().unwrap().markers;
    let mark = SourceMarker::verbatim(0, b"<w:bookmarkStart w:id=\"1\" w:name=\"b\"/>".into());
    markers.insert(0, mark);
    let d = doc([para("ab[x]", &[rich(4)]), p]);
    let one = joined(&d, 0);
    assert_eq!(shown(&one), ["ab[x][]cd[ef]"]);
    let kept = markup(&one).0;
    assert!(
        kept.iter()
            .any(|(at, xml, _)| *at == 3 && xml.contains("bookmarkStart"))
    );
    /* Up to the end of a control: nothing of it is left. */
    let end = d.delete_range(at(0, 1), at(1, 4));
    assert_eq!(shown(&end), ["a"]);
}

/// Review mode: what Enter did to a control is taken back with the mark.
#[test]
fn a_rejected_enter_gives_the_control_back() {
    for (line, cut) in [
        ("[abcd]", 2),
        ("[abcd]", 4),
        ("a[bcd]e", 2),
        ("a[b[c]d]e", 2),
    ] {
        let before = doc([para(line, &[rich(5), rich(6)])]);
        let split = before.tracked_split_paragraph(at(0, cut), "A", "2026-12-24T00:00:00Z");
        assert_eq!(split.blocks.len(), 2);
        let back = split.resolve_all_revisions(false);
        assert_eq!(markup(&back), markup(&before), "{line} at {cut}");
        let kept = split.resolve_all_revisions(true);
        assert_eq!(shown(&kept), shown(&before.split_paragraph(at(0, cut))));
    }
}

#[test]
fn a_new_id_is_positive_and_no_other_control_has_it() {
    let mut taken = HashSet::new();
    let bound = "<w:dataBinding w:xpath=\"/a\" w:storeItemID=\"{0}\"/>";
    let first = head(&format!(
        "<w:tag w:val=\"t\"/><w:id w:val=\"7\"/>{bound}<w:text/>"
    ));
    for n in 1..=70 {
        let half = as_text(cc::as_another(first.as_bytes(), Another::Half, &mut taken));
        let id = ContentControl::parse(half.as_bytes()).and_then(|c| c.id);
        let id = id.expect("an id");
        assert!(id > 0 && id <= i64::from(i32::MAX));
        assert_eq!(taken.len(), n);
        assert_eq!(
            half,
            head(&format!(
                "<w:tag w:val=\"t\"/><w:id w:val=\"{id}\"/><w:text/>"
            ))
        );
        /* It is known by what it says, and by nothing less. */
        let is_half = |first: &str| cc::is_half_of(first.as_bytes(), half.as_bytes());
        assert_eq!(is_half(&first), n <= 64);
        assert!(!is_half(&first.replace("\"t\"", "\"u\"")));
    }
    assert!(!cc::is_half_of(first.as_bytes(), first.as_bytes()));

    let mut another =
        |xml: &str| as_text(cc::as_another(xml.as_bytes(), Another::Half, &mut taken));
    let none = another("<w:sdt><w:sdtContent>");
    assert!(none.starts_with("<w:sdt><w:sdtPr><w:id w:val=\""), "{none}");
    let bare = another("<w:sdt><w:sdtPr/><w:sdtContent>");
    assert!(bare.starts_with("<w:sdt><w:sdtPr><w:id w:val=\""), "{bare}");
    let named = another(&head("<w:tag w:val=\"t\"/><w:lock w:val=\"sdtLocked\"/>"));
    assert!(
        named.contains("<w:tag w:val=\"t\"/><w:id w:val=\""),
        "{named}"
    );
    assert!(cc::as_another(b"<w:smartTag>", Another::Half, &mut taken).is_none());
}

/// `d` as a file gives it back: every control has a number of its own.
fn read_back(d: &DocumentTree) -> DocumentTree {
    let mut n = 1000;
    let paragraphs = d.blocks.iter().map(|b| {
        let mut p = b.as_paragraph().expect("a paragraph").clone();
        if let Some(m) = p.source_markup.as_deref_mut() {
            for (o, c) in pairs(&m.markers) {
                n += 1;
                if let MarkerRole::Open { id, .. } = &mut m.markers[o].role {
                    *id = n;
                }
                m.markers[c].role = MarkerRole::Close { id: n };
            }
        }
        p
    });
    doc(paragraphs)
}

/// The two halves are known in the saved file too, whoever joins the lines.
#[test]
fn halves_are_one_again_after_a_save() {
    for (line, cut) in [("a[bc]d", 2), ("a[b[cd]e]f", 3), ("a[[bcd]]e", 2)] {
        let before = doc([para(line, &[rich(5), rich(6)])]);
        let split = read_back(&before.split_paragraph(at(0, cut)));
        assert_eq!(markup(&joined(&split, 0)), markup(&before), "{line}");
        /* Cut again, and joined from below. */
        let thrice = read_back(&split.split_paragraph(at(1, 1)));
        let back = joined(&joined(&thrice, 1), 0);
        assert_eq!(markup(&back), markup(&before), "{line}");
    }
}

/// Only the halves of one control are one again, and only where nothing that
/// stays would lie across them.
#[test]
fn other_controls_that_meet_stay_two() {
    let two = doc([para("a[b]", &[rich(5)]), para("[c]d", &[rich(6)])]);
    assert_eq!(shown(&joined(&two, 0)), ["a[b][c]d"]);
    let same = head("<w:id w:val=\"5\"/>");
    let two = doc([
        para("a[b]", std::slice::from_ref(&same)),
        para("[c]d", &[same]),
    ]);
    assert_eq!(shown(&joined(&two, 0)), ["a[b][c]d"]);

    /* The outer control of the first line is another one than the second's. */
    let half = as_text(cc::as_another(
        rich(5).as_bytes(),
        Another::Half,
        &mut HashSet::new(),
    ));
    let lines = [
        para("[a[b]]", &[rich(8), rich(5)]),
        para("[[c]d]", &[rich(9), half.clone()]),
    ];
    assert_eq!(shown(&joined(&doc(lines), 0)), ["[a[b]][[c]d]"]);
    let lines = [
        para("[a[b]]", &[rich(8), rich(5)]),
        para("[c]d", std::slice::from_ref(&half)),
    ];
    assert_eq!(shown(&joined(&doc(lines), 0)), ["[a[b]][c]d"]);
    /* An empty control between them is in the one they become. */
    let lines = [para("a[b][]", &[rich(5), rich(8)]), para("[c]d", &[half])];
    assert_eq!(shown(&joined(&doc(lines), 0)), ["a[b[]c]d"]);
}

fn as_text(xml: Option<Vec<u8>>) -> String {
    String::from_utf8(xml.expect("a control")).unwrap()
}
