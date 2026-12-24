//! Issue #1035 — a bookmark from the clipboard and a content control (#1088)
//! that begin or end at one place.

use super::*;
use crate::MarkerRole;

const TEXT: &str = "abcdef";

/// `TEXT` with a control around each of `controls`, the outer one first.
fn holding(controls: &[(u32, u32)]) -> Paragraph {
    let mut p = Paragraph {
        text: TEXT.to_owned(),
        ..Default::default()
    };
    let mut all = Vec::new();
    for (id, (from, to)) in (1u32..).zip(controls) {
        let close_xml = b"</w:sdtContent></w:sdt>".to_vec();
        let end = SourceMarker {
            role: MarkerRole::Close { id },
            ..SourceMarker::verbatim(*to, close_xml.clone())
        };
        let start = SourceMarker {
            role: MarkerRole::Open { id, close_xml },
            ..SourceMarker::verbatim(*from, b"<w:sdt><w:sdtPr/><w:sdtContent>".to_vec())
        };
        /* The one put in last is in the ones before it. */
        let starts = all.iter().take_while(|m: &&SourceMarker| m.at <= *from);
        let at = starts.count();
        all.insert(at, start);
        let ends = all.iter().rposition(|m| m.at < *to).map_or(0, |i| i + 1);
        all.insert(ends.max(at + 1), end);
    }
    p.source_markup = Some(Box::new(SourceMarkup {
        markers: all,
        text_len: TEXT.len() as u32,
        ..Default::default()
    }));
    p
}

/// The text with `(` and `)` where a control begins and ends, `[` and `]` for
/// a bookmark.
fn drawn(p: &Paragraph) -> String {
    let mut out = String::new();
    let mut upto = 0;
    let markup = p.source_markup.as_deref().expect("it has markup");
    for m in &markup.markers {
        out.push_str(&p.text[upto..m.at as usize]);
        upto = m.at as usize;
        out.push(match (&m.role, tags(&m.xml).first()) {
            (MarkerRole::Open { .. }, _) => '(',
            (MarkerRole::Close { .. }, _) => ')',
            (_, Some((_, tag))) if tag.is_start() => '[',
            _ => ']',
        });
    }
    out + &p.text[upto..]
}

fn start(at: u32) -> (u32, BookmarkEnd) {
    (at, BookmarkEnd::Start(9, "Mark".to_owned()))
}

fn end(at: u32) -> (u32, BookmarkEnd) {
    (at, BookmarkEnd::End(9))
}

#[test]
fn the_longer_one_goes_around_the_shorter() {
    type Range = (u32, u32);
    let cases: [(&[Range], Range, &str); 15] = [
        (&[(2, 4)], (2, 6), "ab[(cd)ef]"),
        (&[(2, 4)], (0, 4), "[ab(cd)]ef"),
        (&[(2, 4)], (2, 4), "ab[(cd)]ef"),
        (&[(2, 4)], (1, 5), "a[b(cd)e]f"),
        (&[(2, 5)], (2, 4), "ab([cd]e)f"),
        (&[(2, 5)], (3, 5), "ab(c[de])f"),
        (&[(2, 4)], (0, 2), "[ab](cd)ef"),
        (&[(2, 4)], (4, 6), "ab(cd)[ef]"),
        /* A mere place. */
        (&[(2, 4)], (2, 2), "ab[](cd)ef"),
        (&[(2, 4)], (4, 4), "ab(cd)[]ef"),
        /* An empty control. */
        (&[(2, 2)], (0, 2), "[ab()]cdef"),
        (&[(2, 2)], (2, 4), "ab[()cd]ef"),
        /* One in another. */
        (&[(2, 5), (2, 4)], (2, 4), "ab([(cd)]e)f"),
        (&[(1, 4), (2, 4)], (2, 4), "a(b[(cd)])ef"),
        (&[(1, 4), (2, 4)], (0, 4), "[a(b(cd))]ef"),
    ];
    for (controls, (from, to), there) in cases {
        let mut p = holding(controls);
        p.put_bookmark_ends(vec![start(from), end(to)]);
        assert_eq!(drawn(&p), there);
        /* Taken out and put back, as a paste does. */
        let ends = p.take_out_bookmark_ends();
        p.put_bookmark_ends(ends);
        assert_eq!(drawn(&p), there);
        assert_eq!(drawn(&p.pasted()), there);
    }
}

#[test]
fn one_from_or_to_another_paragraph_is_longer_than_a_control() {
    for (only, there) in [
        (start(2), "ab[(cd)ef"),
        (end(4), "ab(cd)]ef"),
        (start(4), "ab(cd)[ef"),
        (end(2), "ab](cd)ef"),
    ] {
        let mut p = holding(&[(2, 4)]);
        p.put_bookmark_ends(vec![only]);
        assert_eq!(drawn(&p), there);
    }
}

#[test]
fn several_stand_in_the_order_of_the_text() {
    let mut p = holding(&[(2, 4)]);
    let other = |at, begins| match begins {
        true => (at, BookmarkEnd::Start(8, "Other".to_owned())),
        false => (at, BookmarkEnd::End(8)),
    };
    p.put_bookmark_ends(vec![start(1), end(6), other(2, true), other(3, false)]);
    assert_eq!(drawn(&p), "a[b([c]d)ef]");
    let ids: Vec<u32> = p
        .bookmark_ends()
        .into_iter()
        .map(|(_, end)| match end {
            BookmarkEnd::Start(id, _) | BookmarkEnd::End(id) => id,
            BookmarkEnd::Whole(_) => 0,
        })
        .collect();
    assert_eq!(ids, [9, 8, 8, 9]);
}
