//! Issue #1073 — the tab stops of a style: read, added up with the
//! paragraph's own, and written where they were said.

use crate::error::DocxWarning;
use crate::test_fixtures::{
    HEADER_STOP_TWIPS, STYLE_TABS, STYLE_TABS_STYLES, docx_with_styles, style_tab_stops_docx,
};
use crate::{read_docx, save_docx, write_docx};
use engine::tab_stops::shown;
use engine::{
    BlockPath, DocumentTree, LineHeight, LogicalPos, MAX_TAB_STOPS, ParaProperties, Paragraph,
    TabKind, TabLeader, TabStopPatch,
};

const DOCUMENT: &str = "word/document.xml";
const STYLES: &str = "word/styles.xml";

fn part(docx: &[u8], name: &str) -> String {
    let mut zip = zip::ZipArchive::new(std::io::Cursor::new(docx)).expect("zip");
    let mut out = String::new();
    std::io::Read::read_to_string(&mut zip.by_name(name).expect("part"), &mut out).expect("read");
    out
}

/// The stops a paragraph shows, in twips.
fn seen(p: &Paragraph) -> Vec<(TabKind, i32)> {
    let stops = shown(&p.props.tab_stops);
    stops
        .map(|s| (s.kind, (s.position_pt * 20.0).round() as i32))
        .collect()
}

fn paragraph(doc: &DocumentTree, i: usize) -> &Paragraph {
    doc.nth_paragraph(i as u32).expect("a paragraph")
}

fn at(i: u32) -> LogicalPos {
    LogicalPos::new(BlockPath::top(i), 0)
}

/// The ruler's list: every stop the paragraph is to show.
fn ruler(doc: &DocumentTree, i: u32, stops: &[(TabKind, i32)]) -> DocumentTree {
    let patches = stops.iter().map(|&(kind, twips)| TabStopPatch {
        position_pt: twips as f32 / 20.0,
        kind,
        leader: None,
    });
    doc.try_set_tab_stops(at(i), at(i), patches.collect())
        .expect("a change")
}

const CENTER: (TabKind, i32) = (TabKind::Center, HEADER_STOP_TWIPS[0]);
const RIGHT: (TabKind, i32) = (TabKind::Right, HEADER_STOP_TWIPS[1]);

/// What each paragraph of the page shows.
fn expected() -> Vec<Vec<(TabKind, i32)>> {
    vec![
        vec![CENTER, RIGHT],
        vec![(TabKind::Left, 1000), RIGHT],
        vec![CENTER, (TabKind::Right, 8000)],
        vec![CENTER, RIGHT],
        vec![(TabKind::Right, 9350)],
        vec![CENTER, RIGHT],
        vec![],
    ]
}

#[test]
fn a_paragraph_has_the_stops_of_its_style_and_its_own() {
    let docx = style_tab_stops_docx();
    let doc = read_docx(&docx).expect("read").document;
    for (i, want) in expected().into_iter().enumerate() {
        assert_eq!(seen(paragraph(&doc, i)), want, "{:?}", STYLE_TABS[i]);
    }
    let toc = &paragraph(&doc, 4).props.tab_stops[0];
    assert_eq!(toc.leader, TabLeader::Dot);
    let header = doc.headers.values().next().expect("a header");
    let line = header[0].as_paragraph().expect("a paragraph");
    assert_eq!(seen(line), [CENTER, RIGHT]);
    assert!(line.direct_overrides.tab_stops.is_empty());
    let saved = save_docx(&doc).expect("save");
    for name in [DOCUMENT, STYLES, "word/header1.xml"] {
        assert_eq!(part(&saved, name), part(&docx, name), "{name}");
    }
}

