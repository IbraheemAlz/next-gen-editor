//! Issue #947 — a chart that was not there before (Insert > Chart).
//!
//! Made here are the smallest chart and the smallest workbook Word opens, one
//! number each. What the chart is to say is put in by the edit every other
//! chart gets ([`edited`]): its formulas, its cells and the table around them
//! are in step by the same rules.

use super::files::{file, rels_to_workbook};
use super::markup::{Edits, parse};
use super::shape::each;
use super::workbook::zipped;
use super::{ChartChoice, ChartData, ChartEditError, ChartSource, WORKBOOK_CONTENT_TYPE, edited};
use crate::media_plan::CHART_CONTENT_TYPE;
use crate::parts::chart::parse_chart_xml;
use crate::schema::family::to_family;
use crate::writer::doc_family;
use engine::chart::DEFAULT_ACCENTS;
use engine::drawing::{Drawing, UnsupportedDrawing};
use engine::html_object::PastedObject;
use engine::{DocumentTree, ImageBlob, InlineKind, InlineObject};
use std::sync::Arc;

const CHART: &str = "http://schemas.openxmlformats.org/drawingml/2006/chart";
const DRAWING: &str = "http://schemas.openxmlformats.org/drawingml/2006/main";
const PLACE: &str = "http://schemas.openxmlformats.org/drawingml/2006/wordprocessingDrawing";
const REL: &str = "http://schemas.openxmlformats.org/officeDocument/2006/relationships";
const SHEET: &str = "http://schemas.openxmlformats.org/spreadsheetml/2006/main";
const HEAD: &str = "<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?>\n";
/// The relationship of the chart to its workbook.
const TO_WORKBOOK: &str = "rId1";

/// A new chart that says `wanted`, `size` EMU large, for a place in the line
/// of `doc`: the object, its files and what the page shows of it. `id` is its
/// number among the drawings.
pub fn new_chart(
    doc: &DocumentTree,
    wanted: &ChartData,
    size: (i64, i64),
    id: u32,
) -> Result<PastedObject, ChartEditError> {
    let mut wanted = wanted.clone();
    wanted.kind = wanted.kind.or(Some(ChartChoice::Column));
    for (i, s) in wanted.series.iter_mut().enumerate() {
        s.source = (i == 0).then_some(0);
    }
    let family = doc_family(doc);
    let least = smallest_chart();
    let least = to_family(&least, family);
    let sheet = zipped(&smallest_workbook()).ok_or(ChartEditError::Unknown)?;
    let made = edited(least.as_bytes(), ChartSource::Workbook(&sheet), &wanted)?;
    let part = match doc.theme {
        Some(_) => made.part,
        None => spelled_out(&made.part).ok_or(ChartEditError::Unknown)?,
    };

    let free = |name: &dyn Fn(u32) -> String| {
        let mut names = (1..).map(name);
        names.find(|n| file(doc, n).is_none()).unwrap_or_default()
    };
    let name = free(&|n| format!("word/charts/nge_chart_{n}.xml"));
    let book = free(&|n| format!("word/embeddings/nge_sheet_{n}.xlsx"));
    let rels = rels_to_workbook(&name, TO_WORKBOOK, &book, family);
    let blob = |content_type: &str, data: Vec<u8>| ImageBlob {
        content_type: content_type.into(),
        data: data.into(),
    };
    let spec = parse_chart_xml(&part, doc.theme.as_deref());
    let (cx, cy) = size;
    let xml = format!(
        "<w:drawing xmlns:r=\"{REL}\" xmlns:wp=\"{PLACE}\" xmlns:a=\"{DRAWING}\" xmlns:c=\"{CHART}\">\
         <wp:inline distT=\"0\" distB=\"0\" distL=\"0\" distR=\"0\"><wp:extent cx=\"{cx}\" cy=\"{cy}\"/>\
         <wp:effectExtent l=\"0\" t=\"0\" r=\"0\" b=\"0\"/><wp:docPr id=\"{id}\" name=\"Chart {id}\"/>\
         <wp:cNvGraphicFramePr/><a:graphic><a:graphicData uri=\"{CHART}\"><c:chart r:id=\"/{name}\"/>\
         </a:graphicData></a:graphic></wp:inline></w:drawing>"
    );
    let object = InlineObject {
        at: 0,
        kind: InlineKind::Image {
            rel_id: String::new(),
            width_emu: cx,
            height_emu: cy,
            media_key: Some(name.clone()),
            framing: Default::default(),
        },
        anchor: None,
        look: None,
        source_xml: Some(to_family(&xml, family).into_owned().into_bytes()),
        drawing: Some(Arc::new(Drawing::unsupported(
            UnsupportedDrawing::Chart,
            cx,
            cy,
        ))),
    };
    let sheet = blob(WORKBOOK_CONTENT_TYPE, made.workbook.unwrap_or(sheet));
    Ok(PastedObject {
        object,
        parts: vec![
            (name.clone(), blob(CHART_CONTENT_TYPE, part)),
            rels.ok_or(ChartEditError::Unknown)?,
            (book, sheet),
        ],
        charts: vec![(name, Arc::new(spec))],
    })
}

