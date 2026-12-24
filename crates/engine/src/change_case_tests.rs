//! Issue #847 — Change Case: Unicode's mapping, what moves with a letter
//! that changes length, the Shift+F3 cycle and review mode.

use super::*;

fn pos(block: u32, offset: u32) -> LogicalPos {
    LogicalPos::new(BlockPath::top(block), offset)
}

fn target(block: u32, lo: u32, hi: u32) -> RangeTarget {
    RangeTarget {
        path: BlockPath::top(block),
        lo,
        hi,
        mark: false,
    }
}

fn doc(texts: &[&str]) -> DocumentTree {
    DocumentTree::from_paragraphs(texts.iter().map(|t| t.to_string()))
}

fn edit(d: &DocumentTree, at: usize, f: impl FnOnce(&mut Paragraph)) -> DocumentTree {
    let mut blocks = d.blocks.clone();
    if let Some(Block::Paragraph(p)) = blocks.get_mut(at) {
        f(p);
    }
    d.with_blocks(blocks)
}

fn para(d: &DocumentTree, at: u32) -> &Paragraph {
    d.paragraph_at_path(&BlockPath::top(at)).expect("paragraph")
}

fn whole(d: &DocumentTree, block: u32) -> RangeTarget {
    target(block, 0, para(d, block).text.len() as u32)
}

fn stamp() -> ReviewStamp<'static> {
    ReviewStamp {
        author: "Ann",
        date: "2026-12-24T00:00:00Z",
    }
}

fn bold() -> SpanStyle {
    SpanStyle {
        bold: Some(true),
        ..Default::default()
    }
}

/// `text` in `case`, untracked (`text` itself when nothing changes).
fn cased(text: &str, case: LetterCase) -> String {
    let d = doc(&[text]);
    d.try_change_case(&[whole(&d, 0)], case, None)
        .map_or(text.to_owned(), |c| para(&c.doc, 0).text.clone())
}

#[test]
fn the_five_cases() {
    use LetterCase::*;
    let table = [
        (Lower, "Hello WORLD", "hello world"),
        (Upper, "Hello world", "HELLO WORLD"),
        (Toggle, "Hello wORLD 3x", "hELLO World 3X"),
        (
            EachWord,
            "the o'NEILL-smith 3rd www.example",
            "The O'neill-Smith 3rd Www.Example",
        ),
        (
            Sentence,
            "hELLO wORLD. how ARE you?  \"fine,\" she SAID… (and 3.5 more) ok! ok",
            "Hello world. How are you?  \"Fine,\" she said… (And 3.5 more) ok! Ok",
        ),
        (
            Sentence,
            "\"quoted.\" next\u{2028}line. 3 apples\ror pears",
            "\"Quoted.\" Next\u{2028}Line. 3 apples\rOr pears",
        ),
        /* Full mappings: a letter may become two, or change its bytes. */
        (Upper, "straße ﬁn ŉ", "STRASSE FIN ʼN"),
        (EachWord, "ßa ﬁn ǆep ŉa", "Ssa Fin ǅep ʼNa"),
        (Toggle, "ǅ", "ǆ"),
        (Lower, "İSTANBUL ISPARTA", "i̇stanbul isparta"),
        /* A capital sigma ends a word as ς. */
        (Lower, "ΟΔΥΣΣΕΥΣ ΣΟΦΟΣ, ΑΣ", "οδυσσευς σοφος, ας"),
        (EachWord, "ΟΔΥΣΣΕΥΣ ΣΟΦΟΣ", "Οδυσσευς Σοφος"),
        (Upper, "ὀδυσσεύς", "ὈΔΥΣΣΕΎΣ"),
        (Upper, "привет", "ПРИВЕТ"),
        (EachWord, "ქართული", "ქართული"),
    ];
    for (case, text, want) in table {
        assert_eq!(cased(text, case), want, "{case:?} of {text:?}");
    }
}

