//! Issue #922 — random documents for the equality tests of the shortcuts:
//! small pages full of what makes laying out hard. Written as a `.docx` and
//! read by the real reader, so the trees are the ones users open.

use engine::{DocumentTree, NotePosition};
use std::fmt::Write;

/// xorshift64*: the same seed gives the same document on every machine.
pub(crate) struct Rng(u64);

impl Rng {
    pub(crate) fn new(seed: u64) -> Self {
        Self(seed.wrapping_mul(0x9E37_79B9_7F4A_7C15) | 1)
    }

    /// `0..n` (`n > 0`).
    pub(crate) fn below(&mut self, n: usize) -> usize {
        self.0 ^= self.0 >> 12;
        self.0 ^= self.0 << 25;
        self.0 ^= self.0 >> 27;
        ((self.0.wrapping_mul(0x2545_F491_4F6C_DD1D) >> 33) as usize) % n
    }

    /// True `percent` times out of a hundred.
    pub(crate) fn chance(&mut self, percent: usize) -> bool {
        self.below(100) < percent
    }

    pub(crate) fn pick<'a, T>(&mut self, of: &'a [T]) -> &'a T {
        &of[self.below(of.len())]
    }
}

const LATIN: [&str; 12] = [
    "report",
    "of",
    "the",
    "office",
    "in",
    "affluent",
    "district",
    "with",
    "a",
    "careful",
    "measurement",
    "every",
];
const ARABIC: [&str; 6] = ["تقرير", "المكتب", "في", "المدينة", "مع", "قياسات"];

fn words(rng: &mut Rng, n: usize, of: &[&str]) -> String {
    let words: Vec<&str> = (0..n).map(|_| *rng.pick(of)).collect();
    words.join(" ")
}

