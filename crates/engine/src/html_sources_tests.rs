//! Issues #1038 / #1042 — whole clipboards of the programs people copy from.
//!
//! Written here in the shape each program uses (its elements, its sheet, its
//! classes), not taken from a real clipboard.

use crate::html::HtmlTarget;
use crate::{
    Alignment, Block, BorderStyle, DocumentTree, Paragraph, SpanStyle, Table, VerticalAlign,
};

fn paste(html: &str) -> Vec<Block> {
    let doc = DocumentTree::from_text("");
    let mut target = HtmlTarget::new(&doc);
    crate::html::from_html_blocks_into(html, &mut target)
}

fn paragraphs(blocks: &[Block]) -> Vec<&Paragraph> {
    blocks
        .iter()
        .filter_map(|b| match b {
            Block::Paragraph(p) => Some(p),
            Block::Table(_) => None,
        })
        .collect()
}

fn texts(blocks: &[Block]) -> Vec<&str> {
    paragraphs(blocks).iter().map(|p| p.text.as_str()).collect()
}

fn table(blocks: &[Block]) -> &Table {
    let table = blocks.iter().find_map(|b| match b {
        Block::Table(t) => Some(t),
        Block::Paragraph(_) => None,
    });
    table.expect("a table")
}

/// The look of the text `at` in `p`.
fn look(p: &Paragraph, at: &str) -> SpanStyle {
    p.style_at(p.text.find(at).expect("the text") as u32)
}

fn size_and_family(style: &SpanStyle) -> (Option<f32>, Option<&str>) {
    let family = style.font_family.as_ref().map(|f| f.display_name());
    (style.font_size, family)
}

/// Word on the desktop: the look of a style is in the sheet, of a run in its
/// `style`, the mark of a paragraph in `<o:p>`.
const WORD: &str = r##"<html xmlns:o="urn:schemas-microsoft-com:office:office"
xmlns:w="urn:schemas-microsoft-com:office:word"
xmlns="http://www.w3.org/TR/REC-html40">
<head>
<meta http-equiv=Content-Type content="text/html; charset=utf-8">
<style>
<!--
 /* Font Definitions */
 @font-face
	{font-family:Calibri;
	panose-1:2 15 5 2 2 2 4 3 2 4;
	mso-font-charset:0;}
 /* Style Definitions */
 p.MsoNormal, li.MsoNormal, div.MsoNormal
	{mso-style-unhide:no;
	mso-style-qformat:yes;
	mso-style-parent:"";
	font-size:11.0pt;
	font-family:"Calibri",sans-serif;}
h1
	{mso-style-link:"Heading 1 Char";
	mso-pagination:widow-orphan lines-together;
	font-size:16.0pt;
	font-family:"Calibri Light",sans-serif;
	color:#2F5496;
	font-weight:normal;}
span.Warning
	{mso-style-name:Warning;
	color:red;}
@page WordSection1
	{size:595.3pt 841.9pt;}
-->
</style>
<!--[if gte mso 10]>
<style>
 /* Style Definitions */
 table.MsoNormalTable
	{mso-style-name:"Table Normal";
	font-size:10.0pt;}
</style>
<![endif]-->
</head>
<body lang=EN-US style='tab-interval:.5in;word-wrap:break-word'>
<!--StartFragment-->

<h1>Report<o:p></o:p></h1>

<p class=MsoNormal>First line<br>
second line with <span class=Warning>red</span> text<o:p></o:p></p>

<p class=MsoNormal><o:p>&nbsp;</o:p></p>

<p class=MsoNormal>Name<span style='mso-tab-count:1'>         </span>Value <b
style='mso-bidi-font-weight:normal'>12<sup>th</sup></b><o:p></o:p></p>

<!--EndFragment-->
</body>
</html>"##;

