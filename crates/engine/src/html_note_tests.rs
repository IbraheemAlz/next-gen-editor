//! Issue #1086 — a footnote and an endnote cross the clipboard with their
//! references, from here and from Word.

use crate::html::{
    HtmlAdoption, HtmlTarget, PastePlace, from_html_blocks_into, from_html_document,
    to_clipboard_html_with,
};
use crate::html_note::CopiedNote;
use crate::html_object::ObjectWriter;
use crate::{
    Block, BlockPath, DocumentTree, Field, InlineKind, InlineObject, LogicalPos, NoteAnchor,
    NoteKind, Paragraph, ReviewStamp, RevisionKind, SpanStyle,
};

struct NoObjects;

impl ObjectWriter for NoObjects {
    fn object(&self, _: &InlineObject) -> Option<Vec<u8>> {
        None
    }

    fn form(&self, _: &Field) -> Option<Vec<u8>> {
        None
    }

    fn in_notes(&self, _: NoteKind) -> Box<dyn ObjectWriter + '_> {
        Box::new(NoObjects)
    }
}

fn pos(path: BlockPath, offset: usize) -> LogicalPos {
    LogicalPos {
        path,
        offset: offset as u32,
    }
}

fn plain(text: &str) -> Paragraph {
    Paragraph {
        text: text.into(),
        ..Paragraph::default()
    }
}

fn doc(texts: &[&str]) -> DocumentTree {
    DocumentTree::from_blocks(texts.iter().map(|t| Block::Paragraph(plain(t))))
}

/// `p` with `text` at its end.
fn grown(p: &Paragraph, text: &str) -> Paragraph {
    let one = DocumentTree::from_blocks(vec![Block::Paragraph(p.clone())]);
    let out = one.insert_text(pos(BlockPath::top(0), p.text.len()), text);
    out.paragraph_at_path(&BlockPath::top(0)).unwrap().clone()
}

/// `d` with a note of `kind` behind `word` of paragraph `at`, saying `text`,
/// of which `bold` is bold.
fn with_note(
    d: &DocumentTree,
    (at, word): (u32, &str),
    kind: NoteKind,
    (text, bold): (&str, &str),
) -> DocumentTree {
    let p = d.paragraph_at_path(&BlockPath::top(at)).unwrap();
    let behind = p.text.find(word).unwrap() + word.len();
    let (out, id) = d.insert_note_at(pos(BlockPath::top(at), behind), kind);
    let mut body = note(&out, kind, id).to_vec();
    let Some(Block::Paragraph(p)) = body.first_mut() else {
        panic!("{body:?}")
    };
    *p = grown(p, text);
    let lo = p.text.find(bold).unwrap() as u32;
    let look = SpanStyle {
        bold: Some(true),
        ..SpanStyle::default()
    };
    *p = p.apply_style(lo, lo + bold.len() as u32, look);
    out.with_updated_note_story(kind, id as i32, body)
}

fn note(d: &DocumentTree, kind: NoteKind, id: u32) -> &[Block] {
    &d.note_story(NoteAnchor { kind, id }).unwrap().body
}

/// The notes that `blocks` refer to, in order.
fn references(blocks: &[Block]) -> Vec<(NoteKind, u32, bool)> {
    let mut out = Vec::new();
    let blocks = blocks.iter().cloned().collect();
    crate::fields::for_each_paragraph_deep(&blocks, &mut |_, p| {
        out.extend(p.inline_objects.iter().filter_map(|o| match o.kind {
            InlineKind::FootnoteRef {
                id,
                custom_mark_follows,
            } => Some((NoteKind::Footnote, id, custom_mark_follows)),
            InlineKind::EndnoteRef {
                id,
                custom_mark_follows,
            } => Some((NoteKind::Endnote, id, custom_mark_follows)),
            _ => None,
        }));
    });
    out
}

fn whole(d: &DocumentTree) -> Vec<Block> {
    d.blocks.iter().cloned().collect()
}

fn copied(blocks: &[Block], d: &DocumentTree) -> String {
    let notes = d.copied_notes(blocks, false);
    to_clipboard_html_with(blocks, d, &NoObjects, &notes, &|| d.note_markers()).html
}

