//! Issues #217 / #431 / #1073 — an edited paragraph says in the file what it
//! says itself, never what its style gives it, wherever it stands.

use super::*;
use format_docx::test_fixtures::{docx_with_styles, zip_entries};

fn block_on<F: std::future::Future>(fut: F) -> F::Output {
    use std::task::{Context, Poll, Waker};
    let mut cx = Context::from_waker(Waker::noop());
    let mut fut = Box::pin(fut);
    match fut.as_mut().poll(&mut cx) {
        Poll::Ready(v) => v,
        Poll::Pending => panic!("Engine::apply suspended in a native test"),
    }
}

pub(super) fn apply(e: &mut Engine, cmd: Command) -> Event {
    let evt = block_on(e.apply(cmd));
    assert!(!matches!(evt, Event::Error { .. }), "{evt:?}");
    evt
}

/// The boot font, which a recovered engine is sent again.
pub(super) fn load_font(e: &mut Engine) {
    let face = include_bytes!("../../../ts/fonts/LiberationSans-Regular.ttf").to_vec();
    let font = LoadedFont::parse("test-latin".to_string(), face).expect("parse test font");
    e.fonts.insert("test-latin".to_string(), Arc::new(font));
}

pub(super) fn open(bytes: Vec<u8>) -> Engine {
    let mut e = assemble_engine(None, None);
    load_font(&mut e);
    e.layout_cfg = Some(RenderConfig {
        font_id: "test-latin".to_string(),
        base_direction: ShapingDirection::Ltr,
        px_size: 16.0,
        line_height: 26.0,
        alignment: Alignment::Start,
        scale: 1.0,
        base_scale: 1.0,
        zoom: 1.0,
    });
    let opened = apply(
        &mut e,
        Command::OpenDocument {
            bytes,
            format: DocFormat::Docx,
            name: Some("own.docx".into()),
            defaults: None,
            limits: None,
            password: None,
        },
    );
    assert!(matches!(opened, Event::DocumentLoaded { .. }), "{opened:?}");
    e
}

pub(super) fn part(bytes: &[u8], name: &str) -> String {
    let mut zip = zip::ZipArchive::new(std::io::Cursor::new(bytes)).expect("a package");
    let mut out = String::new();
    if let Ok(mut f) = zip.by_name(name) {
        std::io::Read::read_to_string(&mut f, &mut out).expect("text");
    }
    out
}

pub(super) fn save(e: &mut Engine) -> Vec<u8> {
    match apply(
        e,
        Command::SaveDocument {
            format: DocFormat::Docx,
        },
    ) {
        Event::DocumentSaved { bytes, .. } => bytes,
        other => panic!("{other:?}"),
    }
}

const STYLES: &str = concat!(
    "<w:docDefaults><w:pPrDefault><w:pPr><w:spacing w:after=\"160\" w:line=\"259\" w:lineRule=\"auto\"/></w:pPr></w:pPrDefault></w:docDefaults>",
    "<w:style w:type=\"paragraph\" w:default=\"1\" w:styleId=\"Normal\"><w:name w:val=\"Normal\"/></w:style>",
    "<w:style w:type=\"paragraph\" w:styleId=\"Look\"><w:name w:val=\"Look\"/><w:basedOn w:val=\"Normal\"/><w:pPr>",
    "<w:keepNext/><w:keepLines/><w:widowControl w:val=\"0\"/><w:suppressLineNumbers/>",
    "<w:pBdr><w:top w:val=\"single\" w:sz=\"4\" w:space=\"1\" w:color=\"FF0000\"/><w:bottom w:val=\"single\" w:sz=\"4\" w:space=\"1\" w:color=\"0000FF\"/></w:pBdr>",
    "<w:shd w:val=\"clear\" w:color=\"auto\" w:fill=\"FFFF00\"/>",
    "<w:tabs><w:tab w:val=\"center\" w:pos=\"2880\"/><w:tab w:val=\"right\" w:leader=\"dot\" w:pos=\"5760\"/></w:tabs>",
    "<w:suppressAutoHyphens/>",
    "<w:spacing w:before=\"240\" w:after=\"120\" w:line=\"360\" w:lineRule=\"auto\"/>",
    "<w:ind w:left=\"720\" w:right=\"360\" w:firstLine=\"360\"/><w:contextualSpacing/><w:jc w:val=\"center\"/><w:outlineLvl w:val=\"2\"/>",
    "</w:pPr></w:style>",
    "<w:style w:type=\"paragraph\" w:styleId=\"Rtl\"><w:name w:val=\"Rtl\"/><w:basedOn w:val=\"Normal\"/><w:pPr>",
    "<w:pBdr><w:start w:val=\"single\" w:sz=\"4\" w:space=\"1\" w:color=\"FF0000\"/><w:end w:val=\"nil\"/></w:pBdr><w:bidi/><w:ind w:start=\"720\"/>",
    "</w:pPr></w:style>",
);

