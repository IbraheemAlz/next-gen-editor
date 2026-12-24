//! Issue #894 - the link a picture, a shape or a chart has itself, inside its
//! drawing: read, named, changed and taken away like a link of text.

use crate::{
    Block, BlockPath, CharacterStyles, DocumentTree, FloatAnchor, Hyperlink, InlineKind,
    InlineObject, LinkEdit, LinkScope, LogicalPos, Paragraph, RangeTarget, ReviewStamp, WordChange,
    with_link_row,
};

const A: &str = "https://a.example/?x=1&y=2";
const B: &str = "https://b.example/";
const NS: &str = "http://schemas.openxmlformats.org/drawingml/2006/main";
const TIP: &str = " tooltip=\"Tips &amp; tricks\"";

/// The element that makes an object a link, to the relationship `row`.
fn click(row: &str, more: &str) -> String {
    format!("<a:hlinkClick xmlns:a=\"{NS}\" r:id=\"{row}\"{more}/>")
}

fn doc_pr(link: &str) -> String {
    format!("<wp:docPr id=\"7\" name=\"Picture 7\" descr=\"A cat\">{link}</wp:docPr>")
}

/// A picture as Word writes it, `link` in its `<wp:docPr>` and `copy` in its
/// `<pic:cNvPr>`; `place` is `inline` or `anchor`.
fn drawing(place: &str, link: &str, copy: &str) -> String {
    format!(
        "<w:drawing><wp:{place} distT=\"0\"><wp:extent cx=\"914400\" cy=\"914400\"/>{}\
         <wp:cNvGraphicFramePr/><a:graphic xmlns:a=\"{NS}\"><a:graphicData uri=\"x\"><pic:pic>\
         <pic:nvPicPr><pic:cNvPr id=\"7\" name=\"P\">{copy}</pic:cNvPr><pic:cNvPicPr/>\
         </pic:nvPicPr></pic:pic></a:graphicData></a:graphic></wp:{place}></w:drawing>",
        doc_pr(link)
    )
}

/// The picture at byte `at`, `anchor` being the `<wp:docPr>` of a floating
/// one.
fn picture(at: u32, xml: &str, anchor: Option<&str>) -> InlineObject {
    InlineObject {
        at,
        kind: InlineKind::Image {
            rel_id: "rId4".into(),
            width_emu: 914_400,
            height_emu: 914_400,
            media_key: None,
            framing: Default::default(),
        },
        anchor: anchor.map(|xml| {
            Box::new(FloatAnchor {
                doc_pr_xml: Some(xml.into()),
                ..FloatAnchor::default()
            })
        }),
        source_xml: Some(xml.as_bytes().to_vec()),
        drawing: None,
        look: None,
    }
}

/// `text` with a picture for each U+FFFC, its own link leading to [`A`] by
/// `rId7`, as the reader leaves it.
fn paragraph(text: &str, floating: bool) -> Paragraph {
    let link = click("rId7", TIP);
    let mut p = Paragraph {
        text: text.into(),
        ..Paragraph::default()
    };
    for (at, _) in text.match_indices('\u{FFFC}') {
        let io = if floating {
            picture(
                at as u32,
                &drawing("anchor", &link, &link),
                Some(&doc_pr(&link)),
            )
        } else {
            picture(at as u32, &drawing("inline", &link, &link), None)
        };
        let own = io.own_link().expect("has a link");
        assert_eq!(own.target, "rId7", "for the reader to look up");
        p.hyperlinks.push(Hyperlink {
            target: A.into(),
            ..own
        });
        p.inline_objects.push(io);
    }
    p
}

fn tree(paras: Vec<Paragraph>) -> DocumentTree {
    DocumentTree::from_blocks(paras.into_iter().map(Block::Paragraph))
}

fn first(doc: &DocumentTree) -> &Paragraph {
    doc.nth_paragraph(0).expect("a paragraph")
}

/// Every link of `p`: what it covers and where it leads.
fn links(p: &Paragraph) -> Vec<(&str, String)> {
    let covered = |a: u32, b: u32| &p.text[a as usize..b as usize];
    p.links()
        .into_iter()
        .map(|l| (covered(l.start, l.end), l.address))
        .collect()
}

fn over(lo: u32, hi: u32) -> RangeTarget {
    RangeTarget {
        path: BlockPath::top(0),
        lo,
        hi,
        mark: false,
    }
}

fn scope(doc: &DocumentTree, lo: u32, hi: u32) -> LinkScope {
    doc.link_scope(None, &[over(lo, hi)]).expect("a selection")
}

fn to(address: &str) -> LinkEdit<'_> {
    LinkEdit {
        address: Some(address),
        ..LinkEdit::default()
    }
}