/// The part with its colours spelled out, for a document without a theme:
/// every program has another one in mind then. They are the ones a series
/// without a colour of its own is drawn in here.
pub(super) fn spelled_out(part: &[u8]) -> Option<Vec<u8>> {
    let src = std::str::from_utf8(part).ok()?;
    let root = parse(src)?;
    let mut edits = Edits::default();
    each(&root, &mut |e| {
        if e.name != "schemeClr" {
            return;
        }
        let said = e.value(src, "val").unwrap_or_default();
        let accent = said
            .strip_prefix("accent")
            .and_then(|n| n.parse::<usize>().ok());
        let [r, g, b] = match accent {
            Some(n) => DEFAULT_ACCENTS[(n + 5) % 6],
            None if said == "tx1" => [0; 3],
            None => [255; 3],
        };
        let (more, name) = (e.content(src), e.qname("srgbClr"));
        edits.replace(
            e.all.clone(),
            format!("<{name} val=\"{r:02X}{g:02X}{b:02X}\">{more}</{name}>"),
        );
    });
    Some(edits.applied(src).into_bytes())
}

/// One column over `Sheet1`, in Word's look for a new chart: grey words, light
/// lines, the legend under it. The order of the elements is the schema's.
fn smallest_chart() -> String {
    const GREY: &str = "<a:solidFill><a:schemeClr val=\"tx1\"><a:lumMod val=\"65000\"/>\
         <a:lumOff val=\"35000\"/></a:schemeClr></a:solidFill>";
    const LIGHT: &str = "<a:ln w=\"9525\"><a:solidFill><a:schemeClr val=\"tx1\">\
         <a:lumMod val=\"15000\"/><a:lumOff val=\"85000\"/></a:schemeClr></a:solidFill></a:ln>";
    let cell = |holder: &str, kind: &str, at: &str, format: &str, said: &str| {
        format!(
            "<c:{holder}><c:{kind}Ref><c:f>Sheet1!{at}</c:f><c:{kind}Cache>{format}\
             <c:ptCount val=\"1\"/><c:pt idx=\"0\"><c:v>{said}</c:v></c:pt></c:{kind}Cache>\
             </c:{kind}Ref></c:{holder}>"
        )
    };
    let general = "<c:formatCode>General</c:formatCode>";
    let series = cell("tx", "str", "$B$1", "", "Series 1")
        + "<c:spPr><a:solidFill><a:schemeClr val=\"accent1\"/></a:solidFill></c:spPr>\
           <c:invertIfNegative val=\"0\"/>"
        + &cell("cat", "str", "$A$2", "", "Category 1")
        + &cell("val", "num", "$B$2", general, "1");
    let axis = |kind: &str, ids: [u8; 2], side: &str, grid: &str, line: &str, last: &str| {
        let [own, other] = ids;
        format!(
            "<c:{kind}><c:axId val=\"50000000{own}\"/><c:scaling><c:orientation val=\"minMax\"/>\
             </c:scaling><c:delete val=\"0\"/><c:axPos val=\"{side}\"/>{grid}\
             <c:numFmt formatCode=\"General\" sourceLinked=\"1\"/><c:majorTickMark val=\"none\"/>\
             <c:minorTickMark val=\"none\"/><c:tickLblPos val=\"nextTo\"/>\
             <c:spPr><a:noFill/>{line}</c:spPr><c:crossAx val=\"50000000{other}\"/>\
             <c:crosses val=\"autoZero\"/>{last}</c:{kind}>"
        )
    };
    let below = axis("catAx", [1, 2], "b", "", LIGHT, "");
    let grid = format!("<c:majorGridlines><c:spPr>{LIGHT}</c:spPr></c:majorGridlines>");
    let none = "<a:ln><a:noFill/></a:ln>";
    let between = "<c:crossBetween val=\"between\"/>";
    let beside = axis("valAx", [2, 1], "l", &grid, none, between);
    let title = "<a:pPr><a:defRPr sz=\"1400\" b=\"0\"/></a:pPr><a:r><a:rPr sz=\"1400\" b=\"0\"/>\
         <a:t> </a:t></a:r>";
    format!(
        "{HEAD}<c:chartSpace xmlns:c=\"{CHART}\" xmlns:a=\"{DRAWING}\" xmlns:r=\"{REL}\">\
         <c:date1904 val=\"0\"/><c:roundedCorners val=\"0\"/><c:chart><c:title><c:tx><c:rich>\
         <a:bodyPr/><a:p>{title}</a:p></c:rich></c:tx><c:overlay val=\"0\"/></c:title>\
         <c:autoTitleDeleted val=\"0\"/><c:plotArea><c:layout/><c:barChart><c:barDir val=\"col\"/>\
         <c:grouping val=\"clustered\"/><c:varyColors val=\"0\"/><c:ser><c:idx val=\"0\"/>\
         <c:order val=\"0\"/>{series}</c:ser><c:gapWidth val=\"219\"/><c:overlap val=\"-27\"/>\
         <c:axId val=\"500000001\"/><c:axId val=\"500000002\"/></c:barChart>{below}{beside}\
         </c:plotArea><c:legend><c:legendPos val=\"b\"/><c:overlay val=\"0\"/></c:legend>\
         <c:plotVisOnly val=\"1\"/><c:dispBlanksAs val=\"gap\"/></c:chart>\
         <c:spPr><a:solidFill><a:schemeClr val=\"bg1\"/></a:solidFill>{LIGHT}</c:spPr>\
         <c:txPr><a:bodyPr/><a:p><a:pPr><a:defRPr sz=\"900\">{GREY}</a:defRPr></a:pPr>\
         <a:endParaRPr/></a:p></c:txPr><c:externalData r:id=\"{TO_WORKBOOK}\">\
         <c:autoUpdate val=\"0\"/></c:externalData></c:chartSpace>"
    )
}