fn paste(html: &str, d: &DocumentTree, place: PastePlace) -> (Vec<Block>, HtmlAdoption) {
    let mut target = HtmlTarget::new(d).landing_in(place);
    let blocks = from_html_blocks_into(html, &mut target);
    (blocks, target.finish())
}

fn texts(blocks: &[Block]) -> Vec<&str> {
    blocks
        .iter()
        .filter_map(|b| b.as_paragraph().map(|p| p.text.as_str()))
        .collect()
}

/// The object of a note's own number at the start of `body`.
fn begins_with_its_number(body: &[Block], kind: NoteKind) -> bool {
    let first = body[0].as_paragraph().unwrap();
    first.text.starts_with("\u{FFFC} ")
        && matches!(&first.inline_objects[..], [o] if o.at == 0
            && o.kind == (InlineKind::NoteSelfRef { kind }))
}

#[test]
fn a_copy_brings_the_note_and_the_paste_gets_one_of_its_own() {
    let source = with_note(
        &doc(&["One word here"]),
        (0, "word"),
        NoteKind::Footnote,
        ("See the book.", "the book"),
    );
    let source = with_note(
        &source,
        (0, "here"),
        NoteKind::Endnote,
        ("At the end", "end"),
    );
    let html = copied(&whole(&source), &source);
    /* The document it goes to has a note of its own under the same id. */
    let target = with_note(
        &doc(&["Mine"]),
        (0, "Mine"),
        NoteKind::Footnote,
        ("own", "own"),
    );
    let (blocks, adopted) = paste(&html, &target, PastePlace::Body);
    assert_eq!(texts(&blocks), ["One word\u{FFFC} here\u{FFFC}"]);
    assert_eq!(
        references(&blocks),
        [
            (NoteKind::Footnote, 2, false),
            (NoteKind::Endnote, 1, false)
        ]
    );
    let out = target.with_pasted_notes(&adopted.notes, None);
    assert_eq!(texts(note(&out, NoteKind::Footnote, 1)), ["\u{FFFC} own"]);
    let pasted = note(&out, NoteKind::Footnote, 2);
    assert_eq!(texts(pasted), ["\u{FFFC} See the book."]);
    assert!(begins_with_its_number(pasted, NoteKind::Footnote));
    let p = pasted[0].as_paragraph().unwrap();
    let bold = |word: &str| p.style_at(p.text.find(word).unwrap() as u32 + 1).bold;
    assert_eq!((bold("book"), bold("See")), (Some(true), None));
    let end = note(&out, NoteKind::Endnote, 1);
    assert_eq!(texts(end), ["\u{FFFC} At the end"]);
    assert!(begins_with_its_number(end, NoteKind::Endnote));
}

#[test]
fn a_note_keeps_all_its_paragraphs_and_tables() {
    let source = with_note(
        &doc(&["Word"]),
        (0, "Word"),
        NoteKind::Footnote,
        ("First", "First"),
    );
    let mut body = note(&source, NoteKind::Footnote, 1).to_vec();
    body.push(Block::Table(crate::Table {
        rows: vec![crate::TableRow {
            cells: vec![crate::TableCell {
                blocks: vec![Block::Paragraph(plain("in a cell"))],
                ..Default::default()
            }],
            ..Default::default()
        }]
        .into(),
        ..Default::default()
    }));
    body.push(Block::Paragraph(plain("Last")));
    let source = source.with_updated_note_story(NoteKind::Footnote, 1, body);
    let target = doc(&[""]);
    let (_, adopted) = paste(&copied(&whole(&source), &source), &target, PastePlace::Body);
    let [pasted] = &adopted.notes[..] else {
        panic!("{:?}", adopted.notes)
    };
    assert_eq!(texts(&pasted.body), ["\u{FFFC} First", "Last"]);
    let cell = pasted.body[1].as_table().unwrap().rows[0].cells[0].blocks[0].as_paragraph();
    assert_eq!(cell.unwrap().text, "in a cell");
}