const W: &str = "http://schemas.openxmlformats.org/wordprocessingml/2006/main";
const R: &str = "http://schemas.openxmlformats.org/officeDocument/2006/relationships";
const MAIN: &str = "word/document.xml";
const HEADER: &str = "word/header1.xml";

/// Where the paragraph to edit stands.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Place {
    Body,
    Cell,
    Header,
}

impl Place {
    fn part(self) -> &'static str {
        match self {
            Place::Header => HEADER,
            _ => MAIN,
        }
    }

    /// Put the caret into the paragraph.
    fn enter(self, e: &mut Engine) {
        let path = match self {
            Place::Body => BridgeBlockPath::top(1),
            Place::Cell => BridgeBlockPath {
                steps: vec![
                    BridgePathStep::Block { idx: 0 },
                    BridgePathStep::Cell { row: 0, col: 0 },
                    BridgePathStep::Block { idx: 1 },
                ],
            },
            Place::Header => {
                apply(
                    e,
                    Command::EnterHeaderFooter {
                        page: 0,
                        area: bridge::HeaderFooterArea::Header,
                        slot: None,
                    },
                );
                BridgeBlockPath::top(1)
            }
        };
        let at = BridgeLogicalPos { path, offset: 4 };
        apply(
            e,
            Command::SetSelection {
                range: BridgeLogicalRange {
                    start: at.clone(),
                    end: at.clone(),
                },
                caret: at,
            },
        );
    }

    fn paragraphs(self, e: &Engine) -> Vec<engine::Paragraph> {
        let doc = e.undo.current();
        let blocks: Vec<&engine::Block> = match self {
            Place::Body => doc.blocks.iter().collect(),
            Place::Cell => doc.blocks[0].as_table().expect("the table").rows[0].cells[0]
                .blocks
                .iter()
                .collect(),
            Place::Header => doc.headers.values().flatten().collect(),
        };
        blocks
            .into_iter()
            .filter_map(|b| b.as_paragraph().cloned())
            .collect()
    }
}