fn run(props: &str, text: &str) -> String {
    format!(r#"<w:r><w:rPr>{props}</w:rPr><w:t xml:space="preserve">{text}</w:t></w:r>"#)
}

fn field(instruction: &str, result: &str) -> String {
    format!(
        r#"<w:r><w:fldChar w:fldCharType="begin"/></w:r><w:r><w:instrText xml:space="preserve"> {instruction} </w:instrText></w:r><w:r><w:fldChar w:fldCharType="separate"/></w:r><w:r><w:t>{result}</w:t></w:r><w:r><w:fldChar w:fldCharType="end"/></w:r>"#
    )
}

const PIC: &str = "http://schemas.openxmlformats.org/drawingml/2006/picture";
/// The relationship of every part to the one picture.
const PICTURE: (&str, &str, &str) = ("rId9", "image", "media/image1.png");
const WPS: &str = "http://schemas.microsoft.com/office/word/2010/wordprocessingShape";

/// A picture (`words` empty) or a text box holding `words`, in line or with
/// text around it.
fn drawing(rng: &mut Rng, id: usize, words: &str) -> String {
    let (cx, cy) = (
        300_000 + 100_000 * rng.below(12),
        200_000 + 100_000 * rng.below(8),
    );
    let floats = !words.is_empty() || rng.chance(60);
    let (open, close) = if floats {
        let wrap = *rng.pick(&[
            r#"<wp:wrapSquare wrapText="bothSides"/>"#,
            r#"<wp:wrapTopAndBottom/>"#,
            r#"<wp:wrapNone/>"#,
        ]);
        let across = *rng.pick(&["left", "right", "center"]);
        let down = 50_000 * rng.below(20);
        (
            format!(
                r#"<wp:anchor distT="0" distB="0" distL="114300" distR="114300" simplePos="0" relativeHeight="{id}" behindDoc="0" locked="0" layoutInCell="1" allowOverlap="1"><wp:simplePos x="0" y="0"/><wp:positionH relativeFrom="column"><wp:align>{across}</wp:align></wp:positionH><wp:positionV relativeFrom="paragraph"><wp:posOffset>{down}</wp:posOffset></wp:positionV><wp:extent cx="{cx}" cy="{cy}"/>{wrap}"#
            ),
            "</wp:anchor>",
        )
    } else {
        (
            format!(
                r#"<wp:inline distT="0" distB="0" distL="0" distR="0"><wp:extent cx="{cx}" cy="{cy}"/>"#
            ),
            "</wp:inline>",
        )
    };
    let body = if words.is_empty() {
        format!(
            r#"<a:graphicData uri="{PIC}"><pic:pic><pic:nvPicPr><pic:cNvPr id="{id}" name="p"/><pic:cNvPicPr/></pic:nvPicPr><pic:blipFill><a:blip r:embed="rId9"/><a:stretch><a:fillRect/></a:stretch></pic:blipFill><pic:spPr><a:xfrm><a:off x="0" y="0"/><a:ext cx="{cx}" cy="{cy}"/></a:xfrm><a:prstGeom prst="rect"><a:avLst/></a:prstGeom></pic:spPr></pic:pic></a:graphicData>"#
        )
    } else {
        format!(
            r#"<a:graphicData uri="{WPS}"><wps:wsp><wps:cNvSpPr txBox="1"/><wps:spPr><a:xfrm><a:off x="0" y="0"/><a:ext cx="{cx}" cy="{cy}"/></a:xfrm><a:prstGeom prst="rect"><a:avLst/></a:prstGeom></wps:spPr><wps:txbx><w:txbxContent><w:p><w:r><w:t>{words}</w:t></w:r></w:p></w:txbxContent></wps:txbx><wps:bodyPr/></wps:wsp></a:graphicData>"#
        )
    };
    format!(
        r#"<w:r><w:drawing>{open}<wp:docPr id="{id}" name="d{id}"/><a:graphic>{body}</a:graphic>{close}</w:drawing></w:r>"#
    )
}

/// What a document has besides paragraphs and tables. The proofs of a rule
/// that is about none of it leave it out.
#[derive(Clone, Copy, Default)]
pub(crate) struct With {
    pub(crate) notes: bool,
    /// Issue #1079 — a fifth of them longer than a page.
    pub(crate) long_notes: bool,
    pub(crate) drawings: bool,
    pub(crate) sections: bool,
    /// Issue #1080 — sections whose text is not at the top of its page.
    pub(crate) aligned: bool,
    pub(crate) columns: bool,
    pub(crate) tables: bool,
    pub(crate) fields: bool,
    pub(crate) bands: bool,
    /// Issue #185 — half of the tables stand beside the text.
    pub(crate) beside: bool,
}

impl With {
    pub(crate) const EVERYTHING: Self = Self {
        notes: true,
        long_notes: false,
        drawings: true,
        sections: true,
        aligned: false,
        columns: true,
        tables: true,
        fields: true,
        bands: true,
        beside: false,
    };
}

/// `doc` with nothing hidden: the same runs, each of them shown.
pub(crate) fn nothing_hidden(doc: &DocumentTree) -> DocumentTree {
    doc.map_paragraphs(&|p| {
        let mut p = p.clone();
        let mark = p.mark_style.iter_mut().map(|m| &mut **m);
        for style in p.spans.iter_mut().map(|s| &mut s.style).chain(mark) {
            if style.vanish == Some(true) {
                style.vanish = Some(false);
            }
        }
        p
    })
}

struct Writer<'r> {
    rng: &'r mut Rng,
    with: With,
    /// Shapes and notes made so far: their ids.
    drawings: usize,
    footnotes: usize,
    endnotes: usize,
}