fn source(io: &InlineObject) -> &str {
    core::str::from_utf8(io.source_xml.as_deref().expect("has markup")).expect("is text")
}

#[test]
fn the_link_is_read_from_the_objects_own_properties() {
    let link = click("rId&amp;7", TIP);
    let inline = picture(4, &drawing("inline", &link, ""), None);
    let own = inline.own_link().expect("a link");
    assert_eq!((own.start, own.end, own.in_drawing), (4, 7, true));
    assert_eq!(own.target, "rId&7");
    let spelled: Vec<_> = (own.attrs.iter())
        .map(|a| (a.name.as_str(), a.value.as_str()))
        .collect();
    assert_eq!(
        spelled,
        [("r:id", "rId&amp;7"), ("tooltip", "Tips &amp; tricks")]
    );
    /* A floating one speaks through its anchor. */
    let floating = picture(0, &drawing("anchor", &link, ""), Some(&doc_pr(&link)));
    assert_eq!(floating.own_link().expect("a link").target, "rId&7");

    for (none, why) in [
        (drawing("inline", "", ""), "no link"),
        (
            drawing("inline", &click("", ""), ""),
            "a link that leads nowhere",
        ),
        (
            drawing("inline", "", &click("rId7", "")),
            "only the copy says so",
        ),
        (
            "<w:pict><v:shape href=\"https://a.example/\"/></w:pict>".into(),
            "an old drawing",
        ),
    ] {
        assert_eq!(picture(0, &none, None).own_link(), None, "{why}");
    }
}

#[test]
fn it_is_a_link_over_exactly_the_object() {
    let p = paragraph("ab\u{FFFC}cd", false);
    assert_eq!(links(&p), [("\u{FFFC}", A.to_owned())]);
    let link = p.link_touching(2).expect("at its front");
    assert_eq!(link.tooltip.as_deref(), Some("Tips & tricks"));
    assert_eq!(p.link_touching(5), Some(link.clone()), "and at its end");
    assert_eq!(p.link_touching(1), None);
    assert_eq!(p.followed_links(), std::slice::from_ref(&link));
    assert_eq!(p.link_over(2), None, "a picture has no link look");

    let doc = tree(vec![p]);
    let path = BlockPath::top(0);
    assert_eq!(scope(&doc, 2, 5), LinkScope::Link { path, link });
}

/// Nobody sees where in the text a floating picture is anchored: a caret there
/// is at no link, the picture itself leads to one.
#[test]
fn a_caret_is_never_at_the_link_of_a_floating_object() {
    let p = paragraph("ab\u{FFFC}cd", true);
    assert_eq!(links(&p), [("\u{FFFC}", A.to_owned())]);
    for offset in [2, 5] {
        assert_eq!(p.link_touching(offset), None);
        assert_eq!(p.followed_touching(offset), None);
    }
    let doc = tree(vec![p]);
    let caret = LogicalPos::new(BlockPath::top(0), 2);
    let at_caret = doc.link_scope(Some(&caret), &[]);
    assert!(
        matches!(at_caret, Some(LinkScope::Text { lo: 2, hi: 2, .. })),
        "a new link is made here: {at_caret:?}"
    );
    assert!(matches!(scope(&doc, 2, 5), LinkScope::Link { .. }));

    /* The text beside it stays what it is. */
    let mut p = paragraph("ab\u{FFFC}cd", true);
    p.hyperlinks.push(Hyperlink {
        start: 5,
        end: 7,
        target: B.into(),
        ..Hyperlink::default()
    });
    let beside = p.link_touching(5).map(|l| l.address);
    assert_eq!(beside.as_deref(), Some(B));
}

#[test]
fn an_object_in_a_link_leads_where_the_link_does() {
    for (start, end) in [(0, 7), (2, 5), (2, 7), (0, 5)] {
        let mut p = paragraph("ab\u{FFFC}cd", false);
        p.hyperlinks.push(Hyperlink {
            start,
            end,
            target: B.into(),
            ..Hyperlink::default()
        });
        let covered = p.text[start as usize..end as usize].to_owned();
        assert_eq!(links(&p), [(covered.as_str(), B.to_owned())]);

        /* Its own address goes with the link around it. */
        let doc = tree(vec![p]);
        let (changed, _) = doc
            .try_set_link(&scope(&doc, 2, 5), to(A), None)
            .expect("another address");
        assert_eq!(links(first(&changed)), [(covered.as_str(), A.to_owned())]);
        let bare = drawing("inline", "", "");
        assert_eq!(source(&first(&changed).inline_objects[0]), bare);
        let (gone, _) = doc
            .try_remove_links(&scope(&doc, 2, 5), None)
            .expect("a link");
        assert_eq!(links(first(&gone)), []);
        assert_eq!(source(&first(&gone).inline_objects[0]), bare);
    }
}