/// A package whose edited story holds three paragraphs of `style`; the
/// middle one says `own` itself.
fn package(place: Place, style: &str, own: &str) -> Vec<u8> {
    let p = |own: &str, text: &str| {
        format!(
            "<w:p><w:pPr><w:pStyle w:val=\"{style}\"/>{own}</w:pPr><w:r><w:t>{text}</w:t></w:r></w:p>"
        )
    };
    let story = [p("", "alpha one"), p(own, "beta two"), p("", "gamma three")].concat();
    let plain = "<w:p><w:r><w:t>plain</w:t></w:r></w:p>";
    let (body, header) = match place {
        Place::Body => (story, plain.to_string()),
        Place::Cell => (
            format!(
                "<w:tbl><w:tblPr/><w:tblGrid><w:gridCol w:w=\"5000\"/></w:tblGrid><w:tr><w:tc><w:tcPr><w:tcW w:w=\"5000\" w:type=\"dxa\"/></w:tcPr>{story}</w:tc></w:tr></w:tbl>{plain}"
            ),
            plain.to_string(),
        ),
        Place::Header => (plain.to_string(), story),
    };
    let xml = "<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?>\n";
    let document = format!(
        "{xml}<w:document xmlns:w=\"{W}\" xmlns:r=\"{R}\"><w:body>{body}<w:sectPr><w:headerReference w:type=\"default\" r:id=\"rId2\"/><w:pgSz w:w=\"11906\" w:h=\"16838\"/><w:pgMar w:top=\"1440\" w:right=\"1440\" w:bottom=\"1440\" w:left=\"1440\" w:header=\"720\" w:footer=\"720\" w:gutter=\"0\"/></w:sectPr></w:body></w:document>"
    );
    let header = format!("{xml}<w:hdr xmlns:w=\"{W}\" xmlns:r=\"{R}\">{header}</w:hdr>");
    let styles = format!("{xml}<w:styles xmlns:w=\"{W}\">{STYLES}</w:styles>");
    let ct = "application/vnd.openxmlformats-officedocument.wordprocessingml";
    let types = format!(
        "{xml}<Types xmlns=\"http://schemas.openxmlformats.org/package/2006/content-types\"><Default Extension=\"rels\" ContentType=\"application/vnd.openxmlformats-package.relationships+xml\"/><Default Extension=\"xml\" ContentType=\"application/xml\"/><Override PartName=\"/word/document.xml\" ContentType=\"{ct}.document.main+xml\"/><Override PartName=\"/word/styles.xml\" ContentType=\"{ct}.styles+xml\"/><Override PartName=\"/word/header1.xml\" ContentType=\"{ct}.header+xml\"/></Types>"
    );
    let rels = |rows: &[(&str, &str, &str)]| {
        let rows: String = rows
            .iter()
            .map(|(id, kind, target)| {
                format!("<Relationship Id=\"{id}\" Type=\"{R}/{kind}\" Target=\"{target}\"/>")
            })
            .collect();
        format!(
            "{xml}<Relationships xmlns=\"http://schemas.openxmlformats.org/package/2006/relationships\">{rows}</Relationships>"
        )
    };
    let root_rels = rels(&[("rId1", "officeDocument", MAIN)]);
    let doc_rels = rels(&[
        ("rId1", "styles", "styles.xml"),
        ("rId2", "header", "header1.xml"),
    ]);
    zip_entries(vec![
        ("[Content_Types].xml", types.as_bytes()),
        ("_rels/.rels", root_rels.as_bytes()),
        (MAIN, document.as_bytes()),
        ("word/_rels/document.xml.rels", doc_rels.as_bytes()),
        ("word/styles.xml", styles.as_bytes()),
        (HEADER, header.as_bytes()),
    ])
}

/// One edit of a paragraph that says `before` itself, and what it says
/// `after`; the same text for both: the edit changes nothing, not even the
/// undo stack.
struct Case {
    what: &'static str,
    before: &'static str,
    edit: Edit,
    after: &'static str,
}

type Edit = fn(&mut Engine);

fn check(place: Place, style: &str, cases: &[Case]) {
    for case in cases {
        let what = format!("{place:?} / {style} / {}", case.what);
        let source = package(place, style, case.before);
        let mut e = open(source.clone());
        place.enter(&mut e);
        let step = e.undo.current_step();
        (case.edit)(&mut e);
        assert_eq!(
            e.undo.current_step() == step,
            case.before == case.after,
            "{what}: one undo step for a change, none for none"
        );
        let saved = save(&mut e);
        for name in [MAIN, HEADER, "word/styles.xml"] {
            assert_eq!(
                part(&saved, name),
                part(&package(place, style, case.after), name),
                "{what}: {name}"
            );
        }
        let mut again = open(saved);
        let (live, reopened) = (place.paragraphs(&e), place.paragraphs(&again));
        assert_eq!(live.len(), reopened.len(), "{what}");
        for (live, reopened) in live.iter().zip(&reopened) {
            assert_eq!(live.text, reopened.text, "{what}");
            assert_eq!(live.props, reopened.props, "{what}: shown after reopening");
            assert_eq!(
                live.direct_overrides, reopened.direct_overrides,
                "{what}: its own after reopening"
            );
        }
        assert_eq!(
            part(&save(&mut again), place.part()),
            part(&package(place, style, case.after), place.part()),
            "{what}: saved again"
        );
        if case.before != case.after {
            apply(&mut e, Command::Undo);
            assert_eq!(
                part(&save(&mut e), place.part()),
                part(&source, place.part()),
                "{what}: undone"
            );
        }
    }
}