#[test]
fn word_keeps_its_looks_in_the_sheet() {
    let blocks = paste(WORD);
    assert_eq!(
        texts(&blocks),
        [
            "Report",
            "First line\u{2028}second line with red text",
            "",
            "Name\tValue 12th"
        ]
    );
    let p = paragraphs(&blocks);
    assert_eq!(p[0].style_id.as_deref(), Some("Heading1"));
    let title = look(p[0], "Report");
    assert_eq!(size_and_family(&title), (Some(16.0), Some("Calibri Light")));
    assert_eq!(title.color, Some([0x2f, 0x54, 0x96, 0xff]));
    let line = look(p[1], "second");
    assert_eq!(size_and_family(&line), (Some(11.0), Some("Calibri")));
    assert_eq!(line.color, None);
    assert_eq!(look(p[1], "red").color, Some([0xff, 0, 0, 0xff]));
    assert_eq!(look(p[3], "12").bold, Some(true));
    assert_eq!(look(p[3], "Value").bold, None);
}

/// Word for the web: every element carries its computed look, a line break is
/// a "blob", the paragraph's mark a run.
#[test]
fn word_for_the_web_writes_blobs() {
    let run = |text: &str| {
        format!(
            "<span data-contrast=\"auto\" xml:lang=\"EN-US\" lang=\"EN-US\" class=\"TextRun \
             SCXW9 BCX0\" style=\"margin: 0px; font-size: 11pt; font-family: Aptos, \
             Aptos_EmbeddedFont, sans-serif;\"><span class=\"NormalTextRun SCXW9 BCX0\" \
             style=\"margin: 0px;\">{text}</span></span>"
        )
    };
    let html = format!(
        "<html><body>\r\n<!--StartFragment--><div class=\"OutlineElement Ltr SCXW9 BCX0\" \
         style=\"margin: 0px;\"><p class=\"Paragraph SCXW9 BCX0\" paraid=\"1\" style=\"margin: \
         0px; white-space: pre-wrap; font-weight: normal;\">{}<span class=\"LineBreakBlob BlobObject DragDrop SCXW9 \
         BCX0\" style=\"margin: 0px;\"><span class=\"SCXW9 BCX0\" style=\"white-space: pre \
         !important;\">&nbsp;</span><br class=\"SCXW9 BCX0\" style=\"white-space: pre \
         !important;\"></span>{}<span class=\"EOP SCXW9 BCX0\" data-ccp-props=\"{{}}\" \
         style=\"font-size: 11pt;\">&nbsp;</span></p></div><div class=\"OutlineElement Ltr SCXW9 \
         BCX0\"><p class=\"Paragraph SCXW9 BCX0\"><span class=\"EOP SCXW9 BCX0\">&nbsp;</span>\
         </p></div><!--EndFragment-->\r\n</body>\r\n</html>",
        run("one "),
        run("two")
    );
    let blocks = paste(&html);
    assert_eq!(texts(&blocks), ["one \u{2028}two", ""]);
    let first = look(paragraphs(&blocks)[0], "two");
    assert_eq!(size_and_family(&first), (Some(11.0), Some("Aptos")));
}

/// Google Docs: a `<b>` that is not bold around everything, an empty
/// paragraph as a `<br>` between two.
#[test]
fn google_docs_writes_empty_paragraphs_between() {
    let run = |weight: u32, text: &str| {
        format!(
            "<span style=\"font-size:11pt;font-family:Arial,sans-serif;color:#000000;\
             background-color:transparent;font-weight:{weight};font-style:normal;\
             font-variant:normal;text-decoration:none;vertical-align:baseline;white-space:pre;\
             white-space:pre-wrap;\">{text}</span>"
        )
    };
    let p = "<p dir=\"ltr\" style=\"line-height:1.38;margin-top:0pt;margin-bottom:0pt;\">";
    let html = format!(
        "<meta charset='utf-8'><meta charset=\"utf-8\"><b style=\"font-weight:normal;\" \
         id=\"docs-internal-guid-7f\">{p}{}{}{}{}</p><br>{p}{}</p></b><br \
         class=\"Apple-interchange-newline\">",
        run(700, "Bold"),
        run(400, "  two spaces"),
        run(400, "<br>"),
        run(400, "after"),
        run(400, "next")
    );
    let blocks = paste(&html);
    assert_eq!(
        texts(&blocks),
        ["Bold  two spaces\u{2028}after", "", "next"]
    );
    let first = paragraphs(&blocks)[0];
    assert_eq!(look(first, "Bold").bold, Some(true));
    let plain = look(first, "two");
    assert_eq!((plain.bold, plain.bg_color), (None, None));
    assert_eq!(size_and_family(&plain), (Some(11.0), Some("Arial")));
}

