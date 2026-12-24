//! Issue #1300 — a style of one's own goes, and what named it is in the style
//! it was based on; what a style may be based on and be called.

use crate::numbering::{AbstractNum, LvlDef};
use crate::*;

fn style(id: &str, based_on: Option<&str>) -> ParagraphStyle {
    ParagraphStyle {
        id: id.into(),
        name: id.into(),
        based_on: based_on.map(str::to_owned),
        ..Default::default()
    }
}

fn para(text: &str, style: Option<&str>) -> Paragraph {
    Paragraph {
        text: text.into(),
        style_id: style.map(str::to_owned),
        ..Default::default()
    }
}

/// `A` (centred, linked with `AChar`) on Word's `Heading 1`, `B` on `A`, `C`
/// followed by `A`; text in all of them, in a cell and in a header too, and a
/// list whose level is `A`'s.
fn doc() -> DocumentTree {
    let mut d = DocumentTree::from_paragraphs(["plain".to_string()]);
    let mut normal = style("Normal", None);
    normal.is_default = true;
    let mut heading = style("Heading1", Some("Normal"));
    heading.name = "heading 1".into();
    heading.run.font_size = Some(20.0);
    let mut a = style("A", Some("Heading1"));
    a.para.alignment = Some(Alignment::Center);
    a.link = Some("AChar".into());
    let mut c = style("C", None);
    c.next = Some("A".into());
    for def in [normal, heading, a, style("B", Some("A")), c] {
        d.styles.insert(def.id.clone(), def);
    }
    let half = CharacterStyle {
        id: "AChar".into(),
        name: "A Char".into(),
        link: Some("A".into()),
        ..Default::default()
    };
    d.char_styles.insert(half.id.clone(), half);

    let mut words = para("words of A", None);
    words.spans = vec![StyleRun {
        start: 0,
        end: 5,
        style: SpanStyle {
            char_style: Some("AChar".into()),
            italic: Some(true),
            ..Default::default()
        },
    }];
    let mut own = para("in A", Some("A"));
    own.direct_overrides.keep_next = Some(true);
    let cell = TableCell {
        blocks: vec![Block::Paragraph(para("cell", Some("A")))],
        ..Default::default()
    };
    let row = TableRow {
        cells: vec![cell],
        ..Default::default()
    };
    let table = Table {
        grid: vec![1000],
        rows: vec![row].into(),
        ..Default::default()
    };
    for block in [own, para("in B", Some("B")), words] {
        d.blocks.push_back(Block::Paragraph(block));
    }
    d.blocks.push_back(Block::Table(table));
    let head = Block::Paragraph(para("head", Some("A")));
    d.headers.insert("rId7".into(), vec![head]);
    let level = LvlDef {
        style: Some("A".into()),
        ..Default::default()
    };
    let list = AbstractNum::new(1, vec![level]);
    d.numbering_mut().abstract_nums.insert(1, list);
    d.with_styles_applied()
}

/// The paragraphs that are in the style `id`, or have words in it.
fn names(d: &DocumentTree, id: &str) -> Vec<String> {
    let mut found = Vec::new();
    d.for_each_paragraph_anywhere(&mut |p| {
        let named = |style: &Option<String>| style.as_deref() == Some(id);
        if named(&p.style_id) || p.spans.iter().any(|s| named(&s.style.char_style)) {
            found.push(p.text.clone());
        }
    });
    found.sort();
    found
}

#[test]
fn a_deleted_style_hands_its_text_and_its_heirs_to_its_base() {
    let d = doc();
    assert_eq!(names(&d, "A"), ["cell", "head", "in A"]);
    let left = d.try_delete_style("A").expect("one of its own");
    assert!(names(&left, "A").is_empty() && names(&left, "AChar").is_empty());
    assert_eq!(names(&left, "Heading1"), ["cell", "head", "in A"]);
    assert!(!left.styles.contains_key("A") && !left.char_styles.contains_key("AChar"));
    assert_eq!(left.base_of_style("B"), Some("Heading1"));
    assert_eq!(left.style_behind("C"), Some("Heading1"));
    assert!(left.styles_dirty && left.numbering.dirty);
    let level = &left.numbering.abstract_nums[&1].levels[0];
    assert_eq!(level.style, None);

    /* What it gave is gone, what the text says itself stays. */
    let own = left.nth_paragraph(1).unwrap();
    assert_eq!(
        (own.props.alignment, own.props.keep_next),
        (None, Some(true))
    );
    let heir = left.nth_paragraph(2).unwrap();
    assert_eq!(heir.props.alignment, None);
    let words = left.nth_paragraph(3).unwrap();
    assert_eq!(words.spans[0].style.italic, Some(true));
    /* The other half is the same style. */
    let same = d.try_delete_style("AChar").expect("one of its own");
    assert!(names(&same, "A").is_empty() && !same.styles.contains_key("A"));
}