const RED: bridge::Color = bridge::Color {
    r: 255,
    g: 0,
    b: 0,
    a: 255,
};

fn shade(e: &mut Engine, color: Option<bridge::Color>) {
    apply(e, Command::SetParagraphShading { range: None, color });
}

fn stops(e: &mut Engine, stops: &[(f32, bridge::BridgeTabKind)]) {
    let stops = stops
        .iter()
        .map(|&(position_pt, kind)| bridge::BridgeTabStop {
            position_pt,
            kind,
            leader: None,
        })
        .collect();
    apply(e, Command::SetTabStops { range: None, stops });
}

fn stroke(color: bridge::Color) -> Option<bridge::BridgeBorderStroke> {
    Some(bridge::BridgeBorderStroke {
        style: bridge::BridgeBorderStyle::Single,
        size_eighth_pt: 8,
        color: Some(color),
        space_pt: None,
        shadow: None,
    })
}

fn borders(e: &mut Engine, borders: BridgeCellBorders) {
    apply(
        e,
        Command::SetParagraphBorders {
            range: None,
            borders,
            edges: None,
        },
    );
}

/// The borders the picker shows, for an edit that changes one of them.
fn shown_borders(e: &mut Engine) -> BridgeCellBorders {
    let Event::SelectionChanged {
        paragraph_borders, ..
    } = e.selection_changed()
    else {
        panic!("expected SelectionChanged");
    };
    paragraph_borders.unwrap_or_default()
}

fn spacing(e: &mut Engine, multiplier: f32) {
    apply(
        e,
        Command::SetLineSpacing {
            range: None,
            multiplier,
        },
    );
}

fn centre(e: &mut Engine) {
    let align = bridge::Alignment::Center;
    apply(e, Command::SetParagraphAlign { range: None, align });
}

fn step_indent(e: &mut Engine, op: bridge::SelectionFormat) {
    apply(e, Command::FormatSelection { op });
}

use bridge::BridgeTabKind::{Center, Left, Right};

