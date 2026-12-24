use super::*;
use crate::numbering::ListSynthesisKind;
use crate::{ChapterSeparator, InChapter, PageNumType};
use crate::{Field, LogicalPos, ParagraphStyle, ReferenceEnv, SpanStyle, StyleRun};

fn at(block: usize, offset: u32) -> LogicalPos {
    LogicalPos::new(BlockPath::top(block as u32), offset)
}

/// Paragraphs, each in a style or in none.
fn doc_of(texts: &[(&str, &str)]) -> DocumentTree {
    let mut doc = DocumentTree::from_paragraphs(texts.iter().map(|(_, t)| (*t).to_owned()));
    for (b, (style, _)) in texts.iter().enumerate().filter(|(_, (s, _))| !s.is_empty()) {
        let style = Some((*style).to_owned());
        doc = doc.set_paragraph_style(at(b, 0), at(b, 0), style);
    }
    doc
}

fn field(p: &mut Paragraph, code: &str, shown: &str) {
    let start = p.text.len() as u32;
    p.text.push_str(shown);
    p.fields.push(Field {
        start,
        end: p.text.len() as u32,
        instruction: code.to_owned(),
        span: None,
        source: None,
    });
}

/// `doc` with the field `code` behind the text of block `b`.
fn with_field(doc: &DocumentTree, b: usize, code: &str) -> DocumentTree {
    let path = BlockPath::top(b as u32);
    doc.with_paragraph(&path, |p| field(p, code, "?"))
        .expect("a paragraph")
}

/// What the field in block `b` shows once the fields are updated.
fn updated(doc: &DocumentTree, b: usize) -> String {
    let env = ReferenceEnv::default();
    let doc = doc
        .updated_references(&env, None)
        .unwrap_or_else(|| doc.clone());
    let again = doc.updated_references(&env, None);
    assert!(again.is_none(), "a second update has nothing to do");
    let p = doc
        .paragraph_at_path(&BlockPath::top(b as u32))
        .expect("it");
    let f = &p.fields[0];
    p.text[f.start as usize..f.end as usize].to_owned()
}

fn asked(doc: &DocumentTree) -> Option<StyledTexts> {
    StyledTexts::of_pages(doc, &doc.effective_sections())
}

fn code(text: &str) -> StyleRef {
    StyleRef::of(&FieldInstruction::parse(text)).expect("a code we know")
}

#[test]
fn in_the_text_the_nearest_one_in_front_counts_else_the_first_one_behind() {
    let doc = doc_of(&[
        ("", "a "),
        ("Heading1", "One"),
        ("", "b "),
        ("Heading2", "One a"),
        ("Heading1", "Two"),
        ("", "c "),
    ]);
    let shows = |b, code: &str| updated(&with_field(&doc, b, code), b);
    assert_eq!(shows(0, "STYLEREF \"Heading 1\""), "One");
    assert_eq!(shows(2, "STYLEREF \"heading 1\" \\* MERGEFORMAT"), "One");
    assert_eq!(shows(5, "STYLEREF 1"), "Two");
    assert_eq!(shows(5, "STYLEREF 2"), "One a");
    assert_eq!(shows(5, "STYLEREF \"Heading 3\""), NO_TEXT);
    assert_eq!(shows(5, "STYLEREF 1 \\p"), "above");
    assert_eq!(shows(0, "STYLEREF 1 \\p"), "below");
    assert_eq!(shows(5, "STYLEREF 1 \\* Upper"), "TWO");
    assert_eq!(
        shows(3, "STYLEREF 1"),
        "One",
        "a heading may say its chapter"
    );
    /* Not ours to answer: the stored text stays. */
    assert_eq!(shows(5, "STYLEREF \"No such style\""), "?");
    assert_eq!(shows(5, "STYLEREF 1 \\x"), "?");
}

#[test]
fn a_heading_is_found_by_its_name_in_the_language_of_the_author() {
    for name in [
        "Überschrift 1",
        "العنوان 1",
        "عنوان ١",
        "Titre 1",
        "Heading 1,h1",
    ] {
        let doc = doc_of(&[("Heading1", "One"), ("", "")]);
        let doc = with_field(&doc, 1, &format!("STYLEREF \"{name}\""));
        assert_eq!(updated(&doc, 1), "One", "{name}");
    }
    /* A style of the document wins, whatever it is called. */
    let mut doc = doc_of(&[("Heading1", "One"), ("own", "Mine"), ("", "")]);
    let own = ParagraphStyle {
        id: "own".into(),
        name: "Titre 1".into(),
        ..Default::default()
    };
    doc.styles.insert("own".into(), own);
    let doc = with_field(&doc, 2, "STYLEREF \"titre 1\"");
    assert_eq!(updated(&doc, 2), "Mine");
}