#[test]
fn text_of_a_deleted_character_style_is_in_the_one_beneath() {
    let mut d = doc();
    for (id, based_on) in [("Loud", None), ("Louder", Some("Loud"))] {
        let def = CharacterStyle {
            id: id.into(),
            name: id.into(),
            based_on: based_on.map(str::to_owned),
            ..Default::default()
        };
        d.char_styles.insert(id.into(), def);
    }
    let mut p = para("loud", None);
    let loud = |id: &str| SpanStyle {
        char_style: Some(id.into()),
        ..Default::default()
    };
    p.spans = vec![StyleRun {
        start: 0,
        end: 4,
        style: loud("Louder"),
    }];
    p.mark_style = Some(Box::new(loud("Louder")));
    d.blocks.push_back(Block::Paragraph(p));
    let last = |d: &DocumentTree| d.blocks.last().unwrap().as_paragraph().unwrap().clone();

    let left = d.try_delete_style("Louder").expect("one of its own");
    let p = last(&left);
    assert_eq!(p.spans[0].style, loud("Loud"));
    assert_eq!(p.mark_style.as_deref(), Some(&loud("Loud")));
    /* The heirs of a style that is based on none are based on none. */
    let left = d.try_delete_style("Loud").expect("one of its own");
    assert_eq!(left.base_of_style("Louder"), None);
    assert_eq!(last(&left), last(&d));
}

/// What review mode remembers of a text is in the model and in the bytes it was
/// read from: a deleted style is in neither.
#[test]
fn the_bytes_of_a_recorded_change_name_a_deleted_style_no_more() {
    let kept = b"<w:noProof/>".to_vec();
    let bytes = |id: &str| {
        let was = format!("<w:rPr><w:rStyle w:val=\"{id}\"/></w:rPr>");
        format!("<w:rPrChange w:id=\"7\" w:author=\"x\">{was}</w:rPrChange>").into_bytes()
    };
    let run = |start, end, id: &str| {
        let fragments = vec![kept.clone(), bytes(id)];
        let style = SpanStyle {
            italic: Some(true),
            grab_bag: Some(Box::new(GrabBag { fragments })),
            ..Default::default()
        };
        StyleRun { start, end, style }
    };
    let in_style = |id: Option<&str>| SpanStyle {
        char_style: id.map(str::to_owned),
        ..Default::default()
    };
    let was = |start, end, id: &str| Revision {
        start,
        end,
        kind: RevisionKind::FormatChange,
        author: "x".into(),
        date: String::new(),
        id: Some(7),
        prev_attrs: Some(in_style(Some(id))),
        move_name: None,
    };
    let mut d = doc();
    let mut p = para("loudcalm", None);
    p.spans = vec![run(0, 4, "AChar"), run(4, 8, "Calm")];
    p.revisions = vec![was(0, 4, "AChar"), was(4, 8, "Calm")];
    d.blocks.push_back(Block::Paragraph(p));

    let left = d.try_delete_style("A").expect("one of its own");
    let p = left.blocks.last().unwrap().as_paragraph().unwrap();
    let before: Vec<_> = p.revisions.iter().map(|r| r.prev_attrs.clone()).collect();
    assert_eq!(before, [Some(in_style(None)), Some(in_style(Some("Calm")))]);
    let bags: Vec<&[Vec<u8>]> = p
        .spans
        .iter()
        .map(|run| GrabBag::fragments_of(&run.style.grab_bag))
        .collect();
    assert_eq!(bags, [&[kept.clone()][..], &[kept.clone(), bytes("Calm")]]);
}

/// Issue #1378 — in bytes too the name is the element's value, however a file
/// spells it, and never a word of the text.
#[test]
fn the_name_of_a_style_is_changed_in_bytes_where_it_stands() {
    let lead = |to: Option<&str>, element: &str, xml: &str| {
        let mut bytes = xml.as_bytes().to_vec();
        let left = style_family::rename_in_bytes(&mut bytes, element.as_bytes(), "R&D", to);
        assert_eq!(left, bytes != xml.as_bytes(), "{xml}");
        String::from_utf8(bytes).expect("still text")
    };
    let xml = "<w:r><w:rPr><w:rStyle w:val='R&amp;D' /><w:b/></w:rPr><w:t>R&amp;D rStyle</w:t></w:r>\
               <x:r><x:rPr><x:rStyle x:val=\"R&amp;D\"></x:rStyle></x:rPr></x:r>\
               <w:r><w:rPr><w:rStyle w:val=\"R\"/></w:rPr></w:r><w:pStyle w:val=\"R&amp;D\"/>";
    assert_eq!(
        lead(Some("A<B"), "rStyle", xml),
        "<w:r><w:rPr><w:rStyle w:val='A&lt;B' /><w:b/></w:rPr><w:t>R&amp;D rStyle</w:t></w:r>\
         <x:r><x:rPr><x:rStyle x:val=\"A&lt;B\"></x:rStyle></x:rPr></x:r>\
         <w:r><w:rPr><w:rStyle w:val=\"R\"/></w:rPr></w:r><w:pStyle w:val=\"R&amp;D\"/>"
    );
    assert_eq!(
        lead(None, "rStyle", xml),
        "<w:r><w:rPr><w:b/></w:rPr><w:t>R&amp;D rStyle</w:t></w:r>\
         <x:r><x:rPr></x:rPr></x:r>\
         <w:r><w:rPr><w:rStyle w:val=\"R\"/></w:rPr></w:r><w:pStyle w:val=\"R&amp;D\"/>"
    );
    assert!(lead(None, "pStyle", xml).ends_with("<w:rStyle w:val=\"R\"/></w:rPr></w:r>"));
    /* Its own name is no way out, and broken bytes stay as they are. */
    assert!(!lead(Some("R&D"), "rStyle", xml).contains("rStyle w:val='"));
    for odd in [
        "<w:rStyle",
        "<w:rStyle w:val=\"R&amp;D",
        "rStyle",
        "</w:rStyle>",
    ] {
        lead(Some("A"), "rStyle", odd);
    }
}