#[test]
fn an_empty_note_stays_a_note_to_write_in() {
    let (source, _) = doc(&["Word"]).insert_note_at(pos(BlockPath::top(0), 4), NoteKind::Footnote);
    let (_, adopted) = paste(
        &copied(&whole(&source), &source),
        &doc(&[""]),
        PastePlace::Body,
    );
    assert_eq!(texts(&adopted.notes[0].body), ["\u{FFFC} "]);
    assert!(begins_with_its_number(
        &adopted.notes[0].body,
        NoteKind::Footnote
    ));
}

/// The mark the author chose stands behind the reference and in front of the
/// note, as text.
#[test]
fn a_mark_of_its_own_comes_along() {
    let mut p = plain("Word\u{FFFC}* more");
    p.inline_objects.push(InlineObject {
        at: 4,
        kind: InlineKind::FootnoteRef {
            id: 1,
            custom_mark_follows: true,
        },
        anchor: None,
        source_xml: None,
        drawing: None,
        look: None,
    });
    let body = vec![Block::Paragraph(plain("* by hand"))];
    let source = DocumentTree::from_blocks(vec![Block::Paragraph(p)]).with_updated_note_story(
        NoteKind::Footnote,
        1,
        body,
    );
    let (blocks, adopted) = paste(
        &copied(&whole(&source), &source),
        &doc(&[""]),
        PastePlace::Body,
    );
    assert_eq!(texts(&blocks), ["Word\u{FFFC}* more"]);
    assert_eq!(references(&blocks), [(NoteKind::Footnote, 1, true)]);
    assert_eq!(texts(&adopted.notes[0].body), ["* by hand"]);
}

#[test]
fn only_the_notes_of_what_is_copied_go_along() {
    let source = with_note(
        &doc(&["One", "Two"]),
        (0, "One"),
        NoteKind::Footnote,
        ("of one", "of one"),
    );
    let source = with_note(
        &source,
        (1, "Two"),
        NoteKind::Footnote,
        ("of two", "of two"),
    );
    let second = whole(&source)[1..].to_vec();
    let html = copied(&second, &source);
    assert!(
        html.contains("of two") && !html.contains("of one"),
        "{html}"
    );
    /* The number is the one the document shows. */
    assert!(html.contains(">2</sup>"), "{html}");
}

/// A header, a note and a text box hold no notes: the number is there to
/// read, it leads nowhere, and the notes' text does not follow the paste.
#[test]
fn where_no_note_can_be_the_number_stays_text() {
    let source = with_note(
        &doc(&["Word"]),
        (0, "Word"),
        NoteKind::Footnote,
        ("Text", "Text"),
    );
    let html = copied(&whole(&source), &source);
    for place in [
        PastePlace::HeaderFooter,
        PastePlace::Note,
        PastePlace::TextBox,
    ] {
        let (blocks, adopted) = paste(&html, &doc(&["Mine"]), place);
        assert_eq!(texts(&blocks), ["Word1"], "{place:?}");
        let p = blocks[0].as_paragraph().unwrap();
        assert!(p.hyperlinks.is_empty() && p.inline_objects.is_empty());
        assert_eq!(
            p.style_at(4).vert_align,
            Some(crate::VertAlign::Superscript)
        );
        assert!(adopted.notes.is_empty());
    }
}

#[test]
fn hidden_text_of_a_note_stays_behind() {
    let source = with_note(
        &doc(&["Word"]),
        (0, "Word"),
        NoteKind::Footnote,
        ("Open secret", "Open"),
    );
    let mut body = note(&source, NoteKind::Footnote, 1).to_vec();
    if let Block::Paragraph(p) = &mut body[0] {
        let lo = p.text.find("secret").unwrap() as u32;
        let hide = SpanStyle {
            vanish: Some(true),
            ..SpanStyle::default()
        };
        *p = p.apply_style(lo, lo + 6, hide);
    }
    let source = source.with_updated_note_story(NoteKind::Footnote, 1, body);
    let blocks = whole(&source);
    let seen = source.copied_notes(&blocks, false);
    let all = source.copied_notes(&blocks, true);
    assert_eq!(texts(&seen[0].body), ["\u{FFFC} Open "]);
    assert_eq!(texts(&all[0].body), ["\u{FFFC} Open secret"]);
    assert!(CopiedNote::say_more(&all, &seen) && !CopiedNote::say_more(&seen, &seen));
    let html = copied(&blocks, &source);
    assert!(!html.contains("secret"), "{html}");
}

