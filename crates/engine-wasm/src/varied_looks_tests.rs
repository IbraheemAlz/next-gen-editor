//! Random paragraphs in every look that letters can have, in both directions
//! and every alignment, through the whole engine: a layout made from the last
//! one is the one made in full, the caches hand out what cold ones make, a
//! saved file opens as the page it was, and every kind of PDF takes them.
//!
//! `SEEDS=80 FROM=10` goes on from the seeds of an ordinary run, `SEED=7` is
//! that one. `PDF_DIR` keeps the files that were exported, for a look at them.

use super::cache_after_commands_tests::as_with_cold_caches;
use super::incremental_layout::same_page;
use super::incremental_layout_tests::{
    Twins, first_difference, place, range_at, select, something,
};
use super::own_formatting_tests::save;
use super::picture_command_tests::send;
use super::varied_documents::Rng;
use super::*;
use bridge::{
    BridgeBorderStroke, BridgeBorderStyle, EmphasisMark, Ligatures, TextEffectsPatch,
    UnderlineStyle,
};
use format_docx::test_fixtures::zip_entries;
use std::fmt::Write;

const WORDS: [&str; 34] = [
    "report",
    "of",
    "AVATAR",
    "To",
    "affluent",
    "office",
    "fi",
    "We",
    "y.",
    "a",
    "well-known",
    "مرحبا",
    "كتاب",
    "لله",
    "محمد",
    "في",
    "لا",
    "الإسلام",
    "بِسْمِ",
    "كُتِبَ",
    "المدينة",
    "سلام،",
    "٢٥",
    "25",
    "1,234.50",
    "(",
    ")",
    ".",
    "e\u{301}",
    "日本",
    "שלום",
    "12-34",
    "\u{a0}",
    "😀",
];

const LOOKS: [&str; 48] = [
    "<w:b/><w:bCs/>",
    "<w:i/><w:iCs/>",
    "<w:caps/>",
    "<w:smallCaps/>",
    "<w:strike/>",
    "<w:dstrike/>",
    "<w:outline/>",
    "<w:shadow/>",
    "<w:emboss/>",
    "<w:imprint/>",
    "<w:vanish/>",
    "<w:color w:val=\"FF0000\"/>",
    "<w:color w:val=\"auto\"/>",
    "<w:spacing w:val=\"40\"/>",
    "<w:spacing w:val=\"-10\"/>",
    "<w:w w:val=\"150\"/>",
    "<w:w w:val=\"60\"/>",
    "<w:kern w:val=\"2\"/>",
    "<w:kern w:val=\"0\"/>",
    "<w:position w:val=\"12\"/>",
    "<w:position w:val=\"-8\"/>",
    "<w:sz w:val=\"44\"/><w:szCs w:val=\"28\"/>",
    "<w:sz w:val=\"14\"/><w:szCs w:val=\"40\"/>",
    "<w:highlight w:val=\"yellow\"/>",
    "<w:u w:val=\"wave\"/>",
    "<w:u w:val=\"single\" w:color=\"00FF00\"/>",
    "<w:u w:val=\"words\"/>",
    "<w:u w:val=\"wavyDouble\"/>",
    "<w:bdr w:val=\"single\" w:sz=\"8\" w:space=\"1\" w:color=\"0000FF\"/>",
    "<w:bdr w:val=\"double\" w:sz=\"4\" w:space=\"0\"/>",
    "<w:bdr w:val=\"wave\" w:sz=\"6\" w:space=\"0\" w:shadow=\"1\"/>",
    "<w:shd w:val=\"clear\" w:color=\"auto\" w:fill=\"DDEEFF\"/>",
    "<w:vertAlign w:val=\"superscript\"/>",
    "<w:vertAlign w:val=\"subscript\"/>",
    "<w:cs/>",
    "<w:em w:val=\"dot\"/>",
    "<w:em w:val=\"comma\"/>",
    "<w:em w:val=\"underDot\"/>",
    "<w14:ligatures w14:val=\"standard\"/>",
    "<w14:ligatures w14:val=\"all\"/>",
    "<w14:numForm w14:val=\"oldStyle\"/>",
    "<w:rFonts w:ascii=\"Carlito\" w:hAnsi=\"Carlito\" w:cs=\"Carlito\"/>",
    "<w:rFonts w:ascii=\"Amiri\" w:hAnsi=\"Amiri\" w:cs=\"Amiri\"/>",
    "<w:rFonts w:ascii=\"Cairo\" w:hAnsi=\"Cairo\" w:cs=\"Noto Naskh Arabic\"/>",
    "<w:rFonts w:ascii=\"Cairo Light\" w:hAnsi=\"Cairo Light\" w:cs=\"Cairo SemiBold\"/>",
    "<w:rStyle w:val=\"Boxed\"/>",
    "<w:lang w:val=\"tr-TR\" w:bidi=\"ur-PK\"/>",
    "<w:lang w:val=\"ro-RO\" w:bidi=\"sd-Arab-PK\"/>",
];