#[test]
fn text_without_case_is_never_an_edit() {
    let d = doc(&["السلام عليكم. 123 שלום 漢字", ""]);
    for case in [
        LetterCase::Sentence,
        LetterCase::Lower,
        LetterCase::Upper,
        LetterCase::EachWord,
        LetterCase::Toggle,
    ] {
        let all = [whole(&d, 0), whole(&d, 1)];
        assert!(d.try_change_case(&all, case, None).is_none(), "{case:?}");
        assert!(d.try_change_case(&all, case, Some(stamp())).is_none());
    }
    assert_eq!(d.next_letter_case(&[whole(&d, 0)]), None);
    /* And beside Latin text, the Arabic keeps its bytes. */
    assert_eq!(cased("abc عربي def", LetterCase::Upper), "ABC عربي DEF");
}

/// Turkish and Azerbaijani by the text's language: its own, or the one its
/// style (or the document) declares.
#[test]
fn a_dotted_i_follows_the_language_of_its_run() {
    let turkish = |lang: &str| SpanStyle {
        lang: Some(Box::new(Lang {
            val: Some(lang.into()),
            ..Default::default()
        })),
        ..Default::default()
    };
    let d = doc(&["ilk ırmak ilk", "İLK IRMAK"]);
    let d = edit(&d, 0, |p| *p = p.set_style(0, 10, turkish("tr-TR")));
    let up = d
        .try_change_case(&[whole(&d, 0)], LetterCase::Upper, None)
        .expect("changed");
    assert_eq!(para(&up.doc, 0).text, "İLK IRMAK ILK");
    let title = d
        .try_change_case(&[whole(&d, 0)], LetterCase::EachWord, None)
        .expect("changed");
    assert_eq!(para(&title.doc, 0).text, "İlk Irmak Ilk");
    let mut d = d;
    d.style_run_defaults = turkish("az-Latn-AZ");
    let low = d
        .try_change_case(&[whole(&d, 1)], LetterCase::Lower, None)
        .expect("changed");
    assert_eq!(para(&low.doc, 1).text, "ilk ırmak");
}

/// The start of a word or a sentence is the text's, not the selection's.
#[test]
fn a_partial_selection_keeps_its_context() {
    let d = doc(&["one two. three"]);
    let at = |lo, hi, case| {
        d.try_change_case(&[target(0, lo, hi)], case, None)
            .map(|c| para(&c.doc, 0).text.clone())
    };
    assert_eq!(at(1, 3, LetterCase::EachWord), None, "inside a word");
    assert_eq!(
        at(1, 5, LetterCase::EachWord).as_deref(),
        Some("one Two. three")
    );
    assert_eq!(at(4, 8, LetterCase::Sentence), None, "inside a sentence");
    assert_eq!(
        at(4, 11, LetterCase::Sentence).as_deref(),
        Some("one two. Three")
    );
    assert_eq!(
        at(1, 2, LetterCase::Upper).as_deref(),
        Some("oNe two. three")
    );
}

/// `x`, then a letter that shrinks (`ﬁ`, 3 bytes) in bold and in a link,
/// one that grows (`ŉ`, 2 bytes), then everything that has an offset.
fn decorated() -> DocumentTree {
    let text = "xﬁŉ y\u{fffc}z 7 end";
    let mut d = edit(&doc(&[text]), 0, |p| {
        *p = p.set_style(1, 4, bold());
        *p = p.set_style(
            7,
            8,
            SpanStyle {
                italic: Some(true),
                ..Default::default()
            },
        );
        p.hyperlinks = vec![Hyperlink {
            start: 1,
            end: 8,
            ..Default::default()
        }];
        p.inline_objects = vec![InlineObject {
            at: 8,
            kind: InlineKind::FootnoteRef {
                id: 1,
                custom_mark_follows: false,
            },
            anchor: None,
            source_xml: None,
            drawing: None,
            look: None,
        }];
        p.fields = vec![Field {
            start: 13,
            end: 14,
            instruction: "PAGE".into(),
            span: None,
            source: None,
        }];
        p.revisions = vec![Revision {
            start: 15,
            end: 18,
            ..tracked::mark_change(RevisionKind::Insert, "Bob", "d")
        }];
    });
    d.comment_ranges = vec![CommentRange {
        id: 0,
        start: pos(0, 4),
        end: pos(0, 12),
    }]
    .into();
    d
}

