//! Issue #1042 — the class rules of a page's sheets.

use super::{
    MAX_DECLARATIONS, MAX_FROM_RULES, MAX_NAME, MAX_PROPERTIES, MAX_VALUE, Sheet, declarations,
    style_sheets, value_of,
};
use crate::SpanStyle;
use crate::html::{from_html, from_html_blocks, from_html_document};

fn sheet(css: &str) -> Sheet {
    Sheet::new(&[css])
}

fn color(css: &Sheet, element: &str, body: &str) -> Option<String> {
    value_of(&css.declared(element, body), "color").map(str::to_owned)
}

/// Specificity, then order, then the attribute; `!important` over all.
#[test]
fn the_cascade_is_the_one_css_describes() {
    let css = sheet(
        "p.a { color: 3 } .a { color: 2 } p { color: 1 } .b { color: 4 } \
         p.c, li.c { color: 5 } .d { color: 6 !important }",
    );
    let of = |element: &str, body: &str| color(&css, element, body);
    assert_eq!(of("p", "p").as_deref(), Some("1"));
    assert_eq!(of("p", "p class=a").as_deref(), Some("3"), "p.a over .a");
    assert_eq!(of("div", "div class=a").as_deref(), Some("2"));
    assert_eq!(
        of("div", "div class='a b'").as_deref(),
        Some("4"),
        "the later"
    );
    assert_eq!(of("div", "div class='b a'").as_deref(), Some("4"));
    assert_eq!(of("li", "li class=c").as_deref(), Some("5"));
    assert_eq!(of("div", "div"), None);
    let own = "p class=a style='color:7'";
    assert_eq!(of("p", own).as_deref(), Some("7"));
    let important = "p class='a d' style='color:7'";
    assert_eq!(of("p", important).as_deref(), Some("6"));
    let both = "p class='a d' style='color:7 !important'";
    assert_eq!(of("p", both).as_deref(), Some("7"));
    /* Class names keep their case, element names do not. */
    let css = sheet("P.Big { color: 1 }");
    assert_eq!(color(&css, "p", "p class=Big").as_deref(), Some("1"));
    assert_eq!(color(&css, "p", "p class=big"), None);
}

/// What the reader does not know is stepped over whole.
#[test]
fn what_is_no_simple_selector_is_left_alone() {
    let css = sheet(
        "@import url('x.css');\n@charset \"utf-8\";\n\
         @media print { .a { color: 1 } .a { color: 2 } }\n\
         @page WordSection1 { size: 8.5in 11.0in; margin: 1in }\n\
         div.WordSection1 { page: WordSection1 }\n\
         div .a, div > .a, .a:hover, .a::before, #a, *, .a.b, [x] { color: 3 }\n\
         /* .a { color: 4 } */ <!-- .a { background: url(data:;}{) ; color: 5 } -->\n\
         .x { content: \"}\"; color: 6 }\n.y { color: it's; } .z { color: 7 }",
    );
    assert_eq!(color(&css, "p", "p class=a").as_deref(), Some("5"));
    assert_eq!(color(&css, "p", "p class=b"), None);
    assert_eq!(color(&css, "p", "p class=x").as_deref(), Some("6"));
    assert_eq!(color(&css, "p", "p class=z").as_deref(), Some("7"));
}

#[test]
fn a_declaration_list_is_split_where_css_splits_it() {
    let css =
        "Color: red; font-family: 'A;B', serif; background:url(a;b) ; x ;: y; b: 1 ! important";
    let all: Vec<(String, &str)> = declarations(css)
        .map(|(n, v)| (n.into_owned(), v))
        .collect();
    let want = [
        ("color", "red"),
        ("font-family", "'A;B', serif"),
        ("background", "url(a;b)"),
        ("b", "1"),
    ];
    let all: Vec<(&str, &str)> = all.iter().map(|(n, v)| (n.as_str(), *v)).collect();
    assert_eq!(all, want);
}

/// Every `<style>` a browser reads: not the ones for print, not the text of a
/// script or a comment.
#[test]
fn the_sheets_of_a_page() {
    let html = "<head><style>a</style><style media=print>b</style><!-- <style>c</style> -->\
                <script>'<style>d</style>'</script><STYLE type='text/css'>e</STYLE></head>";
    assert_eq!(style_sheets(html), ["a", "e"]);
    assert_eq!(style_sheets("<style>open"), Vec::<&str>::new());
}