/// An edit of the text writes the paragraph's own stops as they were, never
/// the style's.
#[test]
fn typing_leaves_the_stops_where_they_are_said() {
    let docx = style_tab_stops_docx();
    let archive = read_docx(&docx).expect("read");
    let mut doc = archive.document.clone();
    for i in 0..STYLE_TABS.len() as u32 {
        doc = doc.insert_text(at(i), "#");
    }
    let saved = part(&write_docx(&archive, &doc).expect("save"), DOCUMENT);
    let source = part(&docx, DOCUMENT);
    assert!(saved.replace('#', "") == source, "{saved}");
    /* Without the source bytes of the paragraph: what it says itself. */
    let mut bare = archive.document.clone();
    for i in 0..STYLE_TABS.len() {
        let mut p = paragraph(&bare, i).clone();
        p.source_markup = None;
        p.source_xml = None;
        bare.blocks.set(i, engine::Block::Paragraph(p));
    }
    let saved = write_docx(&archive, &bare).expect("save");
    let tabs = |xml: &str| -> Vec<String> {
        let lists = xml.split("<w:tabs>").skip(1);
        lists
            .map(|l| l.split("</w:tabs>").next().unwrap_or_default().to_owned())
            .collect()
    };
    assert_eq!(tabs(&part(&saved, DOCUMENT)), tabs(&source));
    let reopened = read_docx(&saved).expect("reopen").document;
    for (i, want) in expected().into_iter().enumerate() {
        assert_eq!(seen(paragraph(&reopened, i)), want, "{:?}", STYLE_TABS[i]);
    }
}

/// The ruler over a paragraph whose style has stops: the file says what the
/// paragraph changes, and it opens as it was left.
#[test]
fn a_change_of_the_stops_is_written_as_a_change() {
    let docx = style_tab_stops_docx();
    let archive = read_docx(&docx).expect("read");
    let doc = &archive.document;
    let source = part(&docx, DOCUMENT);
    let changes: [(u32, Vec<(TabKind, i32)>, &str); 4] = [
        /* The right stop taken off the ruler. */
        (0, vec![CENTER], "<w:tab w:val=\"clear\" w:pos=\"9360\"/>"),
        /* The centre one dragged. */
        (
            0,
            vec![(TabKind::Center, 5000), RIGHT],
            "<w:tab w:val=\"clear\" w:pos=\"4680\"/><w:tab w:val=\"center\" w:pos=\"5000\"/>",
        ),
        /* One put in beside those of the paragraph. */
        (
            1,
            vec![(TabKind::Left, 1000), (TabKind::Left, 2000), RIGHT],
            "<w:tab w:val=\"left\" w:pos=\"1000\"/><w:tab w:val=\"left\" w:pos=\"2000\"/>\
             <w:tab w:val=\"clear\" w:pos=\"4680\"/>",
        ),
        /* The style's own back: nothing is left to say. */
        (1, vec![CENTER, RIGHT], ""),
    ];
    for (i, stops, own) in changes {
        let edited = ruler(doc, i, &stops);
        let saved = write_docx(&archive, &edited).expect("save");
        let xml = part(&saved, DOCUMENT);
        let (style, before, _) = STYLE_TABS[i as usize];
        let name = format!("<w:pStyle w:val=\"{style}\"/>");
        let tabs = match own {
            "" => String::new(),
            own => format!("<w:tabs>{own}</w:tabs>"),
        };
        let place = format!("{name}{before}</w:pPr>");
        let first = source
            .match_indices(&place)
            .next()
            .expect("the paragraph")
            .0;
        let mut want = source.clone();
        want.replace_range(first..first + place.len(), &format!("{name}{tabs}</w:pPr>"));
        assert_eq!(xml, want, "{stops:?}");
        assert_eq!(part(&saved, STYLES), part(&docx, STYLES));
        let reopened = read_docx(&saved).expect("reopen").document;
        assert_eq!(seen(paragraph(&reopened, i as usize)), stops);
    }
}