/// Every property a paragraph command sets, over a style that has them all.
fn look_cases() -> Vec<Case> {
    vec![
        Case {
            what: "alignment",
            before: "",
            edit: |e| {
                apply(
                    e,
                    Command::SetParagraphAlign {
                        range: None,
                        align: bridge::Alignment::End,
                    },
                );
            },
            after: "<w:jc w:val=\"right\"/>",
        },
        Case {
            what: "the alignment of the style",
            before: "",
            edit: centre,
            after: "",
        },
        Case {
            what: "back to the alignment of the style",
            before: "<w:jc w:val=\"right\"/>",
            edit: centre,
            after: "",
        },
        Case {
            what: "one side of an indent, the others sent along",
            before: "",
            edit: |e| {
                apply(
                    e,
                    Command::SetParagraphIndent {
                        range: None,
                        start_pt: Some(18.0),
                        end_pt: Some(18.0),
                        first_line_pt: Some(18.0),
                    },
                );
            },
            after: "<w:ind w:left=\"360\"/>",
        },
        Case {
            what: "start indent",
            before: "",
            edit: |e| {
                apply(
                    e,
                    Command::SetParagraphIndent {
                        range: None,
                        start_pt: Some(72.0),
                        end_pt: None,
                        first_line_pt: None,
                    },
                );
            },
            after: "<w:ind w:left=\"1440\"/>",
        },
        Case {
            what: "bigger indent",
            before: "",
            edit: |e| step_indent(e, bridge::SelectionFormat::IndentMore),
            after: "<w:ind w:left=\"1440\"/>",
        },
        Case {
            what: "smaller indent",
            before: "",
            edit: |e| step_indent(e, bridge::SelectionFormat::IndentLess),
            after: "<w:ind w:left=\"0\"/>",
        },
        Case {
            what: "space before",
            before: "",
            edit: |e| {
                apply(
                    e,
                    Command::SetParagraphSpacing {
                        range: None,
                        before_pt: Some(3.0),
                        after_pt: None,
                    },
                );
            },
            after: "<w:spacing w:before=\"60\"/>",
        },
        Case {
            what: "line spacing",
            before: "",
            edit: |e| spacing(e, 2.0),
            after: "<w:spacing w:line=\"480\" w:lineRule=\"auto\"/>",
        },
        Case {
            what: "line spacing back to the style's",
            before: "<w:spacing w:line=\"480\" w:lineRule=\"auto\"/>",
            edit: |e| spacing(e, 0.0),
            after: "",
        },
        Case {
            what: "line spacing back where it is the style's",
            before: "",
            edit: |e| spacing(e, 0.0),
            after: "",
        },
        Case {
            what: "a colour",
            before: "",
            edit: |e| shade(e, Some(RED)),
            after: "<w:shd w:val=\"clear\" w:color=\"auto\" w:fill=\"FF0000\"/>",
        },
        Case {
            what: "no colour",
            before: "",
            edit: |e| shade(e, None),
            after: "<w:shd w:val=\"clear\" w:color=\"auto\" w:fill=\"auto\"/>",
        },
        Case {
            what: "no colour twice",
            before: "<w:shd w:val=\"clear\" w:color=\"auto\" w:fill=\"auto\"/>",
            edit: |e| shade(e, None),
            after: "<w:shd w:val=\"clear\" w:color=\"auto\" w:fill=\"auto\"/>",
        },
        Case {
            what: "one more tab stop",
            before: "",
            edit: |e| stops(e, &[(144.0, Center), (200.0, Left), (288.0, Right)]),
            after: "<w:tabs><w:tab w:val=\"left\" w:pos=\"4000\"/></w:tabs>",
        },
        Case {
            what: "a tab stop dragged",
            before: "",
            edit: |e| stops(e, &[(144.0, Center), (300.0, Right)]),
            after: "<w:tabs><w:tab w:val=\"clear\" w:pos=\"5760\"/><w:tab w:val=\"right\" w:leader=\"dot\" w:pos=\"6000\"/></w:tabs>",
        },
        Case {
            what: "a tab stop dragged off",
            before: "",
            edit: |e| stops(e, &[(288.0, Right)]),
            after: "<w:tabs><w:tab w:val=\"clear\" w:pos=\"2880\"/></w:tabs>",
        },
        Case {
            what: "the tab stops as they are",
            before: "",
            edit: |e| stops(e, &[(144.0, Center), (288.0, Right)]),
            after: "",
        },
        Case {
            what: "a stop of its own taken off again",
            before: "<w:tabs><w:tab w:val=\"left\" w:pos=\"4000\"/></w:tabs>",
            edit: |e| stops(e, &[(144.0, Center), (288.0, Right)]),
            after: "",
        },
        Case {
            what: "one more line around it",
            before: "",
            edit: |e| {
                let left = stroke(RED);
                let shown = shown_borders(e);
                borders(e, BridgeCellBorders { left, ..shown });
            },
            after: "<w:pBdr><w:left w:val=\"single\" w:sz=\"8\" w:space=\"4\" w:color=\"FF0000\"/></w:pBdr>",
        },
        Case {
            what: "one line less",
            before: "",
            edit: |e| {
                let shown = shown_borders(e);
                borders(
                    e,
                    BridgeCellBorders {
                        bottom: None,
                        ..shown
                    },
                );
            },
            after: "<w:pBdr><w:bottom w:val=\"none\" w:sz=\"0\"/></w:pBdr>",
        },
    ]
}

#[test]
fn an_edit_writes_only_what_it_changed() {
    check(Place::Body, "Look", &look_cases());
}

/// The same in a cell, a header and a paragraph of the opposite direction.
#[test]
fn so_does_an_edit_in_a_cell_or_a_header() {
    check(Place::Cell, "Look", &look_cases());
    check(Place::Header, "Look", &look_cases());
}