impl Writer<'_> {
    /// The runs of a paragraph; `deep` in a table cell, which has fewer notes
    /// (a page has many cells) and no drawings.
    fn runs(&mut self, deep: bool) -> String {
        let arabic = self.rng.chance(15);
        let of: &[&str] = if arabic { &ARABIC } else { &LATIN };
        let mut out = String::new();
        for _ in 0..1 + self.rng.below(3) {
            let look = *self.rng.pick(&[
                "",
                "",
                "<w:b/>",
                r#"<w:sz w:val="30"/>"#,
                r#"<w:color w:val="C00000"/>"#,
                "<w:vanish/>",
            ]);
            let n = 1 + self.rng.below(24);
            let text = words(self.rng, n, of);
            out.push_str(&run(look, &format!("{text} ")));
        }
        if self.with.fields && self.rng.chance(12) {
            let kind = match *self
                .rng
                .pick(&["PAGE", "NUMPAGES", "SECTIONPAGES", "AUTHOR"])
            {
                "AUTHOR" if out.len().is_multiple_of(2) => "SECTION",
                kind => kind,
            };
            out.push_str(&field(kind, "1"));
        }
        let (footnotes, endnotes) = if deep { (4, 2) } else { (12, 4) };
        if self.with.notes && self.rng.chance(footnotes) {
            /* Now and then a second reference to a note (issue #319). */
            let again = self.footnotes > 0 && self.rng.chance(15);
            let id = if again {
                1 + self.rng.below(self.footnotes)
            } else {
                self.footnotes += 1;
                self.footnotes
            };
            let _ = write!(out, r#"<w:r><w:footnoteReference w:id="{id}"/></w:r>"#);
        }
        if self.with.notes && self.rng.chance(endnotes) {
            self.endnotes += 1;
            let id = self.endnotes;
            let _ = write!(out, r#"<w:r><w:endnoteReference w:id="{id}"/></w:r>"#);
        }
        if deep {
            /* Issue #138 — a picture beside the text of its cell. */
            if self.with.drawings && self.rng.chance(8) {
                self.drawings += 1;
                let id = self.drawings;
                out.insert_str(0, &drawing(self.rng, id, ""));
            }
            return out;
        }
        if self.with.drawings && self.rng.chance(8) {
            self.drawings += 1;
            let text = if self.rng.chance(40) {
                let n = 2 + self.rng.below(8);
                words(self.rng, n, &LATIN)
            } else {
                String::new()
            };
            let id = self.drawings;
            out.push_str(&drawing(self.rng, id, &text));
        }
        if self.rng.chance(4) {
            let kind = if self.with.columns && self.rng.chance(50) {
                "column"
            } else {
                "page"
            };
            let _ = write!(out, r#"<w:r><w:br w:type="{kind}"/></w:r>"#);
            out.push_str(&run("", "after the break"));
        }
        out
    }

    fn paragraph(&mut self, deep: bool) -> String {
        let mut props = String::new();
        let style = *self.rng.pick(&["", "", "", "Heading1", "Tight", "Quote"]);
        if !style.is_empty() {
            let _ = write!(props, r#"<w:pStyle w:val="{style}"/>"#);
        }
        for (percent, xml) in [
            (6, "<w:keepNext/>"),
            (5, "<w:keepLines/>"),
            (if deep { 0 } else { 3 }, "<w:pageBreakBefore/>"),
            (5, r#"<w:widowControl w:val="0"/>"#),
        ] {
            if self.rng.chance(percent) {
                props.push_str(xml);
            }
        }
        if self.rng.chance(15) {
            let (list, level) = (1 + self.rng.below(2), self.rng.below(3));
            let _ = write!(
                props,
                r#"<w:numPr><w:ilvl w:val="{level}"/><w:numId w:val="{list}"/></w:numPr>"#
            );
        }
        if self.rng.chance(8) {
            props.push_str(concat!(
                r#"<w:pBdr><w:top w:val="single" w:sz="8" w:space="4"/>"#,
                r#"<w:bottom w:val="single" w:sz="8" w:space="4"/></w:pBdr>"#
            ));
        }
        if self.rng.chance(12) {
            let (before, after) = (60 * self.rng.below(8), 60 * self.rng.below(8));
            let _ = write!(
                props,
                r#"<w:spacing w:before="{before}" w:after="{after}"/>"#
            );
        }
        if self.rng.chance(20) {
            let jc = *self.rng.pick(&["center", "end", "both"]);
            let _ = write!(props, r#"<w:jc w:val="{jc}"/>"#);
        }
        if self.rng.chance(4) {
            props.push_str("<w:rPr><w:vanish/></w:rPr>");
        }
        let runs = if self.rng.chance(8) {
            String::new()
        } else {
            self.runs(deep)
        };
        format!("<w:p><w:pPr>{props}</w:pPr>{runs}</w:p>")
    }

    /// Issue #983 — a paragraph that begins with a dropped letter, mostly of
    /// fewer lines than it: what follows runs beside it.
    fn letter(&mut self) -> String {
        let lines = 2 + self.rng.below(3);
        let count = 1 + self.rng.below(12);
        let text = words(self.rng, count, &LATIN);
        let (exact, size) = (lines * 276, lines * 25);
        let letter = run(&format!(r#"<w:sz w:val="{size}"/>"#), "A");
        format!(
            concat!(
                r#"<w:p><w:pPr><w:keepNext/><w:framePr w:dropCap="drop" w:lines="{}" "#,
                r#"w:hSpace="72" w:wrap="around" w:vAnchor="text" w:hAnchor="text"/>"#,
                r#"<w:spacing w:after="0" w:line="{}" w:lineRule="exact"/></w:pPr>{}</w:p>"#,
                "<w:p>{}</w:p>"
            ),
            lines,
            exact,
            letter,
            run("", &text)
        )
    }

    fn table(&mut self, depth: usize) -> String {
        let cols = 1 + self.rng.below(3);
        let rows = 1 + self.rng.below(if depth == 0 { 14 } else { 3 });
        let headers = self.rng.below(2);
        let merged = self.rng.chance(30);
        let place = match self.with.beside && depth == 0 && self.rng.chance(50) {
            true => self.table_place(),
            false => String::new(),
        };
        let mut out = format!(
            r#"<w:tbl><w:tblPr>{place}<w:tblW w:w="0" w:type="auto"/><w:tblBorders><w:top w:val="single" w:sz="4"/><w:insideH w:val="single" w:sz="4"/><w:bottom w:val="single" w:sz="4"/></w:tblBorders></w:tblPr><w:tblGrid>"#,
        );
        for _ in 0..cols {
            let _ = write!(out, r#"<w:gridCol w:w="{}"/>"#, 5400 / cols);
        }
        out.push_str("</w:tblGrid>");
        for r in 0..rows {
            let mut props = String::new();
            if r < headers {
                props.push_str("<w:tblHeader/>");
            }
            if self.rng.chance(10) {
                props.push_str("<w:cantSplit/>");
            }
            /* Issue #1357 — of a height it states, a cut row's parts have
            each their share. No random number for it, or every document
            would be another one. */
            if (r + 2 * cols) % 5 == 4 {
                let _ = write!(props, r#"<w:trHeight w:val="{}"/>"#, 1200 * cols);
            }
            let _ = write!(out, "<w:tr><w:trPr>{props}</w:trPr>");
            for c in 0..cols {
                let merge = match (merged && c == 0 && r >= headers, r == headers) {
                    (true, true) => r#"<w:vMerge w:val="restart"/>"#,
                    (true, false) if r < headers + 3 => "<w:vMerge/>",
                    _ => "",
                };
                let _ = write!(out, "<w:tc><w:tcPr>{merge}</w:tcPr>");
                if depth == 0 && self.rng.chance(6) {
                    out.push_str(&self.table(1));
                }
                /* A header row that fills the page is worth a try, but not
                every time. */
                if r < headers && self.rng.chance(85) {
                    out.push_str(&format!("<w:p>{}</w:p>", run("<w:b/>", "Head")));
                } else {
                    for _ in 0..1 + self.rng.below(2) {
                        let p = self.paragraph(true);
                        out.push_str(&p);
                    }
                }
                out.push_str("</w:tc>");
            }
            out.push_str("</w:tr>");
        }
        out.push_str("</w:tbl>");
        out
    }

    fn table_place(&mut self) -> String {
        let v_anchor = *self.rng.pick(&["text", "text", "margin", "page"]);
        let h_anchor = *self.rng.pick(&["text", "margin", "page"]);
        let x = match self.rng.chance(40) {
            true => {
                let spec = *self.rng.pick(&["left", "center", "right", "outside"]);
                format!(r#"w:tblpXSpec="{spec}""#)
            }
            false => format!(r#"w:tblpX="{}""#, 300 * self.rng.below(12)),
        };
        let apart = match self.rng.chance(30) {
            true => r#"<w:tblOverlap w:val="never"/>"#,
            false => "",
        };
        format!(
            concat!(
                r#"<w:tblpPr w:leftFromText="140" w:rightFromText="140" w:vertAnchor="{}" "#,
                r#"w:horzAnchor="{}" {} w:tblpY="{}"/>{}"#
            ),
            v_anchor,
            h_anchor,
            x,
            1 + 200 * self.rng.below(12),
            apart
        )
    }

    /// The properties of a section; the pages stay small.
    fn section(&mut self) -> String {
        let mut out = String::from("<w:sectPr>");
        if self.with.bands && self.rng.chance(50) {
            out.push_str(concat!(
                r#"<w:headerReference w:type="default" r:id="rId6"/>"#,
                r#"<w:footerReference w:type="default" r:id="rId7"/>"#
            ));
        }
        let kind = *self.rng.pick(&[
            "nextPage",
            "continuous",
            "continuous",
            "oddPage",
            "evenPage",
        ]);
        let _ = write!(
            out,
            concat!(
                r#"<w:type w:val="{}"/><w:pgSz w:w="7200" w:h="{}"/>"#,
                r#"<w:pgMar w:top="700" w:right="{}" w:bottom="700" w:left="700" "#,
                r#"w:header="300" w:footer="300" w:gutter="0"/>"#
            ),
            kind,
            7200 + 800 * self.rng.below(4),
            700 + 200 * self.rng.below(3),
        );
        /* Issue #1194 — a chapter in front of the number; every other part of
        the document stays the one of its seed. */
        let chapter = match Rng::new(self.rng.0).chance(30) {
            true => r#" w:chapStyle="1" w:chapSep="colon""#,
            false => "",
        };
        let start = match self.rng.chance(20) {
            true => format!(r#" w:start="{}""#, 1 + self.rng.below(9)),
            false => String::new(),
        };
        let _ = write!(out, "<w:pgNumType{start}{chapter}/>");
        if self.rng.chance(15) {
            let restart = *self.rng.pick(&["newPage", "newSection", "continuous"]);
            let _ = write!(out, r#"<w:lnNumType w:countBy="1" w:restart="{restart}"/>"#);
        }
        if self.with.columns && self.rng.chance(35) {
            out.push_str(r#"<w:cols w:num="2" w:space="300"/>"#);
        }
        if self.with.aligned && self.rng.chance(70) {
            let v_align = *self.rng.pick(&["center", "both", "bottom"]);
            let _ = write!(out, r#"<w:vAlign w:val="{v_align}"/>"#);
        }
        if self.with.bands && self.rng.chance(15) {
            out.push_str("<w:titlePg/>");
        }
        out.push_str("</w:sectPr>");
        out
    }
}

const TYPES: &str = concat!(
    r#"<Types xmlns="http://schemas.openxmlformats.org/package/2006/content-types">"#,
    r#"<Default Extension="rels" ContentType="application/vnd.openxmlformats-package.relationships+xml"/>"#,
    r#"<Default Extension="xml" ContentType="application/xml"/><Default Extension="png" ContentType="image/png"/>"#,
    r#"<Override PartName="/word/document.xml" ContentType="application/vnd.openxmlformats-officedocument.wordprocessingml.document.main+xml"/>"#,
    r#"<Override PartName="/word/styles.xml" ContentType="application/vnd.openxmlformats-officedocument.wordprocessingml.styles+xml"/>"#,
    r#"<Override PartName="/word/numbering.xml" ContentType="application/vnd.openxmlformats-officedocument.wordprocessingml.numbering+xml"/>"#,
    r#"<Override PartName="/word/footnotes.xml" ContentType="application/vnd.openxmlformats-officedocument.wordprocessingml.footnotes+xml"/>"#,
    r#"<Override PartName="/word/endnotes.xml" ContentType="application/vnd.openxmlformats-officedocument.wordprocessingml.endnotes+xml"/>"#,
    r#"<Override PartName="/word/header1.xml" ContentType="application/vnd.openxmlformats-officedocument.wordprocessingml.header+xml"/>"#,
    r#"<Override PartName="/word/footer1.xml" ContentType="application/vnd.openxmlformats-officedocument.wordprocessingml.footer+xml"/>"#,
    "</Types>"
);

const STYLES: &str = concat!(
    r#"<w:docDefaults><w:rPrDefault><w:rPr><w:sz w:val="22"/></w:rPr></w:rPrDefault></w:docDefaults>"#,
    r#"<w:style w:type="paragraph" w:default="1" w:styleId="Normal"><w:name w:val="Normal"/></w:style>"#,
    r#"<w:style w:type="paragraph" w:styleId="Heading1"><w:name w:val="heading 1"/><w:basedOn w:val="Normal"/><w:pPr><w:keepNext/><w:spacing w:before="240" w:after="60"/><w:outlineLvl w:val="0"/></w:pPr><w:rPr><w:b/><w:sz w:val="32"/></w:rPr></w:style>"#,
    r#"<w:style w:type="paragraph" w:styleId="Tight"><w:name w:val="Tight"/><w:basedOn w:val="Normal"/><w:pPr><w:spacing w:before="120" w:after="120"/><w:contextualSpacing/></w:pPr></w:style>"#,
    r#"<w:style w:type="paragraph" w:styleId="Quote"><w:name w:val="Quote"/><w:basedOn w:val="Normal"/><w:pPr><w:pBdr><w:left w:val="single" w:sz="12" w:space="6"/></w:pBdr><w:shd w:val="clear" w:fill="EEEEEE"/><w:ind w:left="400" w:right="400"/></w:pPr></w:style>"#
);

/// A document of about `blocks` paragraphs and tables.
pub(crate) fn varied_document(rng: &mut Rng, blocks: usize, with: With) -> DocumentTree {
    let ns = concat!(
        r#"xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main" "#,
        r#"xmlns:r="http://schemas.openxmlformats.org/officeDocument/2006/relationships" "#,
        r#"xmlns:wp="http://schemas.openxmlformats.org/drawingml/2006/wordprocessingDrawing" "#,
        r#"xmlns:a="http://schemas.openxmlformats.org/drawingml/2006/main" "#,
        r#"xmlns:pic="http://schemas.openxmlformats.org/drawingml/2006/picture" "#,
        r#"xmlns:wps="http://schemas.microsoft.com/office/word/2010/wordprocessingShape""#
    );
    let mut w = Writer {
        rng,
        with,
        drawings: 0,
        footnotes: 0,
        endnotes: 0,
    };
    let mut body = String::new();
    for _ in 0..blocks {
        if with.tables && w.rng.chance(12) {
            body.push_str(&w.table(0));
        } else {
            if with.drawings && w.rng.chance(5) {
                body.push_str(&w.letter());
            }
            body.push_str(&w.paragraph(false));
        }
        if with.sections && w.rng.chance(5) {
            let _ = write!(body, "<w:p><w:pPr>{}</w:pPr></w:p>", w.section());
        }
    }
    body.push_str("<w:p/>");
    body.push_str(&w.section());
    let mut notes = |what: &str, mark: &str, n: usize| {
        let mut out = format!("<w:{what}s {ns}>");
        for id in 1..=n {
            let count = match w.rng.below(30) {
                n if with.long_notes && n > 23 => 300 + w.rng.below(600),
                n => 2 + n,
            };
            let text = words(w.rng, count, &LATIN);
            let _ = write!(
                out,
                r#"<w:{what} w:id="{id}"><w:p><w:r><w:{mark}/></w:r><w:r><w:t xml:space="preserve"> {text}</w:t></w:r></w:p></w:{what}>"#
            );
        }
        let _ = write!(out, "</w:{what}s>");
        out
    };
    let (footnotes, endnotes) = (
        notes("footnote", "footnoteRef", w.footnotes),
        notes("endnote", "endnoteRef", w.endnotes),
    );
    let level = |i: usize, format: &str, text: &str| {
        let left = 400 * (i + 1);
        format!(
            r#"<w:lvl w:ilvl="{i}"><w:start w:val="1"/><w:numFmt w:val="{format}"/><w:lvlText w:val="{text}"/><w:pPr><w:ind w:left="{left}" w:hanging="360"/></w:pPr></w:lvl>"#
        )
    };
    let numbering = format!(
        r#"<w:numbering {ns}><w:abstractNum w:abstractNumId="0">{}{}{}</w:abstractNum><w:abstractNum w:abstractNumId="1">{}{}{}</w:abstractNum><w:num w:numId="1"><w:abstractNumId w:val="0"/></w:num><w:num w:numId="2"><w:abstractNumId w:val="1"/></w:num></w:numbering>"#,
        level(0, "decimal", "%1."),
        level(1, "decimal", "%1.%2."),
        level(2, "lowerRoman", "%3)"),
        level(0, "bullet", "•"),
        level(1, "bullet", "–"),
        level(2, "bullet", "•"),
    );
    let rel = |id: &str, kind: &str, target: &str| {
        format!(
            r#"<Relationship Id="{id}" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/{kind}" Target="{target}"/>"#
        )
    };
    let rels = |rows: &[(&str, &str, &str)]| {
        let rows: String = rows.iter().map(|(i, k, t)| rel(i, k, t)).collect();
        format!(
            r#"<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships">{rows}</Relationships>"#
        )
    };
    /* Issue #1317 — and what a page says of the pages around it. */
    let mut apart = Rng::new(w.rng.0);
    let mut said = || match apart.below(4) {
        0 => field("STYLEREF 1", "a title"),
        1 => field("STYLEREF 1 \\l", "a title") + &field("STYLEREF Quote", "a quote"),
        2 => field("STYLEREF 1 \\n", "0") + &field("SECTION", "1"),
        _ => String::new(),
    };
    let more = [said(), said()];
    /* Issue #138 — a letterhead's logo, beside its words and those of the
    body. */
    let mut logo = || match with.drawings && w.rng.chance(50) {
        true => drawing(w.rng, 900, ""),
        false => String::new(),
    };
    let logos = [logo(), logo()];
    let band = |what: &str, text: &str, i: usize| {
        let (logo, more) = (&logos[i], &more[i]);
        format!(
            "<w:{what} {ns}><w:p>{logo}{}{}{}{}{more}</w:p></w:{what}>",
            run("", text),
            field("PAGE", "1"),
            run("", " / "),
            field("NUMPAGES", "1")
        )
    };
    let parts = [
        ("[Content_Types].xml", TYPES.to_string()),
        (
            "_rels/.rels",
            rels(&[("rId1", "officeDocument", "word/document.xml")]),
        ),
        (
            "word/document.xml",
            format!("<w:document {ns}><w:body>{body}</w:body></w:document>"),
        ),
        (
            "word/_rels/document.xml.rels",
            rels(&[
                ("rId1", "styles", "styles.xml"),
                ("rId2", "numbering", "numbering.xml"),
                ("rId3", "footnotes", "footnotes.xml"),
                ("rId4", "endnotes", "endnotes.xml"),
                ("rId6", "header", "header1.xml"),
                ("rId7", "footer", "footer1.xml"),
                PICTURE,
            ]),
        ),
        (
            "word/styles.xml",
            format!("<w:styles {ns}>{STYLES}</w:styles>"),
        ),
        ("word/numbering.xml", numbering),
        ("word/footnotes.xml", footnotes),
        ("word/endnotes.xml", endnotes),
        ("word/header1.xml", band("hdr", "Page ", 0)),
        ("word/footer1.xml", band("ftr", "Sheet ", 1)),
        ("word/_rels/header1.xml.rels", rels(&[PICTURE])),
        ("word/_rels/footer1.xml.rels", rels(&[PICTURE])),
    ];
    let png = format_docx::test_fixtures::flag_png();
    let mut entries: Vec<(&str, &[u8])> = parts
        .iter()
        .map(|(name, xml)| (*name, xml.as_bytes()))
        .collect();
    entries.push(("word/media/image1.png", &png));
    let bytes = format_docx::test_fixtures::zip_entries(entries);
    let mut document = format_docx::read_docx(&bytes)
        .expect("a varied document reads")
        .document;
    /* Issue #1183 — notes between the sections of a page, or below its
    text. */
    if with.notes && rng.chance(40) {
        document.endnote_props.position = Some(NotePosition::SectEnd);
    }
    if with.notes && rng.chance(20) {
        document.footnote_props.position = Some(NotePosition::BeneathText);
    }
    /* Issue #929 — footnotes in columns of their own. */
    if with.notes && with.columns && rng.chance(30) {
        let count = 1 + rng.below(4) as u8;
        document.complete_sections(|section| section.note_columns = count);
    }
    document
}