#[test]
fn everything_moves_with_a_letter_that_changes_length() {
    let d = decorated();
    let c = d
        .try_change_case(&[whole(&d, 0)], LetterCase::Upper, None)
        .expect("changed");
    let p = para(&c.doc, 0);
    assert_eq!(p.text, "XFIʼN Y\u{fffc}Z 7 END");
    let slice = |a: u32, b: u32| &p.text[a as usize..b as usize];
    let spans: Vec<&str> = p.spans.iter().map(|s| slice(s.start, s.end)).collect();
    assert_eq!(spans, ["FI", "Y"], "a run keeps its letters");
    assert_eq!(slice(p.hyperlinks[0].start, p.hyperlinks[0].end), "FIʼN Y");
    assert!(p.text[p.inline_objects[0].at as usize..].starts_with('\u{fffc}'));
    assert_eq!(slice(p.fields[0].start, p.fields[0].end), "7");
    assert_eq!(slice(p.revisions[0].start, p.revisions[0].end), "END");
    let r = &c.doc.comment_ranges[0];
    assert_eq!(slice(r.start.offset, r.end.offset), "ʼN Y\u{fffc}Z");
    /* And a position stays at its letter. */
    for (old, new) in [(0, 0), (1, 1), (4, 3), (6, 6), (7, 7), (12, 12), (18, 18)] {
        assert_eq!(c.map(&pos(0, old)).offset, new, "offset {old}");
    }
    assert_eq!(c.map(&pos(1, 5)), pos(1, 5), "another paragraph");
}

/// A page number, a date, a reference is the field's; a web link's text is
/// the author's.
#[test]
fn computed_field_results_stay() {
    let field = |start, end, instruction: &str| Field {
        start,
        end,
        instruction: instruction.into(),
        span: None,
        source: None,
    };
    let d = edit(&doc(&["see chapter iv or site now"]), 0, |p| {
        p.fields = vec![
            field(4, 14, "REF chapter \\h"),
            field(18, 22, "HYPERLINK \"https://example.com\""),
        ];
    });
    for review in [None, Some(stamp())] {
        let c = d
            .try_change_case(&[whole(&d, 0)], LetterCase::Upper, review)
            .expect("changed");
        let shown = c.doc.resolve_all_revisions(true);
        assert_eq!(para(&shown, 0).text, "SEE chapter iv OR SITE NOW");
        let f = &para(&shown, 0).fields[1];
        assert_eq!(
            &para(&shown, 0).text[f.start as usize..f.end as usize],
            "SITE"
        );
    }
}