/// `edit` in review mode, saved, opened again and refused gives the file
/// back. Returns whether the saved file recorded a change.
fn refused(place: Place, what: &str, source: &[u8], edit: Edit) -> bool {
    let story = |bytes: &[u8]| part(bytes, place.part());
    let mut e = open(source.to_vec());
    apply(&mut e, Command::ToggleTrackChanges { enabled: true });
    place.enter(&mut e);
    edit(&mut e);
    let changed = save(&mut e);
    let recorded = story(&changed).contains("<w:pPrChange ");
    let mut again = open(changed);
    apply(&mut again, Command::RejectAllRevisions);
    let left = story(&save(&mut again));
    assert_eq!(left, story(source), "{place:?} / {what}");
    recorded
}

/// Issue #1204 — a paragraph whose change was refused in a file opened again
/// says what it said before, and nothing of its style.
#[test]
fn an_edit_refused_in_the_reopened_file_leaves_nothing() {
    for place in [Place::Body, Place::Cell, Place::Header] {
        for case in look_cases() {
            let source = package(place, "Look", case.before);
            let recorded = refused(place, case.what, &source, case.edit);
            assert_eq!(recorded, case.before != case.after, "{}", case.what);
        }
    }
    /* Over the document's defaults alone, and from right to left. */
    for style in ["Normal", "Rtl"] {
        for case in look_cases() {
            let source = package(Place::Body, style, case.before);
            refused(Place::Body, case.what, &source, case.edit);
        }
    }
    /* An item of a list whose number is taken away. */
    fn list(e: &mut Engine, kind: bridge::ListKind) {
        apply(e, Command::ToggleList { range: None, kind });
    }
    let mut e = open(package(Place::Body, "Look", ""));
    Place::Body.enter(&mut e);
    list(&mut e, bridge::ListKind::Number);
    let source = save(&mut e);
    let off = |e: &mut Engine| list(e, bridge::ListKind::Off);
    assert!(refused(Place::Body, "an item", &source, off));
}

/// What the user sets and takes back by hand is the style's again.
#[test]
fn what_is_taken_back_leaves_nothing() {
    use bridge::SelectionFormat::{IndentLess, IndentMore};
    let edits: [(&str, Edit); 3] = [
        ("a list", |e| {
            for kind in [bridge::ListKind::Bullet, bridge::ListKind::Off] {
                apply(e, Command::ToggleList { range: None, kind });
            }
        }),
        ("an indent", |e| {
            for op in [IndentMore, IndentMore, IndentLess, IndentLess] {
                step_indent(e, op);
            }
            spacing(e, 2.0);
            spacing(e, 0.0);
        }),
        ("a line around it", |e| {
            let shown = shown_borders(e);
            borders(e, BridgeCellBorders::default());
            borders(e, shown);
        }),
    ];
    let source = package(Place::Body, "Look", "");
    for (what, edit) in edits {
        let mut e = open(source.clone());
        Place::Body.enter(&mut e);
        edit(&mut e);
        assert_eq!(part(&save(&mut e), MAIN), part(&source, MAIN), "{what}");
    }
}