#[test]
fn word_s_own_styles_stay() {
    let d = doc();
    let refused = |id: &str| d.try_delete_style(id).map(|_| ()).unwrap_err();
    assert_eq!(refused("Normal"), StyleRefusal::BuiltIn);
    assert_eq!(refused("Heading1"), StyleRefusal::BuiltIn);
    let lost = StyleRefusal::NoSuchStyle("Nobody".into());
    assert_eq!(refused("Nobody"), lost);
    assert!(d.is_own_style("A") && d.is_own_style("AChar"));
    assert!(!d.is_own_style("Heading1") && !d.is_own_style("Normal"));
}

fn based(d: &DocumentTree, id: &str, on: &str) -> Result<Option<DocumentTree>, StyleRefusal> {
    let change = StyleChange {
        based_on: Some(Some(on.into())),
        ..Default::default()
    };
    d.try_change_style(id, change)
}

#[test]
fn no_style_is_based_on_itself() {
    let d = doc();
    assert_eq!(d.heirs_of_style("Heading1"), ["A", "B"]);
    for (id, on) in [("A", "A"), ("A", "B"), ("Heading1", "B"), ("Normal", "A")] {
        let refused = based(&d, id, on).map(|_| ()).unwrap_err();
        assert_eq!(refused, StyleRefusal::Circle, "{id} on {on}");
    }
    let changed = based(&d, "B", "C").unwrap().expect("a change");
    assert_eq!(changed.base_of_style("B"), Some("C"));
    assert_eq!(changed.nth_paragraph(2).unwrap().props.alignment, None);
    /* One of Word's that nobody has used is made so, "next" too. */
    let change = StyleChange {
        based_on: Some(Some("Heading2".into())),
        next: Some("Heading3".into()),
        ..Default::default()
    };
    let changed = d.try_change_style("B", change).unwrap().expect("a change");
    assert!(changed.styles.contains_key("Heading2"));
    assert_eq!(changed.style_behind("B"), Some("Heading3"));
    assert_eq!(d.style_behind("B"), Some("B"));
    let lost = StyleRefusal::NoSuchStyle("Nobody".into());
    assert_eq!(based(&d, "A", "Nobody").map(|_| ()).unwrap_err(), lost);
    /* A file may say so all the same. */
    let mut circle = d.clone();
    circle.styles.get_mut("Heading1").unwrap().based_on = Some("B".into());
    assert_eq!(circle.heirs_of_style("A"), ["A", "B", "Heading1"]);
}

/// Issue #1400 — a heading is a heading for Word by its name alone.
#[test]
fn word_s_own_styles_keep_their_names() {
    let d = doc();
    let named = |id: &str, name: &str| {
        let change = StyleChange {
            name: Some(name.into()),
            ..Default::default()
        };
        d.try_change_style(id, change)
    };
    for id in ["Heading1", "Normal"] {
        let refused = named(id, "Chapter").map(|_| ()).unwrap_err();
        assert_eq!(refused, StyleRefusal::KeepsItsName, "{id}");
    }
    for same in ["heading 1", "Heading 1"] {
        assert!(named("Heading1", same).unwrap().is_none(), "{same}");
    }
    assert!(named("A", "Chapter").unwrap().is_some());
}

#[test]
fn a_rename_takes_no_name_that_is_taken() {
    let d = doc();
    let renamed = |name: &str| {
        let change = StyleChange {
            name: Some(name.into()),
            ..Default::default()
        };
        d.try_change_style("A", change)
    };
    for name in ["B", " b ", "Heading 1", "heading 7", "Emphasis"] {
        let refused = renamed(name).map(|_| ()).unwrap_err();
        assert_eq!(refused, StyleRefusal::NameTaken, "{name:?}");
    }
    for name in ["", " ", "a,b"] {
        let refused = renamed(name).map(|_| ()).unwrap_err();
        assert_eq!(refused, StyleRefusal::BadName, "{name:?}");
    }
    assert!(renamed("A").unwrap().is_none(), "its own name");
    for (name, stored) in [(" Chapter ", "Chapter"), ("a", "a")] {
        let changed = renamed(name).unwrap().expect("a change");
        assert_eq!(changed.styles["A"].name, stored);
    }
}