#[test]
fn a_new_address_stays_in_the_drawing() {
    for floating in [false, true] {
        let doc = tree(vec![paragraph("ab\u{FFFC}cd", floating)]);
        let scope = scope(&doc, 2, 5);
        assert!(doc.try_set_link(&scope, to(A), None).is_none(), "no change");
        assert_eq!(doc.link_text(&scope), None, "a picture shows no text");

        let (out, caret) = doc.try_set_link(&scope, to(B), None).expect("a change");
        assert_eq!(caret.offset, 5);
        let p = first(&out);
        assert_eq!(links(p), [("\u{FFFC}", B.to_owned())]);
        let link = p.object_link(2).expect("its own");
        assert!(link.in_drawing);
        assert_eq!(p.links()[0].tooltip.as_deref(), Some("Tips & tricks"));
        assert_eq!(
            p.inline_objects,
            first(&doc).inline_objects,
            "the save writes the relationship"
        );
        assert!(p.dirty);
    }
}

/// Every place that says it: the properties, their copy in the picture, the
/// second drawing for old programs, the anchor of a floating one.
#[test]
fn taking_it_away_leaves_every_other_byte() {
    let link = click("rId7", TIP);
    let both = |link: &str, href: &str| {
        format!(
            "<mc:AlternateContent><mc:Choice Requires=\"wps\">{}</mc:Choice><mc:Fallback><w:pict>\
             <v:shape id=\"s\"{href} alt=\"A cat\"/></w:pict></mc:Fallback></mc:AlternateContent>",
            drawing("anchor", link, link)
        )
    };
    let mut p = paragraph("ab\u{FFFC}cd", true);
    let with = both(&link, " href=\"https://a.example/\"");
    p.inline_objects[0].source_xml = Some(with.into_bytes());
    let doc = tree(vec![p]);
    let (out, caret) = doc
        .try_remove_links(&scope(&doc, 2, 5), None)
        .expect("a link");
    assert_eq!(caret, None, "nothing moved");
    let p = first(&out);
    assert_eq!(p.hyperlinks, []);
    let io = &p.inline_objects[0];
    assert_eq!(source(io), both("", ""));
    let anchor = io.anchor.as_ref().expect("still floats");
    assert_eq!(anchor.doc_pr_xml.as_deref(), Some(doc_pr("").as_str()));
    assert_eq!(io.own_link(), None);
    let again = scope(&out, 2, 5);
    assert!(out.try_remove_links(&again, None).is_none(), "no link left");
}

/// A link made here stands around the run, and takes the place of the one in
/// the drawing.
#[test]
fn a_link_over_text_and_picture_is_one_link() {
    let doc = tree(vec![paragraph("ab\u{FFFC}cd", false)]);
    let (out, _) = doc
        .try_set_link(&scope(&doc, 0, 7), to(B), None)
        .expect("a change");
    let p = first(&out);
    assert_eq!(links(p), [("ab\u{FFFC}cd", B.to_owned())]);
    assert_eq!(p.hyperlinks.len(), 1);
    assert_eq!(
        source(&p.inline_objects[0]),
        drawing("inline", "", ""),
        "one address"
    );
}

#[test]
fn it_goes_where_the_object_goes() {
    let doc = tree(vec![
        paragraph("ab\u{FFFC}", false),
        paragraph("\u{FFFC}cd", false),
    ]);
    let at = |n: u32, offset: u32| LogicalPos::new(BlockPath::top(n), offset);
    let one = |doc: &DocumentTree| links(first(doc)).len();

    /* Two pictures side by side stay two links. */
    let joined = doc.delete_range(at(0, 5), at(1, 0));
    assert_eq!(first(&joined).text, "ab\u{FFFC}\u{FFFC}cd");
    let own = [("\u{FFFC}", A.to_owned()), ("\u{FFFC}", A.to_owned())];
    assert_eq!(links(first(&joined)), own);
    /* Parted again: each keeps its own. */
    let (left, right) = first(&joined).split_at(5);
    assert_eq!(
        (links(&left), links(&right)),
        (vec![own[0].clone()], vec![own[1].clone()])
    );

    let typed = doc.insert_text(at(0, 0), "x").insert_text(at(0, 6), "y");
    assert_eq!(links(first(&typed)), [own[0].clone()], "text beside it");
    assert_eq!(first(&typed).text, "xab\u{FFFC}y");
    let shorter = doc.delete_range(at(0, 0), at(0, 2));
    assert_eq!(one(&shorter), 1);
    let gone = doc.delete_range(at(0, 1), at(0, 5));
    assert_eq!(first(&gone).hyperlinks, [], "it went with the picture");
    let typed_over = gone.insert_text(at(0, 1), "xyz");
    assert_eq!(first(&typed_over).hyperlinks, []);
}