/// In a cell the table's style stands between the document's defaults and the
/// paragraph: a value is the paragraph's own when it differs from what shows
/// there, also where the defaults say the same.
#[test]
fn a_cell_measures_against_its_table_style() {
    let styles = concat!(
        "<w:docDefaults><w:pPrDefault><w:pPr><w:spacing w:after=\"160\"/><w:jc w:val=\"center\"/></w:pPr></w:pPrDefault></w:docDefaults>",
        "<w:style w:type=\"table\" w:styleId=\"Grid\"><w:name w:val=\"Grid\"/><w:pPr><w:spacing w:after=\"0\"/><w:jc w:val=\"right\"/></w:pPr></w:style>",
    );
    let body = |own: &str| {
        format!(
            "<w:tbl><w:tblPr><w:tblStyle w:val=\"Grid\"/></w:tblPr><w:tblGrid><w:gridCol w:w=\"5000\"/></w:tblGrid><w:tr><w:tc>\
             <w:p>{own}<w:r><w:t>a</w:t></w:r></w:p><w:p>{own}<w:r><w:t>beta</w:t></w:r></w:p></w:tc></w:tr></w:tbl><w:p/>"
        )
    };
    let gap = |e: &mut Engine, after| {
        let (before_pt, after_pt) = (None, Some(after));
        apply(
            e,
            Command::SetParagraphSpacing {
                range: None,
                before_pt,
                after_pt,
            },
        );
    };
    let mut e = open(docx_with_styles(&body(""), styles));
    Place::Cell.enter(&mut e);
    apply(&mut e, Command::SelectAll);
    gap(&mut e, 8.0);
    centre(&mut e);
    let own = "<w:pPr><w:spacing w:after=\"160\"/><w:jc w:val=\"center\"/></w:pPr>";
    let written = |e: &mut Engine| part(&save(e), MAIN);
    let cells = |xml: &str| xml[..xml.find("</w:tbl>").expect("the table")].to_string();
    let want = part(&docx_with_styles(&body(own), styles), MAIN);
    assert_eq!(cells(&written(&mut e)), cells(&want));
    /* And back to what the table's style gives. */
    gap(&mut e, 0.0);
    apply(
        &mut e,
        Command::SetParagraphAlign {
            range: None,
            align: bridge::Alignment::End,
        },
    );
    let back = Place::Cell.paragraphs(&e);
    assert_eq!(
        back[0].props.spacing.after_twips, 160,
        "the model's cascade"
    );
    let want = part(&docx_with_styles(&body(""), styles), MAIN);
    assert_eq!(cells(&written(&mut e)), cells(&want));
}

/// Issue #217 — the point of it all: a later change of the style reaches an
/// edited paragraph, but for what it says itself; also after a crash.
#[test]
fn a_style_edited_later_reaches_an_edited_paragraph() {
    let mut e = open(package(Place::Body, "Look", ""));
    Place::Body.enter(&mut e);
    spacing(&mut e, 2.0);
    stops(&mut e, &[(144.0, Center), (200.0, Left), (288.0, Right)]);
    let red = stroke(RED);
    let shown = shown_borders(&mut e);
    borders(&mut e, BridgeCellBorders { left: red, ..shown });
    apply(
        &mut e,
        Command::InsertText {
            at: None,
            text: "X".into(),
        },
    );
    let Event::Snapshot { bytes, .. } = apply(
        &mut e,
        Command::Snapshot {
            seq: None,
            detach_package: None,
            known_package_hash: None,
            detach_parts: None,
        },
    ) else {
        panic!("expected a snapshot");
    };
    let mut recovered = open(package(Place::Body, "Look", ""));
    apply(
        &mut recovered,
        Command::Recover {
            snapshot: bytes,
            log_tail: vec![],
            renderer_downgrade: None,
            package: None,
        },
    );
    load_font(&mut recovered);
    for (name, e) in [("live", &mut e), ("recovered", &mut recovered)] {
        apply(
            e,
            Command::ModifyStyle {
                style_id: "Look".into(),
                properties: bridge::BridgeStyleProperties {
                    para_props: Some(bridge::BridgeParaPropertiesPatch {
                        alignment: Some(bridge::Alignment::End),
                        line_spacing_multiplier: Some(1.0),
                        indent_start_pt: Some(18.0),
                        space_before_pt: Some(1.0),
                        shading: Some(RED),
                        ..Default::default()
                    }),
                    ..Default::default()
                },
            },
        );
        let saved = save(e);
        let want = package(
            Place::Body,
            "Look",
            concat!(
                "<w:pBdr><w:left w:val=\"single\" w:sz=\"8\" w:space=\"4\" w:color=\"FF0000\"/></w:pBdr>",
                "<w:tabs><w:tab w:val=\"left\" w:pos=\"4000\"/></w:tabs>",
                "<w:spacing w:line=\"480\" w:lineRule=\"auto\"/>",
            ),
        );
        assert_eq!(
            part(&saved, MAIN),
            part(&want, MAIN).replace("beta two", "betaX two"),
            "{name}"
        );
        let again = open(saved);
        let p = Place::Body.paragraphs(&again)[1].clone();
        let shown = &p.props;
        assert_eq!(shown.alignment, Some(engine::Alignment::End), "{name}");
        assert_eq!(shown.shading, Some([255, 0, 0, 255]), "{name}");
        assert_eq!(shown.spacing.before_twips, 20, "{name}");
        assert_eq!(shown.indent.start_twips, 360, "{name}");
        assert_eq!(
            shown.line_height,
            Some(engine::LineHeight::Auto { twips: 480 }),
            "{name}: its own"
        );
        assert_eq!(p.props, Place::Body.paragraphs(e)[1].props, "{name}");
    }
}