/// Word's own markup, `<hr>` and all.
#[test]
fn a_note_copied_in_word_is_a_note() {
    let number = |id: &str, to: &str, name: &str, shown: &str| {
        format!(
            "<a style='mso-footnote-id:{id}' href=\"#{to}\" name=\"{name}\" title=\"\">\
             <span class=MsoFootnoteReference><span style='mso-special-character:footnote'>\
             <![if !supportFootnotes]><span class=MsoFootnoteReference>\
             <span style='font-size:12.0pt;line-height:107%'>[{shown}]</span></span>\
             <![endif]></span></span></a>"
        )
    };
    let html = format!(
        "<html xmlns:o=\"urn:schemas-microsoft-com:office:office\"><head><style><!--\
         p.MsoFootnoteText {{margin:0cm;font-size:10.0pt}}\
         span.MsoFootnoteReference {{vertical-align:super}}--></style></head><body>\
         <!--StartFragment--><p class=MsoNormal>One{} and two{}.<o:p></o:p></p>\
         <!--EndFragment--><div style='mso-element:footnote-list'>\
         <![if !supportFootnotes]><br clear=all>\n<hr align=left size=1 width=\"33%\">\n\
         <![endif]>\n<div style='mso-element:footnote' id=ftn1>\n\
         <p class=MsoFootnoteText>{} First <i>note</i><o:p></o:p></p>\n</div>\n\
         <div style='mso-element:footnote' id=ftn2>\n\
         <p class=MsoFootnoteText>{} Second</p>\n<p class=MsoFootnoteText>goes on</p>\n\
         </div>\n</div></body></html>",
        number("ftn1", "_ftn1", "_ftnref1", "1"),
        number("ftn2", "_ftn2", "_ftnref2", "2"),
        number("ftn1", "_ftnref1", "_ftn1", "1"),
        number("ftn2", "_ftnref2", "_ftn2", "2"),
    );
    let inside = html
        .replace("<!--EndFragment-->", "")
        .replace("</body>", "<!--EndFragment--></body>");
    for html in [html, inside] {
        let target = doc(&[""]);
        let (blocks, adopted) = paste(&html, &target, PastePlace::Body);
        assert_eq!(texts(&blocks), ["One\u{FFFC} and two\u{FFFC}."]);
        assert_eq!(
            references(&blocks),
            [
                (NoteKind::Footnote, 1, false),
                (NoteKind::Footnote, 2, false)
            ]
        );
        let bodies: Vec<_> = adopted.notes.iter().map(|n| texts(&n.body)).collect();
        assert_eq!(
            bodies,
            [
                vec!["\u{FFFC} First note"],
                vec!["\u{FFFC} Second", "goes on"]
            ]
        );
        let first = adopted.notes[0].body[0].as_paragraph().unwrap();
        assert_eq!(first.style_at(4).font_size, Some(10.0));
        assert_eq!(first.style_at(10).italic, Some(true));
        /* In a header they are numbers. */
        let (blocks, adopted) = paste(&html, &target, PastePlace::HeaderFooter);
        assert_eq!(texts(&blocks), ["One[1] and two[2]."]);
        assert!(adopted.notes.is_empty());
    }
}

#[test]
fn an_opened_page_has_its_notes() {
    let source = with_note(
        &doc(&["Word"]),
        (0, "Word"),
        NoteKind::Footnote,
        ("Text", "Text"),
    );
    let html = copied(&whole(&source), &source);
    let page = from_html_document(&format!("<html><body>{html}</body></html>"));
    assert_eq!(references(&page.blocks), [(NoteKind::Footnote, 1, false)]);
    assert_eq!(texts(&page.notes[0].body), ["\u{FFFC} Text"]);
}