/// Outlook: the desktop one is Word; the new one writes a `<div>` per line.
#[test]
fn outlook_writes_a_div_per_line() {
    let div = "<div class=\"elementToProof\" style=\"font-family: Aptos, Aptos_EmbeddedFont, \
               Aptos_MSFontService, Calibri, Helvetica, sans-serif; font-size: 12pt; \
               color: rgb(0, 0, 0);\">";
    let html = format!("{div}\nHello&nbsp;<b>all</b>,</div>{div}<br></div>{div}See you</div>");
    let blocks = paste(&html);
    assert_eq!(texts(&blocks), ["Hello\u{a0}all,", "", "See you"]);
    let mail = "<div class=WordSection1><p class=MsoNormal><span style='color:#1F497D'>Dear \
                all,<o:p></o:p></span></p><p class=MsoNormal><span style='color:#1F497D'><o:p>\
                &nbsp;</o:p></span></p><p class=MsoNormal>See below.<o:p></o:p></p></div>";
    assert_eq!(texts(&paste(mail)), ["Dear all,", "", "See below."]);
}

/// Excel: every look is a class of the sheet, a line break in a cell has the
/// line's indentation behind it, the fragment starts inside the table.
const EXCEL: &str = r##"<html xmlns:x="urn:schemas-microsoft-com:office:excel">
<head>
<style>
<!--table
	{mso-displayed-decimal-separator:"\.";
	mso-displayed-thousand-separator:"\,";}
@page
	{margin:.75in .7in .75in .7in;}
.font5
	{color:red;
	font-size:9.0pt;}
tr
	{mso-height-source:auto;}
col
	{mso-width-source:auto;}
br
	{mso-data-placement:same-cell;}
td
	{padding-top:1px;
	padding-right:1px;
	padding-left:1px;
	mso-ignore:padding;
	color:black;
	font-size:11.0pt;
	font-weight:400;
	font-style:normal;
	text-decoration:none;
	font-family:Calibri, sans-serif;
	mso-number-format:General;
	text-align:general;
	vertical-align:bottom;
	border:none;
	white-space:nowrap;}
.xl65
	{font-weight:700;
	text-align:center;
	border:.5pt solid windowtext;
	background:yellow;
	mso-pattern:black none;}
.xl66
	{mso-number-format:"\#\,\#\#0\.00";
	border:.5pt solid windowtext;
	white-space:normal;}
-->
</style>
</head>
<body link="#0563C1" vlink="#954F72">
<table border=0 cellpadding=0 cellspacing=0 width=128 style='border-collapse:
 collapse;width:96pt'>
 <col width=64 span=2 style='width:48pt'>
<!--StartFragment-->
 <tr height=20 style='height:15.0pt'>
  <td height=20 class=xl65 width=64 style='height:15.0pt;width:48pt'>Item</td>
  <td class=xl65 width=64 style='border-left:none;width:48pt'>Price</td>
 </tr>
 <tr height=40 style='height:30.0pt'>
  <td height=40 class=xl66 style='height:30.0pt;border-top:none'>Pen<br>
    <font class="font5">blue</font></td>
  <td class=xl66 align=right style='border-top:none;border-left:none'>1,250.00</td>
 </tr>
<!--EndFragment-->
</table>
</body>
</html>"##;

#[test]
fn excel_keeps_every_look_in_a_class() {
    let blocks = paste(EXCEL);
    assert_eq!(blocks.len(), 1, "{:?}", texts(&blocks));
    let t = table(&blocks);
    assert_eq!(t.grid, [960, 960]);
    let cell = |r: usize, c: usize| &t.rows[r].cells[c];
    let text = |r: usize, c: usize| texts(&cell(r, c).blocks).join("|");
    assert_eq!(text(0, 0), "Item");
    assert_eq!(text(1, 0), "Pen\u{2028}blue");
    assert_eq!(text(1, 1), "1,250.00");
    let head = paragraphs(&cell(0, 1).blocks)[0];
    let title = look(head, "Price");
    assert_eq!(title.bold, Some(true));
    assert_eq!(size_and_family(&title), (Some(11.0), Some("Calibri")));
    assert_eq!(head.props.alignment, Some(Alignment::Center));
    assert_eq!(cell(0, 0).props.shading, Some([0xff, 0xff, 0, 0xff]));
    let border = cell(0, 0)
        .props
        .borders
        .as_ref()
        .and_then(|b| b.top.clone());
    let border = border.expect("a border");
    assert_eq!(
        (border.style, border.size_eighth_pt),
        (BorderStyle::Single, 4)
    );
    assert_eq!(cell(0, 0).props.v_align, VerticalAlign::Bottom);
    let pen = paragraphs(&cell(1, 0).blocks)[0];
    let blue = look(pen, "blue");
    assert_eq!(
        (blue.color, blue.font_size),
        (Some([0xff, 0, 0, 0xff]), Some(9.0))
    );
    let price = paragraphs(&cell(1, 1).blocks)[0];
    assert_eq!(price.props.alignment, Some(Alignment::End));
    assert_eq!(look(price, "1").bold, None);
}