/// Shift+F3: lowercase → Capitalize Each Word → UPPERCASE → lowercase, read
/// off the text; a form that changes nothing is skipped. The texts are the
/// ones pressed in Word for the web on 2026-12-24.
#[test]
fn shift_f3_cycles() {
    use LetterCase::*;
    let cycle = |text: &str, n: usize| -> Vec<String> {
        let mut d = doc(&[text]);
        (0..n)
            .map(|_| {
                let all = [whole(&d, 0)];
                let case = d.next_letter_case(&all).expect("has a next case");
                d = d.try_change_case(&all, case, None).expect("changes").doc;
                para(&d, 0).text.clone()
            })
            .collect()
    };
    assert_eq!(
        cycle("two words", 4),
        ["Two Words", "TWO WORDS", "two words", "Two Words"]
    );
    /* Sentences are words too. */
    assert_eq!(
        cycle("one. two three", 3),
        ["One. Two Three", "ONE. TWO THREE", "one. two three"]
    );
    assert_eq!(cycle("One Two", 3), ["ONE TWO", "one two", "One Two"]);
    assert_eq!(cycle("ONE", 3), ["one", "One", "ONE"]);
    assert_eq!(cycle("oNE tWO", 3), ["ONE TWO", "one two", "One Two"]);
    assert_eq!(cycle("a", 3), ["A", "a", "A"]);
    /* From the middle of a word there are two forms. */
    let d = doc(&["word"]);
    assert_eq!(d.next_letter_case(&[target(0, 1, 3)]), Some(Upper));
    let d = doc(&["wORd"]);
    assert_eq!(d.next_letter_case(&[target(0, 1, 3)]), Some(Lower));
}

/// Review mode: the old spelling struck out, the new one inserted behind it
/// with the same formatting, link and comment.
#[test]
fn review_mode_records_a_replacement() {
    let mut d = edit(&doc(&["Keep this Word here"]), 0, |p| {
        *p = p.set_style(10, 12, bold());
        p.hyperlinks = vec![Hyperlink {
            start: 5,
            end: 14,
            ..Default::default()
        }];
    });
    d.comment_ranges = vec![CommentRange {
        id: 0,
        start: pos(0, 10),
        end: pos(0, 14),
    }]
    .into();
    let c = d
        .try_change_case(&[whole(&d, 0)], LetterCase::Lower, Some(stamp()))
        .expect("changed");
    let p = para(&c.doc, 0);
    assert_eq!(p.text, "Keepkeep this Wordword here");
    let slice = |a: u32, b: u32| &p.text[a as usize..b as usize];
    let mut recorded: Vec<(RevisionKind, &str)> = p
        .revisions
        .iter()
        .map(|r| (r.kind, slice(r.start, r.end)))
        .collect();
    recorded.sort_by_key(|(_, text)| *text);
    assert_eq!(
        recorded,
        [
            (RevisionKind::Delete, "Keep"),
            (RevisionKind::Delete, "Word"),
            (RevisionKind::Insert, "keep"),
            (RevisionKind::Insert, "word"),
        ]
    );
    let bold_text: Vec<&str> = p.spans.iter().map(|s| slice(s.start, s.end)).collect();
    assert_eq!(bold_text, ["Wo", "wo"], "the formatting, run by run");
    assert_eq!(
        slice(p.hyperlinks[0].start, p.hyperlinks[0].end),
        "this Wordword"
    );
    let r = &c.doc.comment_ranges[0];
    assert_eq!(slice(r.start.offset, r.end.offset), "Wordword");
    /* A caret in the word stays in it, at its letter; the selection covers
    the new spelling. */
    assert_eq!(c.map(&pos(0, 12)).offset, 20);
    assert_eq!(c.map(&pos(0, 10)).offset, 14);
    assert_eq!(c.map(&pos(0, 14)).offset, 22);
    assert_eq!(c.map(&pos(0, 19)).offset, 27);
    let accepted = c.doc.resolve_all_revisions(true);
    assert_eq!(para(&accepted, 0).text, "keep this word here");
    let rejected = c.doc.resolve_all_revisions(false);
    assert_eq!(para(&rejected, 0).text, "Keep this Word here");
    assert_eq!(para(&rejected, 0).spans, para(&d, 0).spans);

    /* Again: the reviewer's own insertion is respelled in place, the
    struck-out text is not text. */
    let all = [whole(&c.doc, 0)];
    let again = c
        .doc
        .try_change_case(&all, LetterCase::EachWord, Some(stamp()))
        .expect("changed");
    let p = para(&again.doc, 0);
    assert_eq!(p.text, "KeepKeep thisThis WordWord hereHere");
    assert_eq!(
        para(&again.doc.resolve_all_revisions(true), 0).text,
        "Keep This Word Here"
    );
}