/// What a paste records in review mode is all of the note, and only that.
#[test]
fn a_note_pasted_in_review_mode_is_new_text() {
    let source = with_note(
        &doc(&["Word"]),
        (0, "Word"),
        NoteKind::Footnote,
        ("Text", "Text"),
    );
    let (_, adopted) = paste(
        &copied(&whole(&source), &source),
        &doc(&[""]),
        PastePlace::Body,
    );
    let by = ReviewStamp {
        author: "A",
        date: "2026-01-01T00:00:00Z",
    };
    let out = doc(&[""]).with_pasted_notes(&adopted.notes, Some(by));
    let p = note(&out, NoteKind::Footnote, 1)[0].as_paragraph().unwrap();
    let [r] = &p.revisions[..] else {
        panic!("{:?}", p.revisions)
    };
    assert_eq!((r.start, r.end as usize), (0, p.text.len()));
    assert_eq!(r.kind, RevisionKind::Insert);
    assert!(p.mark_revisions.is_empty());
}

/// Markup that is not what it says costs no text.
#[test]
fn text_is_never_lost_to_broken_markup() {
    let read = |html: &str| {
        let (blocks, adopted) = paste(html, &doc(&[""]), PastePlace::Body);
        assert!(adopted.notes.is_empty(), "{html}");
        texts(&blocks).join("|")
    };
    /* A list nothing closes, one no reference names, a reference without a
    note, one of the other kind. */
    assert_eq!(
        read("<p>a</p><div style=\"mso-element:footnote-list\"><p>b</p>"),
        "a|b"
    );
    assert_eq!(
        read(
            "<p>a</p><div style=\"mso-element:footnote-list\">\
             <div style=\"mso-element:footnote\" id=\"ftn1\"><p>b</p></div></div>"
        ),
        "a|b"
    );
    assert_eq!(
        read("<p>a<a style=\"mso-footnote-id:ftn1\" href=\"#x\">1</a></p>"),
        "a1"
    );
    assert_eq!(
        read(
            "<p>a<a style=\"mso-endnote-id:ftn1\">1</a></p>\
             <div style=\"mso-element:footnote\" id=\"ftn1\"><p>b</p></div>"
        ),
        "a1|b"
    );
}

/// The second reference to one note is a number, and no markup makes the
/// reader look at it again and again.
#[test]
fn each_note_is_read_once() {
    let one =
        "<a style=\"mso-footnote-id:n\"><sup style=\"mso-special-character:footnote\">1</sup></a>";
    let list = "<div style=\"mso-element:footnote-list\">";
    let html = format!(
        "<p>{}</p>{}<div style=\"mso-element:footnote\" id=\"n\"><p>{}</p></div>{}",
        one.repeat(20_000),
        list.repeat(20_000),
        "text ".repeat(20_000),
        "</div>".repeat(20_000)
    );
    let started = std::time::Instant::now();
    let (blocks, adopted) = paste(&html, &doc(&[""]), PastePlace::Body);
    assert_eq!(references(&blocks).len(), 1);
    assert_eq!(adopted.notes.len(), 1);
    assert!(started.elapsed().as_secs() < 20, "{:?}", started.elapsed());
}

/// Issue #1145 — what the tables of one paste may add is one amount for the
/// text and all its notes: 40 notes with a merged table each were 40 times
/// 65,536 cells from 180 KB of markup.
#[test]
fn the_tables_of_all_notes_share_what_one_paste_may_add() {
    const NOTES: usize = 40;
    let merged = format!(
        "<table><tr>{}{}</table>",
        "<td rowspan=0>x".repeat(63),
        "<tr>".repeat(1_100)
    );
    let mut html = String::from("<p>");
    for i in 0..NOTES {
        html.push_str(&format!(
            "<a style=\"mso-footnote-id:n{i}\">\
             <sup style=\"mso-special-character:footnote\">1</sup></a>"
        ));
    }
    html.push_str("</p><div style=\"mso-element:footnote-list\">");
    for i in 0..NOTES {
        html.push_str(&format!(
            "<div style=\"mso-element:footnote\" id=\"n{i}\">{merged}</div>"
        ));
    }
    html.push_str("</div>");
    let (_, adopted) = paste(&html, &doc(&[""]), PastePlace::Body);
    assert_eq!(adopted.notes.len(), NOTES);
    let tables = adopted.notes.iter().flat_map(|n| &n.body);
    let rows = tables.filter_map(Block::as_table).flat_map(|t| &t.rows);
    let cells: usize = rows.map(|row| row.cells.len()).sum();
    assert_eq!(cells, NOTES * 63 + 65_536);
}