/// LibreOffice: `<font>` elements, one class per script, an empty paragraph
/// as a `<br/>`, a rule for paragraphs in a cell (not read: a combinator).
const LIBRE_OFFICE: &str = r##"<!DOCTYPE html PUBLIC "-//W3C//DTD HTML 4.0 Transitional//EN">
<html>
<head>
	<meta http-equiv="content-type" content="text/html; charset=utf-8"/>
	<title>Not text</title>
	<meta name="generator" content="LibreOffice 24.2 (Linux)"/>
	<style type="text/css">
		@page { size: 21cm 29.7cm; margin: 2cm }
		p { line-height: 115%; margin-bottom: 0.25cm; background: transparent }
		td p { orphans: 0; widows: 0; color: #00ff00 }
		h1 { margin-bottom: 0.21cm; background: transparent; page-break-after: avoid }
		h1.western { font-family: "Liberation Sans", sans-serif; font-size: 18pt; font-weight: bold }
		h1.cjk { font-family: "Noto Sans CJK SC"; font-size: 18pt; font-weight: bold }
		a:link { color: #000080; text-decoration: underline }
	</style>
</head>
<body lang="en-US" link="#000080" vlink="#800000" dir="ltr"><h1 class="western">
Title</h1>
<p style="line-height: 100%; margin-bottom: 0cm">Plain <font color="#c9211e"><b>red
bold</b></font>
<font face="Liberation Mono, monospace"><font size="2" style="font-size: 10pt">mono</font></font><br/>
next line</p>
<p style="line-height: 100%; margin-bottom: 0cm"><br/>

</p>
<table width="100%" cellpadding="4" cellspacing="0">
	<col width="128*"/>

	<col width="128*"/>

	<tr valign="top">
		<td width="50%" style="border-top: 1px solid #000000; border-bottom: 1px solid #000000; border-left: 1px solid #000000; border-right: none; padding-top: 0.1cm; padding-bottom: 0.1cm; padding-left: 0.1cm; padding-right: 0cm"><p>
			a</p>
		</td>
		<td width="50%" style="border: 1px solid #000000; padding: 0.1cm"><p>
			b</p>
		</td>
	</tr>
</table>
</body>
</html>"##;

#[test]
fn libre_office_writes_font_elements() {
    let blocks = paste(LIBRE_OFFICE);
    assert_eq!(
        texts(&blocks),
        ["Title", "Plain red bold mono\u{2028}next line", ""]
    );
    let p = paragraphs(&blocks);
    assert_eq!(p[0].style_id.as_deref(), Some("Heading1"));
    let title = look(p[0], "Title");
    assert_eq!(
        size_and_family(&title),
        (Some(18.0), Some("Liberation Sans"))
    );
    let red = look(p[1], "bold");
    assert_eq!(
        (red.bold, red.color),
        (Some(true), Some([0xc9, 0x21, 0x1e, 0xff]))
    );
    let mono = look(p[1], "mono");
    assert_eq!(
        size_and_family(&mono),
        (Some(10.0), Some("Liberation Mono"))
    );
    assert_eq!(look(p[1], "next"), SpanStyle::default());
    let t = table(&blocks);
    assert_eq!((t.rows.len(), t.rows[0].cells.len()), (1, 2));
    let a = paragraphs(&t.rows[0].cells[0].blocks);
    assert_eq!((a.len(), a[0].text.as_str()), (1, "a"));
    assert_eq!(look(a[0], "a").color, None);
}