/// Three chapters, numbered `Chapter 1:`, the second with two sections `2.1`.
fn numbered_chapters() -> DocumentTree {
    let doc = doc_of(&[
        ("Heading1", "One"),
        ("Heading1", "Two"),
        ("Heading2", "Section a"),
        ("Heading2", "Section b"),
        ("Heading1", "Three"),
        ("", "end "),
        ("Heading1", "No number"),
        ("", "last "),
    ]);
    let mut doc = doc.toggle_list_on_range(at(0, 0), at(4, 0), ListSynthesisKind::Number);
    let numbering = Arc::make_mut(&mut doc.numbering);
    for def in numbering.abstract_nums.values_mut() {
        def.levels[0].lvl_text = "Chapter %1:".into();
        def.levels[1].lvl_text = "%1.%2".into();
        def.levels[1].num_fmt = crate::numbering::NumFmt::Decimal;
    }
    doc.change_list_level_on_range(at(2, 0), at(3, 0), 1)
}

#[test]
fn a_number_is_said_as_it_stands_or_by_its_numerals_alone() {
    let doc = numbered_chapters();
    let marker = |b| {
        let p = doc.paragraph_at_path(&BlockPath::top(b)).expect("it");
        p.resolved_marker.clone().unwrap_or_default()
    };
    assert_eq!((marker(1).trim(), marker(3).trim()), ("Chapter 2:", "2.2"));
    let shows = |code: &str| updated(&with_field(&doc, 5, code), 5);
    assert_eq!(shows("STYLEREF 1 \\n"), "Chapter 3:");
    assert_eq!(shows("STYLEREF 1 \\n \\t"), "3");
    assert_eq!(shows("STYLEREF 1 \\s"), "3");
    assert_eq!(shows("STYLEREF 2 \\s"), "2.2");
    assert_eq!(shows("STYLEREF 2 \\w"), "2.2");
    let last = with_field(&doc, 7, "STYLEREF 1 \\s");
    assert_eq!(updated(&last, 7), "0", "Word's number of a plain heading");
}

/// `doc` with a header of the fields `codes`.
fn with_header(mut doc: DocumentTree, codes: &[&str]) -> DocumentTree {
    let mut p = Paragraph::default();
    for code in codes {
        field(&mut p, code, "?");
    }
    doc.headers.insert("rId1".into(), vec![Block::Paragraph(p)]);
    doc
}

#[test]
fn the_headers_say_what_is_asked_and_the_texts_are_found_once() {
    let codes = [
        "STYLEREF 1",
        "STYLEREF 1 \\l",
        "STYLEREF 1 \\n",
        "STYLEREF \"Nobody's\"",
    ];
    let doc = with_header(numbered_chapters(), &codes);
    let texts = asked(&doc).expect("a header asks");
    assert_eq!(texts.codes().len(), 3, "an unknown style is not answered");
    let first = code("STYLEREF 1");
    let found = |c: &StyleRef| {
        let all = 0..texts.texts(c).len();
        all.map(|i| texts.value(c, Some(i), &doc).to_string())
            .collect::<Vec<_>>()
    };
    assert_eq!(found(&first), ["One", "Two", "Three", "No number"]);
    assert_eq!(
        found(&code("STYLEREF 1 \\n")),
        ["Chapter 1:", "Chapter 2:", "Chapter 3:", "0"]
    );
    assert_eq!(&*texts.value(&first, None, &doc), NO_TEXT);
    assert!(asked(&numbered_chapters()).is_none());
}

/// Issue #1194 — the pages of a section counted under the headings of `level`.
fn counted(level: u8) -> PageNumType {
    let separator = ChapterSeparator::Hyphen;
    PageNumType {
        chapter: Some(InChapter { level, separator }),
        ..PageNumType::default()
    }
}

/// `doc` with a section of its own up to block `b`, which counts like that.
fn with_section(doc: &DocumentTree, b: u32, page_num: PageNumType) -> DocumentTree {
    let props = crate::SectionProps {
        page_num,
        ..doc.body_section.clone()
    };
    doc.with_paragraph(&BlockPath::top(b), |p| {
        p.section_end = Some(Box::new(props))
    })
    .expect("a paragraph")
}

#[test]
fn pages_are_counted_under_the_headings_a_section_names() {
    let mut doc = numbered_chapters();
    doc.body_section.page_num = counted(2);
    let doc = with_section(&doc, 1, counted(1));
    let doc = with_section(&doc, 2, PageNumType::default());
    let doc = with_section(&doc, 3, counted(200));
    let texts = asked(&doc).expect("a section asks");
    let found: Vec<_> = texts
        .chapters()
        .map(|(level, all)| {
            (
                level,
                all.iter().map(StyledText::number).collect::<Vec<_>>(),
            )
        })
        .collect();
    let said = |all: &[&str]| all.iter().map(|n| Some(n.to_string())).collect::<Vec<_>>();
    let mut first = said(&["1", "2", "3"]);
    first.push(None);
    assert_eq!(found, [(1, first), (2, said(&["2.1", "2.2"]))]);
}

