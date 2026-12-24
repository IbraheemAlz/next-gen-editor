//! Issue #862 — content controls: the typed view, the changed bytes, where
//! a control is, and how text and controls travel together.

use super::*;
use crate::{RowSourceMarkup, TableCell, TableRow};

fn head(inner: &str) -> Vec<u8> {
    format!("<w:sdt><w:sdtPr>{inner}</w:sdtPr><w:sdtContent>").into_bytes()
}

fn control(inner: &str) -> ContentControl {
    ContentControl::parse(&head(inner)).expect("a control")
}

const CLOSE: &[u8] = b"</w:sdtContent></w:sdt>";

/// `text` with a run-level control `inner` around bytes `[s, e)`.
fn para(text: &str, s: u32, e: u32, inner: &str) -> Paragraph {
    let markers = vec![
        SourceMarker {
            at: s,
            xml: head(inner),
            role: MarkerRole::Open {
                id: 7,
                close_xml: CLOSE.to_vec(),
            },
            ..SourceMarker::default()
        },
        SourceMarker {
            at: e,
            xml: CLOSE.to_vec(),
            role: MarkerRole::Close { id: 7 },
            ..SourceMarker::default()
        },
    ];
    Paragraph {
        text: text.to_owned(),
        source_markup: Some(Box::new(SourceMarkup {
            text_len: text.len() as u32,
            markers,
            ..SourceMarkup::default()
        })),
        ..Paragraph::default()
    }
}

fn doc(p: Paragraph) -> DocumentTree {
    let mut d = DocumentTree::from_text("");
    d.blocks = [Block::Paragraph(p)].into_iter().collect();
    d
}

fn at(offset: u32) -> LogicalPos {
    LogicalPos::new(BlockPath::top(0), offset)
}

/// `(content, whole text)` of the first control.
fn content(d: &DocumentTree) -> (String, String) {
    let c = d.content_controls().into_iter().next().expect("a control");
    let p = d.paragraph_at_path(&c.start.path).expect("its paragraph");
    (
        p.text[c.start.offset as usize..c.end.offset as usize].to_owned(),
        p.text.clone(),
    )
}