struct Writer<'a> {
    rng: &'a mut Rng,
}

impl Writer<'_> {
    fn words(&mut self, most: usize) -> String {
        let n = 1 + self.rng.below(most);
        let mut out = String::new();
        for _ in 0..n {
            out.push_str(self.rng.pick::<&str>(&WORDS));
            if self.rng.chance(85) {
                out.push(' ');
            }
        }
        out
    }

    fn look(&mut self) -> String {
        let mut out = String::new();
        for _ in 0..self.rng.below(4) {
            let one = *self.rng.pick::<&str>(&LOOKS);
            let name = one.split([' ', '/']).next().unwrap_or_default();
            if !out.contains(name) {
                out.push_str(one);
            }
        }
        if self.rng.chance(35) {
            out.push_str("<w:rtl/>");
        }
        out
    }

    fn run(&mut self) -> String {
        let look = self.look();
        let inner = match self.rng.below(16) {
            0 => "<w:softHyphen/>".into(),
            1 => "<w:noBreakHyphen/>".into(),
            2 => "<w:br/>".into(),
            3 => "<w:tab/>".into(),
            4 => "<w:sym w:font=\"Wingdings\" w:char=\"F0FC\"/>".into(),
            5 | 6 => {
                let (small, word) = (self.words(1), self.words(1));
                let align =
                    *self
                        .rng
                        .pick(&["center", "distributeLetter", "left", "distributeSpace"]);
                format!(
                    "<w:ruby><w:rubyPr><w:rubyAlign w:val=\"{align}\"/><w:hps w:val=\"12\"/>\
                     <w:hpsRaise w:val=\"20\"/><w:hpsBaseText w:val=\"22\"/><w:lid w:val=\"en-US\"/>\
                     </w:rubyPr><w:rt><w:r><w:rPr><w:sz w:val=\"12\"/></w:rPr><w:t>{}</w:t></w:r></w:rt>\
                     <w:rubyBase><w:r><w:rPr>{look}</w:rPr><w:t>{}</w:t></w:r></w:rubyBase></w:ruby>",
                    small.trim(),
                    word.trim()
                )
            }
            _ => format!("<w:t xml:space=\"preserve\">{}</w:t>", self.words(7)),
        };
        format!("<w:r><w:rPr>{look}</w:rPr>{inner}</w:r>")
    }

    fn paragraph(&mut self) -> String {
        let mut props = String::new();
        if self.rng.chance(12) {
            props.push_str("<w:pStyle w:val=\"Dressed\"/>");
        }
        if self.rng.chance(12) {
            let _ = write!(
                props,
                "<w:numPr><w:ilvl w:val=\"0\"/><w:numId w:val=\"1\"/></w:numPr>"
            );
        }
        if self.rng.chance(12) {
            props.push_str(
                "<w:tabs><w:tab w:val=\"center\" w:pos=\"1400\"/><w:tab w:val=\"right\" \
                 w:leader=\"dot\" w:pos=\"3600\"/></w:tabs>",
            );
        }
        if self.rng.chance(45) {
            props.push_str("<w:bidi/>");
        }
        if self.rng.chance(35) {
            props.push_str(self.rng.pick::<&str>(&[
                "<w:spacing w:line=\"200\" w:lineRule=\"exact\"/>",
                "<w:spacing w:line=\"400\" w:lineRule=\"atLeast\"/>",
                "<w:spacing w:line=\"360\" w:lineRule=\"auto\"/>",
                "<w:spacing w:line=\"180\" w:lineRule=\"auto\" w:after=\"100\"/>",
            ]));
        }
        if self.rng.chance(25) {
            props.push_str(self.rng.pick::<&str>(&[
                "<w:ind w:left=\"400\" w:firstLine=\"300\"/>",
                "<w:ind w:left=\"600\" w:hanging=\"400\" w:right=\"200\"/>",
            ]));
        }
        let jc = *self.rng.pick::<&str>(&[
            "start",
            "end",
            "center",
            "both",
            "both",
            "distribute",
            "lowKashida",
            "highKashida",
        ]);
        let _ = write!(props, "<w:jc w:val=\"{jc}\"/>");
        let mark = self.look();
        let runs: String = (0..self.rng.below(7)).map(|_| self.run()).collect();
        format!("<w:p><w:pPr>{props}<w:rPr>{mark}</w:rPr></w:pPr>{runs}</w:p>")
    }
}