/// What takes the place of the object is not under its link.
#[test]
fn text_in_place_of_the_object_is_no_link() {
    let mut p = paragraph("ab\u{FFFC}cd", false);
    let edit = p.splice_text(2, 3, "xyz");
    p.remap_range_overlays(edit);
    p.inline_objects.clear();
    assert_eq!((p.text.as_str(), p.hyperlinks.len()), ("abxyzcd", 0));

    /* A record that covers no object any more names no link. */
    let mut p = paragraph("ab\u{FFFC}cd", false);
    p.inline_objects.clear();
    assert_eq!(links(&p), []);
    assert_eq!(p.object_link(2), None);
}

/// A picture cannot be repeated as an insertion (`link_tests`): what becomes of
/// its link in review mode is done in place and leaves no record.
#[test]
fn in_review_mode_the_object_stays_in_place() {
    let review = Some(ReviewStamp {
        author: "Reviewer",
        date: "2026-12-24T00:00:00Z",
    });
    let doc = tree(vec![paragraph("ab\u{FFFC}cd", false)]);
    let scope = scope(&doc, 2, 5);
    let (changed, _) = doc.try_set_link(&scope, to(B), review).expect("a change");
    let (removed, _) = doc.try_remove_links(&scope, review).expect("a link");
    for (out, address) in [(changed, Some(B)), (removed, None)] {
        let p = first(&out);
        assert_eq!(p.text, "ab\u{FFFC}cd");
        assert_eq!(p.revisions, []);
        assert_eq!(p.spans, []);
        let to = p.links().first().map(|l| l.address.clone());
        assert_eq!(to.as_deref(), address);
    }
}

#[test]
fn a_save_names_the_relationship_in_every_place() {
    /* Named already: not a byte, whatever the copies say. */
    let link = click("rId7", TIP);
    let other = click("rId8", "");
    let same = drawing("inline", &link, &other);
    assert_eq!(with_link_row(&same, "rId7", B), None);

    let both = |row: &str, href: &str| {
        let link = click(row, TIP);
        format!(
            "<mc:AlternateContent><mc:Choice Requires=\"wps\">{}</mc:Choice><mc:Fallback><w:pict>\
             <v:shape id=\"s\" href=\"{href}\"/></w:pict></mc:Fallback></mc:AlternateContent>",
            drawing("anchor", &link, &link)
        )
    };
    let changed = with_link_row(&both("rId7", "https://old/"), "rId&9", A);
    let wanted = both("rId&amp;9", "https://a.example/?x=1&amp;y=2");
    assert_eq!(changed, Some(wanted));

    /* A drawing made anew has none yet: in front of the properties' other
    children, where the schema has it. */
    let bare = "<wp:docPr id=\"1\" name=\"P\"/>";
    let made = with_link_row(bare, "rId9", B).expect("a link");
    let link = click("rId9", "");
    assert_eq!(
        made,
        format!("<wp:docPr id=\"1\" name=\"P\">{link}</wp:docPr>")
    );
    let ext = "<a:extLst xmlns:a=\"x\"><a:ext uri=\"u\"/></a:extLst>";
    let marked = format!("<wp:docPr id=\"1\" name=\"P\">{ext}</wp:docPr>");
    let made = with_link_row(&marked, "rId9", B).expect("a link");
    assert!(made.contains("<a:hlinkClick") && made.ends_with(&format!("{ext}</wp:docPr>")));
    assert_eq!(
        with_link_row("<w:pict><v:shape/></w:pict>", "rId9", B),
        None
    );
}

/// A picture in a comment whose words are all replaced (issue #1180) is not in
/// the card, and stays as it is.
#[test]
fn other_words_in_a_comment_leave_the_link_of_its_picture() {
    let p = paragraph("see \u{FFFC} here", false);
    let end = p.text.len() as u32;
    let words = WordChange {
        start: 0,
        end,
        text: "gone",
    };
    let styles = CharacterStyles::default();
    let now = p.clone().reworded(&[words], &[(4, 7)], true, &styles);
    let now = now.expect("changed");
    assert!(!now.text.contains("see") && now.text.contains("gone"));
    assert_eq!(links(&now), [("\u{FFFC}", A.to_string())]);
    assert_eq!(
        now.inline_objects[0].source_xml,
        p.inline_objects[0].source_xml
    );
}