#[test]
fn a_changed_document_is_read_where_it_changed() {
    let mut doc = with_header(numbered_chapters(), &["STYLEREF 1", "STYLEREF 2 \\n"]);
    doc.body_section.page_num = counted(1);
    let doc = doc;
    let then = asked(&doc).expect("a header asks");
    let edits = [
        doc.insert_text(at(1, 0), "Chapter "),
        doc.insert_text(at(5, 0), "text "),
        doc.insert_text(at(7, 0), "text "),
        doc.set_paragraph_style(at(0, 0), at(1, 0), None),
        doc.set_paragraph_style(at(5, 0), at(7, 0), Some("Heading2".into())),
        doc.split_paragraph(at(1, 2)),
        doc.split_paragraph(at(5, 2)),
        doc.delete_range(at(1, 1), at(3, 2)),
        doc.delete_range(at(4, 0), at(6, 1)),
        doc.delete_range(at(0, 0), at(7, 5)),
        with_section(&doc, 5, counted(1)),
        with_section(&doc, 5, counted(2)),
    ];
    for (i, now) in edits.iter().enumerate() {
        let same = |(a, b): &(&Arc<Block>, &Arc<Block>)| Arc::ptr_eq(a, b);
        let (a, b) = (&doc.blocks, &now.blocks);
        let front = a.iter_shared().zip(b.iter_shared()).take_while(same);
        let back = a.iter_shared().rev().zip(b.iter_shared().rev());
        let ends = (front.count(), back.take_while(same).count());
        let made = then.of_changed(now, &now.effective_sections(), a.len(), ends);
        assert_eq!(made, asked(now), "edit {i}, {ends:?}");
    }
}

#[test]
fn words_in_a_character_style_are_texts_of_their_own() {
    let mut doc = doc_of(&[("", "abate: to lessen"), ("", "abbey: a house")]);
    let style = crate::CharacterStyle {
        id: "Entry".into(),
        name: "Dictionary Entry".into(),
        ..Default::default()
    };
    doc.char_styles.insert("Entry".into(), style);
    let entry = |p: &mut Paragraph| {
        let style = SpanStyle {
            char_style: Some("Entry".into()),
            ..Default::default()
        };
        for (start, end) in [(0, 2), (2, 5)] {
            let style = style.clone();
            p.spans.push(StyleRun { start, end, style });
        }
    };
    for b in 0..2 {
        doc = doc
            .with_paragraph(&BlockPath::top(b), entry)
            .expect("a paragraph");
    }
    let doc = with_header(doc, &["STYLEREF \"Dictionary Entry\""]);
    let texts = asked(&doc).expect("a header asks");
    let asked = code("STYLEREF \"Dictionary Entry\"");
    let found: Vec<_> = texts
        .texts(&asked)
        .iter()
        .map(|t| (&*t.text, t.part))
        .collect();
    assert_eq!(found, [("abate", Some((0, 5))), ("abbey", Some((0, 5)))]);
}

#[test]
fn what_nobody_sees_is_no_title() {
    let doc = doc_of(&[("Heading1", "One"), ("Heading1", " "), ("", "text ")]);
    assert_eq!(updated(&with_field(&doc, 2, "STYLEREF 1"), 2), "One");
    let doc = doc
        .with_paragraph(&BlockPath::top(0), |p| {
            let style = SpanStyle {
                vanish: Some(true),
                ..Default::default()
            };
            p.spans = vec![StyleRun {
                start: 0,
                end: 3,
                style,
            }];
        })
        .expect("a paragraph");
    assert_eq!(updated(&with_field(&doc, 2, "STYLEREF 1"), 2), NO_TEXT);
}

/// Issue #1414 — each spelling of a name has a list of all texts of the style.
#[test]
fn many_spellings_of_a_name_make_some_lists() {
    let mut doc = doc_of(&[("own", "Mine"), ("own", "Yours")]);
    let own = ParagraphStyle {
        id: "own".into(),
        name: "Own style".into(),
        ..Default::default()
    };
    doc.styles.insert("own".into(), own);
    let codes: Vec<String> = (0..100)
        .map(|i| format!("STYLEREF \"own style,x{i}\""))
        .collect();
    let codes: Vec<&str> = codes.iter().map(String::as_str).collect();
    let texts = asked(&with_header(doc, &codes)).expect("a header asks");
    assert_eq!(texts.lists.len(), MAX_LISTS);
    assert_eq!(
        texts.codes().len(),
        MAX_LISTS,
        "the others keep their result"
    );
}