const STYLES: &str = concat!(
    r#"<w:docDefaults><w:rPrDefault><w:rPr><w:rFonts w:ascii="Arial" w:hAnsi="Arial" w:cs="Cairo"/><w:sz w:val="22"/><w:szCs w:val="22"/></w:rPr></w:rPrDefault></w:docDefaults>"#,
    r#"<w:style w:type="paragraph" w:default="1" w:styleId="Normal"><w:name w:val="Normal"/></w:style>"#,
    r#"<w:style w:type="paragraph" w:styleId="Heading1"><w:name w:val="heading 1"/><w:basedOn w:val="Normal"/><w:pPr><w:keepNext/></w:pPr><w:rPr><w:b/><w:shadow/><w:sz w:val="32"/></w:rPr></w:style>"#,
    r#"<w:style w:type="paragraph" w:styleId="Tight"><w:name w:val="Tight"/><w:basedOn w:val="Normal"/><w:rPr><w:kern w:val="4"/><w:em w:val="circle"/></w:rPr></w:style>"#,
    r#"<w:style w:type="paragraph" w:styleId="Quote"><w:name w:val="Quote"/><w:basedOn w:val="Normal"/><w:pPr><w:jc w:val="both"/></w:pPr><w:rPr><w:spacing w:val="20"/></w:rPr></w:style>"#,
    r#"<w:style w:type="paragraph" w:styleId="Dressed"><w:name w:val="Dressed"/><w:basedOn w:val="Normal"/><w:rPr><w:outline/><w:kern w:val="2"/><w:bdr w:val="single" w:sz="4" w:space="0"/></w:rPr></w:style>"#,
    r#"<w:style w:type="character" w:styleId="Boxed"><w:name w:val="Boxed"/><w:rPr><w:bdr w:val="single" w:sz="12" w:space="2"/><w:em w:val="dot"/></w:rPr></w:style>"#
);