#[test]
fn every_kind_is_read_from_its_opener() {
    let c = control(
        r#"<w:rPr><w:b/><w:color w:val="FF0000"/></w:rPr><w:alias w:val="A &amp; B"/><w:tag w:val="t&#x31;"/><w:id w:val="-12"/><w:lock w:val="sdtContentLocked"/><w:placeholder><w:docPart w:val="ABC"/></w:placeholder><w:showingPlcHdr/><w15:color w:val="C00000"/><w15:appearance w15:val="tags"/><w:temporary/><w:text w:multiLine="1"/>"#,
    );
    assert_eq!(c.kind, ControlKind::PlainText { multi_line: true });
    assert_eq!((c.title.as_str(), c.tag.as_str()), ("A & B", "t1"));
    assert_eq!(c.id, Some(-12));
    assert!(c.control_locked && c.content_locked && c.placeholder && c.temporary);
    assert_eq!(c.placeholder_part.as_deref(), Some("ABC"));
    assert_eq!(c.appearance, ControlAppearance::Tags);
    assert_eq!(
        c.color,
        Some([0xC0, 0, 0]),
        "not the run property's colour, which is one level deeper"
    );
    assert_eq!(
        c.run_props.as_deref(),
        Some(&b"<w:rPr><w:b/><w:color w:val=\"FF0000\"/></w:rPr>"[..])
    );

    assert_eq!(control("").kind, ControlKind::RichText);
    assert_eq!(control("<w:picture/>").kind, ControlKind::Picture);
    assert_eq!(
        control(r#"<w15:repeatingSection w15:sectionTitle="Row"/>"#).kind,
        ControlKind::RepeatingSection
    );
    assert_eq!(
        control("<w15:repeatingSectionItem/>").kind,
        ControlKind::RepeatingSectionItem
    );
    assert!(control("<w:group/>").content_locked, "a group is fixed");
    assert_eq!(
        control("<w:docPartObj/><w:text/>").kind,
        ControlKind::Other,
        "the first kind decides"
    );

    let boxed = control(
        r#"<w14:checkbox><w14:checked w14:val="1"/><w14:checkedState w14:val="00FE" w14:font="Wingdings"/><w14:uncheckedState w14:val="00A8" w14:font="Wingdings"/></w14:checkbox>"#,
    );
    let ControlKind::CheckBox { checked, on, off } = boxed.kind else {
        panic!("{:?}", boxed.kind)
    };
    assert!(checked);
    assert_eq!((on.code, on.font.as_str()), (0xFE, "Wingdings"));
    assert_eq!((off.code, off.font.as_str()), (0xA8, "Wingdings"));
    let ControlKind::CheckBox { checked, on, off } = control("<w14:checkbox/>").kind else {
        panic!()
    };
    assert!(!checked);
    assert_eq!((on.code, off.code), (0x2612, 0x2610), "Word's defaults");
    assert_eq!(on.font, "MS Gothic");

    let ControlKind::ComboBox { items } = control(
        r#"<w:comboBox><w:listItem w:displayText="Red" w:value="r"/><w:listItem w:value="g"/></w:comboBox>"#,
    )
    .kind
    else {
        panic!()
    };
    assert_eq!(
        items,
        [
            ListEntry {
                display: "Red".into(),
                value: "r".into()
            },
            ListEntry {
                display: "g".into(),
                value: "g".into()
            }
        ]
    );

    let ControlKind::Date(date) = control(
        r#"<w:date w:fullDate="2026-12-24T00:00:00Z"><w:dateFormat w:val="dd/MM/yyyy"/><w:lid w:val="ar-SA"/><w:calendar w:val="hijri"/></w:date>"#,
    )
    .kind
    else {
        panic!()
    };
    assert_eq!(date.full_date, Some((2026, 12, 24)));
    assert_eq!(date.format, "dd/MM/yyyy");
    assert_eq!(date.language, "ar-SA");
    assert_eq!(date.calendar, DateCalendar::Hijri);
}

#[test]
fn other_wrappers_are_no_controls() {
    for xml in [
        &b"<w:sdtContent>"[..],
        b"<w:smartTag w:element=\"x\">",
        b"<mc:AlternateContent><mc:Choice Requires=\"wps\">",
        b"",
    ] {
        assert_eq!(ContentControl::parse(xml), None);
    }
    /* Malformed heads answer something, never a panic. */
    for xml in [
        &b"<w:sdt>"[..],
        b"<w:sdt",
        b"<w:sdt ><w:sdtPr><w:lock w:val=",
        b"<w:sdt><w:sdtPr/><w:sdtContent>",
        b"<w:sdt><!-- <w:sdtPr> --><w:sdtPr><w:text/></w:sdtPr>",
        b"<w:sdt><w:sdtPr><w:date w:fullDate='2026-02-31T00:00:00Z'/></w:sdtPr>",
    ] {
        let _ = ContentControl::parse(xml);
        let _ = with_checked(xml, true);
        let _ = with_placeholder_flag(xml, true);
        let _ = with_full_date(xml, Some((2026, 1, 1)));
    }
}

#[test]
fn a_changed_value_rewrites_only_its_own_bytes() {
    let s = |v: Option<Vec<u8>>| String::from_utf8(v.expect("patched")).unwrap();
    let open = head(
        r#"<w:id w:val="1"/><w14:checkbox><w14:checked w14:val="0"/><w14:checkedState w14:val="2612" w14:font="MS Gothic"/></w14:checkbox>"#,
    );
    let on = s(with_checked(&open, true));
    assert_eq!(
        on,
        String::from_utf8(open.clone())
            .unwrap()
            .replace(r#"checked w14:val="0""#, r#"checked w14:val="1""#)
    );
    assert_eq!(with_checked(on.as_bytes(), false), Some(open));
    assert_eq!(
        s(with_checked(&head("<w14:checkbox/>"), true)),
        r#"<w:sdt><w:sdtPr><w14:checkbox><w14:checked w14:val="1"/></w14:checkbox></w:sdtPr><w:sdtContent>"#
    );
    assert_eq!(with_checked(&head("<w:text/>"), true), None);

    let dated = head(
        r#"<w:date w:fullDate="2020-01-02T00:00:00Z"><w:dateFormat w:val="M/d/yyyy"/></w:date>"#,
    );
    assert_eq!(
        s(with_full_date(&dated, Some((2026, 12, 24)))),
        String::from_utf8(dated.clone())
            .unwrap()
            .replace("2020-01-02", "2026-12-24")
    );
    assert_eq!(
        s(with_full_date(&dated, None)),
        String::from_utf8(dated.clone())
            .unwrap()
            .replace(r#" w:fullDate="2020-01-02T00:00:00Z""#, "")
    );
    assert_eq!(
        s(with_full_date(&head("<w:date/>"), Some((2026, 1, 2)))),
        r#"<w:sdt><w:sdtPr><w:date w:fullDate="2026-01-02T00:00:00Z"/></w:sdtPr><w:sdtContent>"#
    );

    let list =
        head(r#"<w:dropDownList w:lastValue="a"><w:listItem w:value="b"/></w:dropDownList>"#);
    assert!(s(with_last_value(&list, "x\"<y")).contains(r#"w:lastValue="x&quot;&lt;y""#));
    assert_eq!(
        with_last_value(&head("<w:dropDownList/>"), "b"),
        None,
        "Word for the web writes none"
    );

    let plain = head(r#"<w:alias w:val="T"/><w:id w:val="3"/><w:text/>"#);
    let shown = s(with_placeholder_flag(&plain, true));
    assert_eq!(
        shown,
        r#"<w:sdt><w:sdtPr><w:alias w:val="T"/><w:id w:val="3"/><w:showingPlcHdr/><w:text/></w:sdtPr><w:sdtContent>"#
    );
    assert_eq!(with_placeholder_flag(shown.as_bytes(), false), Some(plain));
    assert_eq!(
        s(with_placeholder_flag(b"<w:sdt><w:sdtContent>", true)),
        "<w:sdt><w:sdtPr><w:showingPlcHdr/></w:sdtPr><w:sdtContent>"
    );
}

#[test]
fn a_control_is_found_at_every_level() {
    let run = para("ab[xy]cd", 3, 5, "<w:text/>");
    let d = doc(run);
    for (o, inside) in [(2, false), (3, true), (4, true), (5, true), (6, false)] {
        assert_eq!(
            !d.content_controls_at(&at(o), &at(o)).is_empty(),
            inside,
            "offset {o}"
        );
    }

    /* A block-level control around two paragraphs, a run-level one inside. */
    let mut first = para("one box", 4, 7, "<w14:checkbox/>");
    first.body_xml = Some(Box::new(BodyPassthrough {
        before: vec![BodyFragment::Open {
            id: 1,
            open_xml: head(r#"<w:alias w:val="Block"/>"#),
            close_xml: CLOSE.to_vec(),
        }],
        ..BodyPassthrough::default()
    }));
    let second = Paragraph {
        text: "two".into(),
        body_xml: Some(Box::new(BodyPassthrough {
            after: vec![BodyFragment::Close { id: 1 }],
            ..BodyPassthrough::default()
        })),
        ..Paragraph::default()
    };
    let mut d = doc(first);
    d.blocks.push_back(Block::Paragraph(second));
    d.blocks.push_back(Block::Paragraph(Paragraph::default()));
    let inner = d.content_controls_at(&at(5), &at(5));
    assert_eq!(inner.len(), 2);
    assert!(matches!(
        inner[0].control.kind,
        ControlKind::CheckBox { .. }
    ));
    assert_eq!(inner[1].control.title, "Block");
    assert_eq!(inner[1].start, at(0));
    assert_eq!(inner[1].end, LogicalPos::new(BlockPath::top(1), 3));
    let after = LogicalPos::new(BlockPath::top(2), 0);
    assert!(d.content_controls_at(&after, &after).is_empty());

    /* A row-level control. */
    let cell = |t: &str| TableCell {
        blocks: vec![Block::Paragraph(Paragraph {
            text: t.into(),
            ..Paragraph::default()
        })],
        ..TableCell::default()
    };
    let table = Table {
        rows: vec![TableRow {
            cells: vec![cell("L"), cell("R")],
            source_markup: Some(Box::new(RowSourceMarkup {
                body_xml: Some(Box::new(BodyPassthrough {
                    before: vec![BodyFragment::Open {
                        id: 9,
                        open_xml: head(r#"<w:alias w:val="Row"/>"#),
                        close_xml: CLOSE.to_vec(),
                    }],
                    after: vec![BodyFragment::Close { id: 9 }],
                    ..BodyPassthrough::default()
                })),
                ..RowSourceMarkup::default()
            })),
            ..TableRow::default()
        }]
        .into(),
        ..Table::default()
    };
    let mut d = DocumentTree::from_text("");
    d.blocks = [Block::Table(table)].into_iter().collect();
    let c = &d.content_controls()[0];
    assert_eq!(c.control.title, "Row");
    assert_eq!(c.start.path.steps.len(), 3);
    assert_ne!(c.start.path, c.end.path, "from the first to the last cell");
}

#[test]
fn text_typed_at_the_end_of_a_control_goes_where_word_puts_it() {
    /* A text control goes on; text behind a check box, a list, locked
    content or a placeholder is the paragraph's. */
    for (inner, inside) in [
        ("<w:text/>", true),
        ("<w:date/>", true),
        ("<w:comboBox/>", true),
        ("<w14:checkbox/>", false),
        ("<w:dropDownList/>", false),
        ("<w:lock w:val=\"contentLocked\"/>", false),
        ("<w:lock w:val=\"sdtLocked\"/>", true),
        ("<w:showingPlcHdr/><w:text/>", false),
    ] {
        let d = doc(para("ab[xy]cd", 3, 5, inner)).insert_text(at(5), "Q");
        assert_eq!(
            content(&d).0,
            if inside { "xyQ" } else { "xy" },
            "typed behind {inner}"
        );
        /* In front of the control it always stays outside. */
        let d = doc(para("ab[xy]cd", 3, 5, inner)).insert_text(at(3), "Q");
        assert_eq!(content(&d).0, "xy", "typed in front of {inner}");
    }
    /* An empty control takes the text in. */
    let d = doc(para("ab[]cd", 3, 3, "<w:text/>")).insert_text(at(3), "Q");
    assert_eq!(content(&d), ("Q".into(), "ab[Q]cd".into()));
    let d = doc(para("ab[]cd", 3, 3, "<w14:checkbox/>")).insert_text(at(3), "Q");
    assert_eq!(content(&d).0, "");
}

#[test]
fn deleting_past_a_control_takes_it_along() {
    let delete = |inner: &str, s: u32, e: u32| {
        let p = para("ab[xy]cd", 3, 5, inner).delete_text(s, e);
        (p.text.clone(), doc(p).content_controls().len())
    };
    assert_eq!(delete("<w:text/>", 3, 5), ("ab[]cd".into(), 1), "emptied");
    assert_eq!(delete("<w:text/>", 4, 6), ("ab[xcd".into(), 1), "one end");
    assert_eq!(delete("<w:text/>", 2, 5), ("ab]cd".into(), 0), "and more");
    assert_eq!(delete("<w:text/>", 3, 6), ("ab[cd".into(), 0));
    assert_eq!(
        delete("<w:showingPlcHdr/><w:text/>", 3, 5),
        ("ab[]cd".into(), 0),
        "a placeholder is the control"
    );
    assert_eq!(delete("<w14:checkbox/>", 3, 5), ("ab[]cd".into(), 0));
}

#[test]
fn filling_a_control_keeps_the_pair_around_the_new_content() {
    let style = SpanStyle {
        bold: Some(true),
        ..SpanStyle::default()
    };
    let d = doc(para("ab[pl]cd", 3, 5, "<w:showingPlcHdr/><w:text/>"));
    let c = d.content_controls().remove(0);
    let (filled, s, e) = d
        .with_control_content(
            &c,
            &ControlContent {
                text: "long text".into(),
                style: style.clone(),
                symbol: None,
            },
            |xml| with_placeholder_flag(xml, false),
        )
        .expect("filled");
    assert_eq!((s.offset, e.offset), (3, 12));
    assert_eq!(
        content(&filled),
        ("long text".into(), "ab[long text]cd".into())
    );
    let c = filled.content_controls().remove(0);
    assert!(!c.control.placeholder);
    assert_eq!(
        c.placeholder_text.as_deref(),
        Some("pl"),
        "kept for the day the control is emptied"
    );
    let p = filled.paragraph_at_path(&BlockPath::top(0)).unwrap();
    assert_eq!(p.style_at(5), style);
    assert_eq!(p.style_at(2), SpanStyle::default());
    assert!(p.dirty);

    /* Emptied, and filled again from empty. */
    let empty = doc(para("ab[]cd", 3, 3, "<w14:checkbox/>"));
    let c = empty.content_controls().remove(0);
    let (sym, ..) = empty
        .with_control_content(
            &c,
            &ControlContent {
                text: String::new(),
                style: SpanStyle::default(),
                symbol: Some(("Wingdings".into(), 0xF0FE)),
            },
            |xml| with_checked(xml, true),
        )
        .expect("filled");
    assert_eq!(content(&sym).0, "\u{FFFC}");
    let p = sym.paragraph_at_path(&BlockPath::top(0)).unwrap();
    assert_eq!(p.inline_objects.len(), 1);
    assert_eq!(
        p.inline_objects[0].kind,
        InlineKind::Symbol {
            font: "Wingdings".into(),
            char: "F0FE".into()
        }
    );
    /* The symbol replaced by the other state's: one object, not two. */
    let c = sym.content_controls().remove(0);
    let (off, ..) = sym
        .with_control_content(
            &c,
            &ControlContent {
                text: String::new(),
                style: SpanStyle::default(),
                symbol: Some(("Wingdings".into(), 0xF0A8)),
            },
            |xml| with_checked(xml, false),
        )
        .expect("filled");
    let p = off.paragraph_at_path(&BlockPath::top(0)).unwrap();
    assert_eq!(p.inline_objects.len(), 1);
    assert!(matches!(&p.inline_objects[0].kind, InlineKind::Symbol { char, .. } if char == "F0A8"));
    assert_eq!(content(&off).0, "\u{FFFC}");
}

#[test]
fn locks_say_why() {
    use ControlRefusal::*;
    let ask = |inner: &str, s: u32, e: u32, inserts: bool| {
        doc(para("ab[xyz]cd", 3, 6, inner)).control_refusal(&at(s), &at(e), inserts)
    };
    let content_locked = r#"<w:lock w:val="contentLocked"/><w:text/>"#;
    assert_eq!(ask(content_locked, 4, 4, true), Some(ContentLocked));
    assert_eq!(ask(content_locked, 6, 6, true), None, "behind it");
    assert_eq!(ask(content_locked, 3, 3, true), None, "in front of it");
    assert_eq!(ask(content_locked, 4, 5, false), Some(ContentLocked));
    assert_eq!(ask(content_locked, 5, 8, false), Some(ContentLocked));
    assert_eq!(ask(content_locked, 2, 8, false), None, "as a whole it goes");

    let control_locked = r#"<w:lock w:val="sdtLocked"/><w:text/>"#;
    assert_eq!(ask(control_locked, 4, 5, false), None, "content is free");
    assert_eq!(ask(control_locked, 3, 6, false), None, "and can be emptied");
    assert_eq!(ask(control_locked, 2, 8, false), Some(ControlLocked));
    assert_eq!(
        ask(
            r#"<w:lock w:val="sdtLocked"/><w:showingPlcHdr/><w:text/>"#,
            3,
            6,
            false
        ),
        Some(ControlLocked),
        "deleting the placeholder is deleting the control"
    );

    assert_eq!(ask("<w:dropDownList/>", 4, 4, true), Some(ChooseFromList));
    assert_eq!(ask("<w:dropDownList/>", 3, 6, true), Some(ChooseFromList));
    assert_eq!(ask("<w:dropDownList/>", 3, 6, false), None, "emptied");
    assert_eq!(ask("<w14:checkbox/>", 3, 6, true), Some(NoTyping));
    assert_eq!(ask("<w:text/>", 4, 4, true), None);
}

#[test]
fn a_selection_covers_a_placeholder_whole() {
    let d = doc(para("ab[xyz]cd", 3, 6, "<w:showingPlcHdr/><w:text/>"));
    assert_eq!(
        d.widen_over_placeholders(&at(4), &at(4)),
        Some((at(3), at(6)))
    );
    assert_eq!(
        d.widen_over_placeholders(&at(1), &at(5)),
        Some((at(1), at(6)))
    );
    assert_eq!(
        d.widen_over_placeholders(&at(5), &at(8)),
        Some((at(3), at(8)))
    );
    for (s, e) in [(3, 3), (6, 6), (3, 6), (0, 9), (0, 2)] {
        assert_eq!(d.widen_over_placeholders(&at(s), &at(e)), None, "{s}..{e}");
    }
    assert!(d.placeholder_at(&at(3), &at(6)).is_some());
    assert!(d.placeholder_at(&at(3), &at(5)).is_none());
    let filled = doc(para("ab[xyz]cd", 3, 6, "<w:text/>"));
    assert_eq!(filled.widen_over_placeholders(&at(4), &at(4)), None);
}

#[test]
fn a_control_can_be_unwrapped() {
    let d = doc(para("ab[xy]cd", 3, 5, "<w:temporary/><w:text/>"));
    let c = d.content_controls().remove(0);
    let out = d.without_control(&c).expect("unwrapped");
    assert!(out.content_controls().is_empty());
    let p = out.paragraph_at_path(&BlockPath::top(0)).unwrap();
    assert_eq!(p.text, "ab[xy]cd");
    assert!(p.source_markup.as_deref().unwrap().markers.is_empty());
}

/// Sorting the rows of a table in a repeating section: the section stays
/// around all of them, each item goes with its row.
#[test]
fn a_sort_keeps_the_section_around_its_rows() {
    let opener =
        |kind: &str| format!("<w:sdt><w:sdtPr><w15:{kind}/></w:sdtPr><w:sdtContent>").into_bytes();
    let open = |id: u32, kind: &str| BodyFragment::Open {
        id,
        open_xml: opener(kind),
        close_xml: b"</w:sdtContent></w:sdt>".to_vec(),
    };
    let names = ["b", "c", "a"];
    let last = names.len() - 1;
    let rows = names.iter().enumerate().map(|(i, name)| {
        let item = 10 + i as u32;
        let mut around = BodyPassthrough::default();
        if i == 0 {
            around.before.push(open(1, "repeatingSection"));
        }
        around.before.push(open(item, "repeatingSectionItem"));
        around.after.push(BodyFragment::Close { id: item });
        if i == last {
            around.after.push(BodyFragment::Close { id: 1 });
        }
        TableRow {
            cells: vec![TableCell {
                blocks: vec![Block::Paragraph(Paragraph {
                    text: (*name).into(),
                    ..Default::default()
                })],
                ..Default::default()
            }],
            source_markup: Some(Box::new(RowSourceMarkup {
                body_xml: Some(Box::new(around)),
                ..Default::default()
            })),
            ..Default::default()
        }
    });
    let table = Table {
        grid: vec![2000],
        rows: rows.collect(),
        ..Default::default()
    };
    let doc = DocumentTree {
        blocks: vec![Block::Table(table)].into(),
        ..Default::default()
    };
    let shape = |doc: &DocumentTree| -> Vec<(bool, u32, u32)> {
        let row = |at: &LogicalPos| match at.path.steps[1] {
            PathStep::Cell { row, .. } => row,
            _ => panic!("{at:?}"),
        };
        let of = |c: PlacedControl| {
            let section = c.control.kind == ControlKind::RepeatingSection;
            (section, row(&c.start), row(&c.end))
        };
        doc.content_controls().into_iter().map(of).collect()
    };
    let want = vec![(true, 0, 2), (false, 0, 0), (false, 1, 1), (false, 2, 2)];
    assert_eq!(shape(&doc), want);
    let path = BlockPath {
        steps: vec![PathStep::Block(0)],
    };
    let sorted = doc
        .try_sort_rows(&path, (0, 2), &[crate::SortKey::default()], false)
        .expect("sortable")
        .expect("another order");
    assert_eq!(shape(&sorted), want);
    assert_eq!(sorted.to_plain_text().replace(['\n', '\t'], ""), "abc");
}

/// Random blocks with controls around blocks, rows, cells and text, some of
/// them without an end; tables in cells down to `depth`.
struct Nested(u64, u32);

impl Nested {
    fn below(&mut self, n: usize) -> usize {
        self.0 ^= self.0 >> 12;
        self.0 ^= self.0 << 25;
        self.0 ^= self.0 >> 27;
        (self.0.wrapping_mul(0x2545_F491_4F6C_DD1D) >> 33) as usize % n
    }

    /// Markup for `n` neighbours: controls around some runs of them.
    fn around(&mut self, n: usize) -> Vec<Option<Box<BodyPassthrough>>> {
        let mut out = vec![BodyPassthrough::default(); n];
        for _ in 0..self.below(3) {
            let first = self.below(n);
            let last = first + self.below(n - first);
            self.1 += 1;
            let id = self.1;
            out[first].before.push(BodyFragment::Open {
                id,
                open_xml: head(&format!(r#"<w:alias w:val="{id}"/>"#)),
                close_xml: CLOSE.to_vec(),
            });
            if self.below(5) > 0 {
                out[last].after.insert(0, BodyFragment::Close { id });
            }
        }
        let some = |b: BodyPassthrough| !(b.before.is_empty() && b.after.is_empty());
        out.into_iter()
            .map(|b| some(b.clone()).then(|| Box::new(b)))
            .collect()
    }

    fn blocks(&mut self, depth: usize) -> Vec<Block> {
        let n = 1 + self.below(4);
        let around = self.around(n);
        let block = |around| match self.below(3) {
            0 if depth > 0 => Block::Table(Table {
                body_xml: around,
                ..self.table(depth - 1)
            }),
            1 => Block::Paragraph(Paragraph {
                text: "plain".into(),
                body_xml: around,
                ..Default::default()
            }),
            _ => {
                let from = self.below(4) as u32;
                let to = from + self.below(4) as u32;
                Block::Paragraph(Paragraph {
                    body_xml: around,
                    ..para("ab cd ef", from, to, "<w:text/>")
                })
            }
        };
        around.into_iter().map(block).collect()
    }

    fn table(&mut self, depth: usize) -> Table {
        let n = 1 + self.below(3);
        let around = self.around(n);
        let row = |body_xml| {
            let n = 1 + self.below(3);
            let around = self.around(n);
            let cell = |body_xml| TableCell {
                blocks: self.blocks(depth),
                source_markup: Some(Box::new(crate::CellSourceMarkup {
                    body_xml,
                    ..Default::default()
                })),
                ..Default::default()
            };
            TableRow {
                cells: around.into_iter().map(cell).collect(),
                source_markup: Some(Box::new(RowSourceMarkup {
                    body_xml,
                    ..Default::default()
                })),
                ..Default::default()
            }
        };
        Table {
            rows: around.into_iter().map(row).collect(),
            ..Default::default()
        }
    }
}

/// Issue #1144 — a key finds the controls at its place without reading the
/// cells of the other tables: the same ones as a walk over everything.
#[test]
fn a_place_finds_its_controls_without_the_other_tables() {
    let mut touching = 0;
    for seed in 1..60 {
        let mut make = Nested(seed * 0x9E37_79B9, 0);
        let mut d = DocumentTree::from_text("");
        d.blocks = (0..4).flat_map(|_| make.blocks(2)).collect();
        let mut places = Vec::new();
        crate::nesting::for_each_paragraph_nested(&d.blocks, &mut |path, p| {
            for offset in [0, 3, p.text.len() as u32] {
                places.push(LogicalPos::new(path.clone(), offset));
            }
        });
        let mut all = Vec::new();
        walk(d.blocks.iter(), Reach::default(), &mut Vec::new(), &mut all);
        for case in 0..60 {
            let a = make.below(places.len());
            let b = [a, make.below(places.len())][case % 2];
            let (start, end) = (&places[a.min(b)], &places[a.max(b)]);
            let place = |f: &Found<'_>| (f.start.clone(), f.end.clone(), f.xml.to_vec());
            let want: Vec<_> = all
                .iter()
                .filter(|f| at_or_before(&f.start, end) && at_or_before(start, &f.end))
                .map(place)
                .collect();
            let near: Vec<_> = d.controls_touching(start, end).iter().map(place).collect();
            assert_eq!(near, want, "seed {seed}: {start:?} to {end:?}");
            touching += want.len();
        }
    }
    assert!(touching > 1_000, "{touching}");

    let mut d = DocumentTree::from_text("body");
    for i in 0..30 {
        d = d.insert_table(BlockPath::top(i), 3, 3);
    }
    let read = |path: BlockPath| {
        TABLES_READ.set(0);
        let at = LogicalPos::new(path, 0);
        assert!(d.content_controls_at(&at, &at).is_empty());
        assert!(d.widen_over_placeholders(&at, &at).is_none());
        assert!(d.control_refusal(&at, &at, true).is_none());
        TABLES_READ.get()
    };
    let is_table = |i: &u32| d.blocks[*i as usize].as_table().is_some();
    let mut places = 0..d.blocks.len() as u32;
    let table = places.find(is_table).expect("a table");
    let mut places = 0..d.blocks.len() as u32;
    let text = places.find(|i| !is_table(i)).expect("a paragraph");
    assert_eq!(read(BlockPath::top(text)), 0);
    let mut cell = BlockPath::top(table);
    cell.steps.push(PathStep::Cell { row: 1, col: 1 });
    cell.steps.push(PathStep::Block(0));
    assert_eq!(read(cell), 3, "its own table, once for each question");
}