/// The workbook of [`smallest_chart`]: `Sheet1` with the four cells, in a
/// table as Word makes one, so that its "Edit Data" shows the chart's block.
fn smallest_workbook() -> Vec<(String, Vec<u8>)> {
    const TYPE: &str = "application/vnd.openxmlformats-officedocument.spreadsheetml";
    const PACKAGE: &str = "http://schemas.openxmlformats.org/package/2006";
    let rels = |kind: &str, to: &str| {
        format!(
            "{HEAD}<Relationships xmlns=\"{PACKAGE}/relationships\"><Relationship Id=\"rId1\" \
             Type=\"{REL}/{kind}\" Target=\"{to}\"/></Relationships>"
        )
    };
    let of = |part: &str, kind: &str| {
        format!("<Override PartName=\"/xl/{part}\" ContentType=\"{TYPE}.{kind}+xml\"/>")
    };
    let types = format!(
        "{HEAD}<Types xmlns=\"{PACKAGE}/content-types\"><Default Extension=\"rels\" \
         ContentType=\"application/vnd.openxmlformats-package.relationships+xml\"/>\
         <Default Extension=\"xml\" ContentType=\"application/xml\"/>{}{}{}</Types>",
        of("workbook.xml", "sheet.main"),
        of("worksheets/sheet1.xml", "worksheet"),
        of("tables/table1.xml", "table"),
    );
    let text = |at: &str, said: &str| {
        format!("<c r=\"{at}\" t=\"inlineStr\"><is><t xml:space=\"preserve\">{said}</t></is></c>")
    };
    let sheet = format!(
        "{HEAD}<worksheet xmlns=\"{SHEET}\" xmlns:r=\"{REL}\"><dimension ref=\"A1:B2\"/><sheetData>\
         <row r=\"1\">{}{}</row><row r=\"2\">{}<c r=\"B2\"><v>1</v></c></row></sheetData>\
         <tableParts count=\"1\"><tablePart r:id=\"rId1\"/></tableParts></worksheet>",
        text("A1", " "),
        text("B1", "Series 1"),
        text("A2", "Category 1"),
    );
    let table = format!(
        "{HEAD}<table xmlns=\"{SHEET}\" id=\"1\" name=\"Table1\" displayName=\"Table1\" \
         ref=\"A1:B2\" totalsRowShown=\"0\"><tableColumns count=\"2\"><tableColumn id=\"1\" \
         name=\" \"/><tableColumn id=\"2\" name=\"Series 1\"/></tableColumns></table>"
    );
    let book = format!(
        "{HEAD}<workbook xmlns=\"{SHEET}\" xmlns:r=\"{REL}\"><sheets><sheet name=\"Sheet1\" \
         sheetId=\"1\" r:id=\"rId1\"/></sheets></workbook>"
    );
    [
        ("[Content_Types].xml", types),
        ("_rels/.rels", rels("officeDocument", "xl/workbook.xml")),
        ("xl/workbook.xml", book),
        (
            "xl/_rels/workbook.xml.rels",
            rels("worksheet", "worksheets/sheet1.xml"),
        ),
        ("xl/worksheets/sheet1.xml", sheet),
        (
            "xl/worksheets/_rels/sheet1.xml.rels",
            rels("table", "../tables/table1.xml"),
        ),
        ("xl/tables/table1.xml", table),
    ]
    .map(|(name, text)| (name.to_string(), text.into_bytes()))
    .into()
}