/// Issue #217 — a page break the style asks for and the paragraph does not
/// want (the first heading of a document).
#[test]
fn a_page_break_switched_off_stays_off() {
    let styles = STYLES.replace("<w:keepNext/>", "<w:keepNext/><w:pageBreakBefore/>");
    assert_ne!(styles, STYLES);
    let swap = |bytes: Vec<u8>| {
        let names = [
            "[Content_Types].xml",
            "_rels/.rels",
            MAIN,
            "word/_rels/document.xml.rels",
            "word/styles.xml",
            HEADER,
        ];
        let parts: Vec<String> = names
            .iter()
            .map(|n| part(&bytes, n).replace(STYLES, &styles))
            .collect();
        zip_entries(
            names
                .iter()
                .zip(&parts)
                .map(|(n, p)| (*n, p.as_bytes()))
                .collect(),
        )
    };
    let off = "<w:pageBreakBefore w:val=\"0\"/>";
    let mut e = open(swap(package(Place::Body, "Look", off)));
    let breaks = |e: &Engine| -> Vec<bool> {
        Place::Body
            .paragraphs(e)
            .iter()
            .map(|p| p.props.page_break_before_on())
            .collect()
    };
    assert_eq!(breaks(&e), [true, false, true]);
    Place::Body.enter(&mut e);
    apply(
        &mut e,
        Command::SetParagraphAlign {
            range: None,
            align: bridge::Alignment::End,
        },
    );
    let saved = save(&mut e);
    let want = swap(package(
        Place::Body,
        "Look",
        &format!("{off}<w:jc w:val=\"right\"/>"),
    ));
    assert_eq!(part(&saved, MAIN), part(&want, MAIN));
    assert_eq!(breaks(&open(saved)), [true, false, true]);
}

/// A right-to-left style whose lines stand at the start and end of the text.
fn rtl_cases() -> Vec<Case> {
    vec![
        Case {
            what: "line spacing",
            before: "",
            edit: |e| spacing(e, 2.0),
            after: "<w:spacing w:line=\"480\" w:lineRule=\"auto\"/>",
        },
        Case {
            what: "one more line around it",
            before: "",
            edit: |e| {
                let top = stroke(RED);
                let shown = shown_borders(e);
                borders(e, BridgeCellBorders { top, ..shown });
            },
            after: "<w:pBdr><w:top w:val=\"single\" w:sz=\"8\" w:space=\"1\" w:color=\"FF0000\"/></w:pBdr>",
        },
        Case {
            what: "its own start line beside a new one",
            before: "<w:pBdr><w:start w:val=\"single\" w:sz=\"24\" w:space=\"1\" w:color=\"00FF00\"/></w:pBdr>",
            edit: |e| {
                let top = stroke(RED);
                let shown = shown_borders(e);
                borders(e, BridgeCellBorders { top, ..shown });
            },
            after: "<w:pBdr><w:top w:val=\"single\" w:sz=\"8\" w:space=\"1\" w:color=\"FF0000\"/><w:start w:val=\"single\" w:sz=\"24\" w:space=\"1\" w:color=\"00FF00\"/></w:pBdr>",
        },
        Case {
            what: "bigger indent",
            before: "",
            edit: |e| step_indent(e, bridge::SelectionFormat::IndentMore),
            after: "<w:ind w:left=\"1440\"/>",
        },
    ]
}

#[test]
fn right_to_left_edges_keep_their_side() {
    for place in [Place::Body, Place::Cell, Place::Header] {
        check(place, "Rtl", &rtl_cases());
    }
}