/// The look Word, Outlook and Google Docs write into a sheet arrives, by a
/// paste and by an opened file.
#[test]
fn class_rules_dress_a_paste_and_a_file() {
    let html = "<html><head><style>.b{font-weight:bold} p.MsoNormal{font-size:11.0pt}\
                .c1{color:#ff0000;font-style:italic} .pre{display:none}</style></head><body>\
                <div class=\"pre\">preheader</div>\
                <p class=\"b\">x</p><p class='b' style='font-weight:normal'>y</p>\
                <p class=MsoNormal>w</p><p><span class='c1'>z</span></p></body></html>";
    let check = |paras: Vec<crate::Paragraph>| {
        let texts: Vec<&str> = paras.iter().map(|p| p.text.as_str()).collect();
        assert_eq!(texts, ["x", "y", "w", "z"]);
        let look = |i: usize| paras[i].style_at(0);
        assert_eq!(look(0).bold, Some(true));
        assert_ne!(look(1).bold, Some(true));
        assert_eq!(look(2).font_size, Some(11.0));
        let want = SpanStyle {
            color: Some([255, 0, 0, 255]),
            italic: Some(true),
            ..SpanStyle::default()
        };
        assert_eq!((look(3).color, look(3).italic), (want.color, want.italic));
    };
    check(from_html(html));
    let doc = from_html_document(html);
    let paras = doc.blocks.iter().map(|b| match b {
        crate::Block::Paragraph(p) => p.clone(),
        crate::Block::Table(_) => panic!("no table"),
    });
    check(paras.collect());
}

/// Rules are counted, values bounded, and every byte read a fixed number of
/// times: 100 000 of them cost what their bytes cost.
#[test]
fn a_hostile_sheet_is_bounded() {
    let many = |rule: &str, n: usize| rule.repeat(n);
    let rules: String = (0..100_000)
        .map(|i| format!(".c{i}{{color:#00{:04x};font-size:9pt}}", i % 65_536))
        .collect();
    let read = sheet(&rules);
    assert!(read.kept <= MAX_DECLARATIONS + MAX_PROPERTIES);
    assert!(color(&read, "p", "p class=c7").is_some());
    for css in [
        many("{", 200_000),
        many("}", 200_000),
        many("@media{", 100_000),
        many(".a{", 100_000),
        many("/*", 100_000),
        many("(", 200_000),
        many("'", 200_000),
        many("\\", 200_000),
        many(".a,", 100_000) + "{color:1}",
        format!(".a{{{}}}", many("x:y;", 100_000)),
        format!(".a{{x:{}}}", many("y", 200_000)),
        many(".a{x:'", 60_000),
        many("<!--", 100_000),
    ] {
        let _ = sheet(&css);
        let _ = from_html_blocks(&format!("<style>{css}</style><p class=a>t</p>"));
    }
    /* An element with every class, and as many elements. */
    let classes: String = (0..20_000).map(|i| format!("c{i} ")).collect();
    let body = format!("p class='{classes}'");
    assert!(read.declared("p", &body).len() < 4096);
}

/// Issue #1145 — a few letters of markup ask for the rules of sixteen
/// classes: an element gets a bounded part of them, the strongest.
#[test]
fn one_element_gets_a_bounded_part_of_the_sheet() {
    let rule = |class: char| -> String {
        let value = "v".repeat(MAX_VALUE);
        let declared: String = (0..48).map(|n| format!("{class}{n}:{value};")).collect();
        format!(".{class}{{{declared}}}")
    };
    let css: String = ('a'..='p').map(rule).collect();
    let read = sheet(&(css + "p{color:red} .q{color:blue}"));
    let got = read.declared("p", "p class='q a b c d e f g h i j k l m n'");
    assert!(got.len() <= MAX_FROM_RULES, "{}", got.len());
    assert_eq!(value_of(&got, "color"), Some("blue"));
    /* No reader knows such a name, and every element would carry it. */
    let read = sheet(&format!(".a{{{}:1;color:red}}", "x".repeat(MAX_NAME + 1)));
    assert_eq!(read.declared("p", "p class=a"), "color:red;");
}