fn file(rng: &mut Rng, blocks: usize) -> Vec<u8> {
    let ns = concat!(
        r#"xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main" "#,
        r#"xmlns:mc="http://schemas.openxmlformats.org/markup-compatibility/2006" "#,
        r#"xmlns:w14="http://schemas.microsoft.com/office/word/2010/wordml" mc:Ignorable="w14""#
    );
    let mut w = Writer { rng };
    let mut body: String = (0..blocks).map(|_| w.paragraph()).collect();
    if w.rng.chance(40) {
        let cells: String = (0..2)
            .map(|_| {
                format!(
                    "<w:tc><w:tcPr><w:tcW w:w=\"1900\" w:type=\"dxa\"/></w:tcPr>{}</w:tc>",
                    w.paragraph()
                )
            })
            .collect();
        let _ = write!(
            body,
            "<w:tbl><w:tblPr><w:tblW w:w=\"3800\" w:type=\"dxa\"/></w:tblPr><w:tblGrid>\
             <w:gridCol w:w=\"1900\"/><w:gridCol w:w=\"1900\"/></w:tblGrid><w:tr>{cells}</w:tr></w:tbl>"
        );
    }
    body.push_str(&w.paragraph());
    let document = format!(
        "<w:document {ns}><w:body>{body}<w:sectPr><w:pgSz w:w=\"5400\" w:h=\"5200\"/>\
         <w:pgMar w:top=\"600\" w:right=\"600\" w:bottom=\"600\" w:left=\"600\" w:header=\"300\" \
         w:footer=\"300\" w:gutter=\"0\"/></w:sectPr></w:body></w:document>"
    );
    let styles = format!("<w:styles {ns}>{STYLES}</w:styles>");
    let numbering = format!(
        "<w:numbering {ns}><w:abstractNum w:abstractNumId=\"0\"><w:lvl w:ilvl=\"0\">\
         <w:start w:val=\"1\"/><w:numFmt w:val=\"decimal\"/><w:lvlText w:val=\"%1.\"/><w:pPr>\
         <w:ind w:left=\"500\" w:hanging=\"360\"/></w:pPr></w:lvl></w:abstractNum>\
         <w:num w:numId=\"1\"><w:abstractNumId w:val=\"0\"/></w:num></w:numbering>"
    );
    let settings = format!(
        "<w:settings {ns}>{}<w:defaultTabStop w:val=\"700\"/><w:compat><w:compatSetting \
         w:name=\"compatibilityMode\" w:uri=\"http://schemas.microsoft.com/office/word\" \
         w:val=\"15\"/></w:compat></w:settings>",
        if w.rng.chance(30) {
            "<w:autoHyphenation/>"
        } else {
            ""
        }
    );
    let rel = |id: &str, kind: &str, target: &str| {
        format!(
            r#"<Relationship Id="{id}" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/{kind}" Target="{target}"/>"#
        )
    };
    let rels = |inner: String| {
        format!(
            r#"<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships">{inner}</Relationships>"#
        )
    };
    let types = concat!(
        r#"<Types xmlns="http://schemas.openxmlformats.org/package/2006/content-types">"#,
        r#"<Default Extension="rels" ContentType="application/vnd.openxmlformats-package.relationships+xml"/>"#,
        r#"<Default Extension="xml" ContentType="application/xml"/>"#,
        r#"<Override PartName="/word/document.xml" ContentType="application/vnd.openxmlformats-officedocument.wordprocessingml.document.main+xml"/>"#,
        r#"<Override PartName="/word/styles.xml" ContentType="application/vnd.openxmlformats-officedocument.wordprocessingml.styles+xml"/>"#,
        r#"<Override PartName="/word/numbering.xml" ContentType="application/vnd.openxmlformats-officedocument.wordprocessingml.numbering+xml"/>"#,
        r#"<Override PartName="/word/settings.xml" ContentType="application/vnd.openxmlformats-officedocument.wordprocessingml.settings+xml"/>"#,
        "</Types>"
    );
    zip_entries(vec![
        ("[Content_Types].xml", types.as_bytes()),
        (
            "_rels/.rels",
            rels(rel("rId1", "officeDocument", "word/document.xml")).as_bytes(),
        ),
        (
            "word/_rels/document.xml.rels",
            rels(
                rel("rId1", "styles", "styles.xml")
                    + &rel("rId2", "numbering", "numbering.xml")
                    + &rel("rId3", "settings", "settings.xml"),
            )
            .as_bytes(),
        ),
        ("word/document.xml", document.as_bytes()),
        ("word/styles.xml", styles.as_bytes()),
        ("word/numbering.xml", numbering.as_bytes()),
        ("word/settings.xml", settings.as_bytes()),
    ])
}

/// The faces of the editor's start, the styles and weights in the file of Cairo
/// among them, and one that comes for a document.
fn load_faces(e: &mut Engine) {
    thread_local! {
        static FACES: Vec<Arc<LoadedFont>> = {
            let files: [(&str, &[u8]); 4] = [
                ("amiri", include_bytes!("../../../ts/fonts/Amiri-Regular.ttf")),
                (
                    "noto-naskh",
                    include_bytes!("../../../ts/fonts/NotoNaskhArabic-Regular.ttf"),
                ),
                ("cairo", include_bytes!("../../../ts/public/fonts/Cairo-Regular.ttf")),
                (
                    "carlito",
                    include_bytes!("../../../ts/public/fonts/Carlito-Regular.ttf"),
                ),
            ];
            let mut faces = Vec::new();
            for (id, bytes) in files {
                let face = LoadedFont::parse(id.into(), bytes.to_vec()).expect("a face");
                faces.extend(face.other_styles());
                faces.extend(face.named_weights());
                faces.push(face);
            }
            faces.into_iter().map(Arc::new).collect()
        };
    }
    for face in FACES.with(Clone::clone) {
        e.fonts.insert(face.id().to_string(), face);
    }
    let of = |ids: &[&str]| ids.iter().map(|s| s.to_string()).collect::<Vec<_>>();
    use text_pipeline::Script;
    e.font_priority = HashMap::from([
        (Script::Latin, of(&["test-latin"])),
        (Script::Arabic, of(&["amiri", "noto-naskh"])),
        (Script::Common, of(&["test-latin"])),
    ]);
}