/// A bookmark (a content control the same) is around the same words when the
/// change is accepted and when it is rejected.
#[test]
fn review_mode_keeps_what_a_bookmark_is_around() {
    let marker = |at, xml: &[u8]| crate::SourceMarker {
        at,
        xml: xml.to_vec(),
        ..Default::default()
    };
    let d = edit(&doc(&["one two three"]), 0, |p| {
        p.source_markup = Some(Box::new(SourceMarkup {
            text_len: 13,
            markers: vec![
                marker(1, b"<w:proofErr w:type=\"spellStart\"/>"),
                marker(2, b"\n    "),
                marker(4, b"<w:bookmarkStart w:id=\"1\" w:name=\"B\"/>"),
                marker(7, b"<w:bookmarkEnd w:id=\"1\"/>"),
            ],
            ..Default::default()
        }));
    });
    let c = d
        .try_change_case(&[whole(&d, 0)], LetterCase::Upper, Some(stamp()))
        .expect("changed");
    assert_eq!(para(&c.doc, 0).text, "oneONE twoTWO threeTHREE");
    for (accept, text) in [(true, "ONE TWO THREE"), (false, "one two three")] {
        let done = c.doc.resolve_all_revisions(accept);
        let p = para(&done, 0);
        assert_eq!(p.text, text);
        let markers = &p.source_markup.as_deref().expect("markup").markers;
        assert_eq!((markers[2].at, markers[3].at), (4, 7), "accept: {accept}");
    }
}

/// An object is never copied, and another author's pending insertion keeps
/// its record over the replaced letters only.
#[test]
fn review_mode_stops_at_objects_and_other_authors() {
    let d = decorated();
    let c = d
        .try_change_case(&[whole(&d, 0)], LetterCase::Upper, Some(stamp()))
        .expect("changed");
    let p = para(&c.doc, 0);
    assert_eq!(p.text.matches('\u{fffc}').count(), 1);
    assert!(p.text[p.inline_objects[0].at as usize..].starts_with('\u{fffc}'));
    let bob: Vec<&str> = p
        .revisions
        .iter()
        .filter(|r| r.author == "Bob")
        .map(|r| &p.text[r.start as usize..r.end as usize])
        .collect();
    assert_eq!(bob, ["end"]);
    assert_eq!(
        para(&c.doc.resolve_all_revisions(true), 0).text,
        "XFIʼN Y\u{fffc}Z 7 END"
    );
    assert_eq!(check_revision_ranges(&c.doc), Ok(()));
}

#[test]
fn a_cell_rectangle_changes_and_an_untouched_cell_does_not() {
    let table = BlockPath::top(0);
    let d = doc(&["after"]).insert_table(table.clone(), 1, 2);
    let mut blocks = d.blocks.clone();
    if let Some(Block::Table(t)) = blocks.get_mut(0) {
        for (cell, text) in t.rows[0].cells.iter_mut().zip(["one", "ДВА"]) {
            if let Block::Paragraph(p) = &mut cell.blocks[0] {
                p.text = text.into();
                p.source_xml = Some(b"<w:p/>".to_vec());
                p.dirty = false;
            }
        }
    }
    let d = d.with_blocks(blocks);
    let targets = d.cell_rect_targets(&table, (0, 0), (0, 1));
    let c = d
        .try_change_case(&targets, LetterCase::Upper, None)
        .expect("changed");
    let cells: Vec<&Paragraph> = targets
        .iter()
        .map(|t| c.doc.paragraph_at_path(&t.path).expect("cell"))
        .collect();
    assert_eq!((cells[0].text.as_str(), cells[0].dirty), ("ONE", true));
    assert_eq!((cells[1].text.as_str(), cells[1].dirty), ("ДВА", false));
    assert!(cells[1].source_xml.is_some());
}