/// Another setting of the style changes, or the paragraph takes another
/// style: the stops stay where they are said.
#[test]
fn the_styles_keep_their_stops() {
    let docx = style_tab_stops_docx();
    let archive = read_docx(&docx).expect("read");
    let doc = &archive.document;
    let spaced = ParaProperties {
        line_height: Some(LineHeight::Auto { twips: 480 }),
        ..Default::default()
    };
    let edited = doc
        .try_modify_style("Header", Some(spaced), None, None, None)
        .expect("the style is there");
    let saved = write_docx(&archive, &edited).expect("save");
    let styles = part(&saved, STYLES);
    let source = part(&docx, STYLES);
    let tabs = "<w:tab w:val=\"right\" w:pos=\"9360\"/></w:tabs>";
    let spacing = "<w:spacing w:line=\"480\" w:lineRule=\"auto\"/>";
    assert_eq!(
        styles,
        source.replacen(tabs, &format!("{tabs}{spacing}"), 1)
    );
    assert_eq!(part(&saved, DOCUMENT), part(&docx, DOCUMENT));

    let narrow = doc.set_paragraph_style(at(1), at(1), Some("HeaderNarrow".into()));
    let stops = [(TabKind::Left, 1000), (TabKind::Right, 8000)];
    assert_eq!(seen(paragraph(&narrow, 1)), stops);
    let reopened = read_docx(&write_docx(&archive, &narrow).expect("save")).expect("reopen");
    assert_eq!(seen(paragraph(&reopened.document, 1)), stops);
}

/// `<w:pPrDefault>` has stops too; Word's 64 hold for a style as for a
/// paragraph, and so do the bounds of a position.
#[test]
fn the_document_defaults_have_stops_and_a_long_list_is_cut() {
    let list: String = (1..=70)
        .map(|i| format!("<w:tab w:val=\"left\" w:pos=\"{}\"/>", i * 100))
        .collect();
    let styles = format!(
        "<w:docDefaults><w:pPrDefault><w:pPr><w:tabs><w:tab w:val=\"left\" w:pos=\"500\"/>\
         <w:tab w:val=\"right\" w:pos=\"99999\"/><w:tab w:val=\"left\"/></w:tabs></w:pPr>\
         </w:pPrDefault></w:docDefaults>\
         <w:style w:type=\"paragraph\" w:styleId=\"Long\"><w:name w:val=\"Long\"/><w:pPr><w:tabs>\
         {list}</w:tabs><w:pPrChange w:id=\"1\" w:author=\"Ada\"><w:pPr><w:tabs>\
         <w:tab w:val=\"left\" w:pos=\"77\"/></w:tabs></w:pPr></w:pPrChange></w:pPr></w:style>"
    );
    let body = "<w:p><w:r><w:t>a</w:t></w:r></w:p>\
                <w:p><w:pPr><w:pStyle w:val=\"Long\"/></w:pPr></w:p>";
    let archive = read_docx(&docx_with_styles(body, &styles)).expect("read");
    let doc = &archive.document;
    let left = |twips: i32| (TabKind::Left, twips);
    let both = [left(500), (TabKind::Right, 31_680)];
    assert_eq!(seen(paragraph(doc, 0)), both);
    let long = seen(paragraph(doc, 1));
    assert_eq!(long.len(), MAX_TAB_STOPS);
    assert_eq!((long[0], long[63]), (left(100), left(6400)));
    let told: Vec<String> = archive.warnings.iter().map(DocxWarning::detail).collect();
    assert_eq!(told.len(), 2, "{told:?}");
    assert!(told[1].contains("70 tab stops"), "{told:?}");
}

/// A package without styles of its own names: nothing is lost when the
/// editor's own writer builds the part.
#[test]
fn a_styles_stops_survive_a_save_without_the_package() {
    let body = "<w:p><w:pPr><w:pStyle w:val=\"Header\"/></w:pPr><w:r><w:t>a</w:t></w:r></w:p>";
    let mut doc = read_docx(&docx_with_styles(body, STYLE_TABS_STYLES))
        .expect("read")
        .document;
    doc.source_package = None;
    let saved = save_docx(&doc).expect("save");
    let reopened = read_docx(&saved).expect("reopen").document;
    assert_eq!(seen(paragraph(&reopened, 0)), [CENTER, RIGHT]);
    let styles = part(&saved, STYLES);
    assert!(
        styles.contains("<w:tab w:val=\"center\" w:pos=\"4680\"/>"),
        "{styles}"
    );
}