fn opened(bytes: Vec<u8>) -> Engine {
    let mut e = super::own_formatting_tests::open(bytes);
    load_faces(&mut e);
    e.layout_cache = new_layout_cache();
    *e.layout_snapshot.borrow_mut() = None;
    *e.layout_memory.borrow_mut() = None;
    e
}

fn effects(rng: &mut Rng) -> TextAttrsPatch {
    let mut p = TextEffectsPatch::default();
    let mut out = TextAttrsPatch::default();
    let on = Some(rng.chance(70));
    match rng.below(17) {
        0 => p.hidden = on,
        1 => p.spacing_pt = Some(*rng.pick(&[2.0, -0.5, 0.0])),
        2 => p.scale_pct = Some(*rng.pick(&[150.0, 66.0, 100.0])),
        3 => p.position_pt = Some(*rng.pick(&[4.0, -3.0, 0.0])),
        4 => p.double_strike = on,
        5 => p.outline = on,
        6 => p.shadow = on,
        7 => p.emboss = on,
        8 => p.imprint = on,
        9 | 10 => {
            p.border = Some(BridgeBorderStroke {
                size_eighth_pt: *rng.pick(&[4, 12]),
                style: *rng.pick(&[
                    BridgeBorderStyle::Single,
                    BridgeBorderStyle::Double,
                    BridgeBorderStyle::None,
                ]),
                color: None,
                space_pt: Some(*rng.pick(&[0, 2])),
                shadow: None,
            });
        }
        11 => {
            p.emphasis =
                Some(*rng.pick(&[EmphasisMark::Dot, EmphasisMark::Comma, EmphasisMark::None]));
        }
        12 => p.kerning_from_pt = Some(*rng.pick(&[0.0, 1.0, 12.0])),
        13 => {
            p.ligatures = Some(Ligatures {
                standard: rng.chance(60),
                contextual: rng.chance(30),
                historical: false,
                discretional: rng.chance(30),
            });
        }
        14 => out.underline = Some(*rng.pick(&[UnderlineStyle::Wavy, UnderlineStyle::Words])),
        15 => out.font_size = Some(*rng.pick(&[8.0, 11.0, 20.0])),
        _ => out.bold = on,
    }
    out.effects = Some(p);
    out
}

/// What somebody does to letters.
fn dressing(rng: &mut Rng, doc: &DocumentTree) -> Vec<Command> {
    let at = place(rng, doc);
    let (start, end) = ordered(at.clone(), place(rng, doc));
    let selected = select(start, end);
    match rng.below(8) {
        0..=4 => vec![
            selected,
            Command::ApplyFormattingPatches {
                patches: vec![effects(rng)],
            },
        ],
        5 => vec![Command::SetParagraphAlign {
            range: Some(range_at(&at)),
            align: *rng.pick(&[
                bridge::Alignment::Justify,
                bridge::Alignment::Distribute,
                bridge::Alignment::LowKashida,
                bridge::Alignment::HighKashida,
                bridge::Alignment::Start,
            ]),
        }],
        6 => vec![Command::SetFormattingMarks {
            enabled: rng.chance(20),
            names: Default::default(),
            hidden_text: rng.chance(60),
        }],
        _ => vec![
            select(at.clone(), at),
            Command::InsertText {
                at: None,
                text: (*rng.pick(&["a", "ك", " ", "لا", "VA", "\u{64e}", "."])).into(),
            },
        ],
    }
}

fn seeds(or: u64) -> std::ops::Range<u64> {
    let number = |name: &str| std::env::var(name).ok().and_then(|n| n.parse::<u64>().ok());
    let from = number("SEED").or(number("FROM")).unwrap_or(1);
    let many = if number("SEED").is_some() {
        1
    } else {
        number("SEEDS").unwrap_or(or)
    };
    from..from + many
}

fn doc_of(e: &Engine) -> DocumentTree {
    e.undo.current().clone()
}

#[test]
fn a_dressed_layout_made_from_the_last_one_is_the_one_made_in_full() {
    for seed in seeds(3) {
        let mut rng = Rng::new(seed);
        let doc = doc_of(&opened(file(&mut rng, 14)));
        let mut twins = Twins::new(doc, 1.0e9);
        twins.each(load_faces);
        twins.compare(&format!("seed {seed}: opened"));
        for step in 0..14 {
            let doc = twins.quick.undo.current().clone();
            let cmds = if rng.chance(50) {
                something(&mut rng, &doc)
            } else {
                dressing(&mut rng, &doc)
            };
            for cmd in cmds {
                let short: String = format!("{cmd:?}").chars().take(200).collect();
                twins.apply(&cmd, &format!("seed {seed} step {step}: {short}"));
            }
        }
    }
}

#[test]
fn dressed_text_comes_out_of_the_caches_as_cold_ones_make_it() {
    for seed in seeds(2) {
        let mut rng = Rng::new(seed);
        let mut e = opened(file(&mut rng, 14));
        as_with_cold_caches(&mut e, &format!("seed {seed}: opened"));
        for step in 0..20 {
            let doc = doc_of(&e);
            let cmds = match rng.below(10) {
                0 => vec![Command::Undo, Command::Undo],
                1 => vec![Command::Undo, Command::Undo, Command::Redo],
                2 => something(&mut rng, &doc),
                _ => dressing(&mut rng, &doc),
            };
            let mut what = format!("seed {seed} step {step}:");
            for cmd in cmds {
                what.extend(format!(" {cmd:?}").chars().take(200));
                send(&mut e, cmd);
            }
            as_with_cold_caches(&mut e, &what);
        }
    }
}

/// What a file says is on the page again: laid out from the document in memory
/// and from the file it is saved to, the pages are the same.
#[test]
fn dressed_text_opens_as_the_page_it_was() {
    for seed in seeds(2) {
        let mut rng = Rng::new(seed);
        let mut e = opened(file(&mut rng, 10));
        for step in 0..8 {
            let doc = doc_of(&e);
            for cmd in dressing(&mut rng, &doc) {
                /* What is shown of the marks is no part of the file. */
                if !matches!(cmd, Command::SetFormattingMarks { .. }) {
                    send(&mut e, cmd);
                }
            }
            let again = opened(save(&mut e));
            let pages = |e: &Engine| e.build_pages(1.0, false, None).expect("a layout").0;
            let (was, now) = (pages(&e), pages(&again));
            for (was, now) in was.iter().zip(&now) {
                let same = same_page(was, now);
                assert!(
                    same,
                    "seed {seed} step {step}: {}",
                    first_difference(was, now)
                );
            }
            assert_eq!(was.len(), now.len(), "seed {seed} step {step}");
        }
    }
}

/// Every profile takes it, and so does the painter of the screen.
#[test]
fn dressed_text_is_exported() {
    for seed in seeds(3) {
        let mut rng = Rng::new(seed);
        let mut e = opened(file(&mut rng, 14));
        for _ in 0..4 {
            let doc = doc_of(&e);
            for cmd in dressing(&mut rng, &doc) {
                send(&mut e, cmd);
            }
        }
        for profile in [
            format_pdf::PdfProfile::Plain,
            format_pdf::PdfProfile::A1b,
            format_pdf::PdfProfile::A2u,
            format_pdf::PdfProfile::X3,
            format_pdf::PdfProfile::Ua1,
        ] {
            let evt = e.do_export_pdf(profile);
            let Event::PdfExported { bytes, .. } = evt else {
                panic!("seed {seed}: {evt:?}");
            };
            if let Ok(dir) = std::env::var("PDF_DIR") {
                std::fs::write(format!("{dir}/looks_{seed}_{profile:?}.pdf"), &bytes)
                    .expect("written");
                std::fs::write(
                    format!("{dir}/looks_{seed}.txt"),
                    e.undo.current().to_plain_text(),
                )
                .expect("written");
            }
        }
        let pages = e.build_pages(2.0, false, None).expect("a layout").0;
        let _ = render::scene::build_document_scene(&pages, 0.0);
    }
}
