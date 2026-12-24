//! Issue #858 — what the reader makes of every Office Math element, of the
//! shapes producers really write, and of hostile ones.

use super::*;
use engine::math::MathNode;
use std::time::{Duration, Instant};

/// `<m:oMath>` around `inner`.
fn omath(inner: &str) -> String {
    format!("<m:oMath>{inner}</m:oMath>")
}

fn read(inner: &str) -> MathFormula {
    read_formula(omath(inner).as_bytes())
}

/// A run of the formula.
fn r(text: &str) -> String {
    format!("<m:r><m:t>{text}</m:t></m:r>")
}

/// The same, upright: a function's name.
fn upright(text: &str) -> String {
    format!("<m:r><m:rPr><m:sty m:val=\"p\"/></m:rPr><m:t>{text}</m:t></m:r>")
}

fn linear(inner: &str) -> String {
    read(inner).linear_text()
}

/// The first node `pick` answers for.
fn find<T>(f: &MathFormula, pick: impl Fn(&MathNode) -> Option<T>) -> T {
    f.nodes().iter().find_map(pick).expect("the node is there")
}

fn run_of(inner: &str) -> MathRun {
    find(&read(inner), |n| match &n.kind {
        MathKind::Run(run) => Some(run.clone()),
        _ => None,
    })
}

/// Every element of §22.1.2, in the form Word writes it, and what the
/// formula says.
#[test]
fn every_element_is_read() {
    let (a, b, c, x) = (r("a"), r("b"), r("c"), r("x"));
    let cases: &[(&str, String, &str)] = &[
        ("run", r("a+b=c"), "a+b=c"),
        (
            "f",
            format!("<m:f><m:num>{a}</m:num><m:den>{b}</m:den></m:f>"),
            "a/b",
        ),
        (
            "f bar",
            format!(
                "<m:f><m:fPr><m:type m:val=\"bar\"/><m:ctrlPr><w:rPr/></m:ctrlPr></m:fPr>\
                 <m:num>{}</m:num><m:den>{b}</m:den></m:f>",
                r("a+1")
            ),
            "(a+1)/b",
        ),
        (
            "f noBar",
            format!(
                "<m:f><m:fPr><m:type m:val=\"noBar\"/></m:fPr><m:num>{a}</m:num>\
                 <m:den>{b}</m:den></m:f>"
            ),
            "a¦b",
        ),
        (
            "sSup",
            format!("<m:sSup><m:e>{x}</m:e><m:sup>{}</m:sup></m:sSup>", r("2")),
            "x^2",
        ),
        (
            "sSub",
            format!("<m:sSub><m:e>{x}</m:e><m:sub>{}</m:sub></m:sSub>", r("i")),
            "x_i",
        ),
        (
            "sSubSup",
            format!("<m:sSubSup><m:e>{x}</m:e><m:sub>{a}</m:sub><m:sup>{b}</m:sup></m:sSubSup>"),
            "x_a^b",
        ),
        (
            "sPre",
            format!("<m:sPre><m:sub>{a}</m:sub><m:sup>{b}</m:sup><m:e>{x}</m:e></m:sPre>"),
            "(_a^b)x",
        ),
        (
            "rad, degree hidden",
            format!(
                "<m:rad><m:radPr><m:degHide m:val=\"1\"/></m:radPr><m:deg>{c}</m:deg>\
                 <m:e>{x}</m:e></m:rad>"
            ),
            "√x",
        ),
        (
            "rad",
            format!("<m:rad><m:deg>{}</m:deg><m:e>{x}</m:e></m:rad>", r("3")),
            "∛x",
        ),
        (
            "nary",
            format!(
                "<m:nary><m:naryPr><m:chr m:val=\"∑\"/><m:limLoc m:val=\"undOvr\"/>\
                 </m:naryPr><m:sub>{}</m:sub><m:sup>{}</m:sup><m:e>{x}</m:e></m:nary>",
                r("i=1"),
                r("n")
            ),
            "∑_(i=1)^n x",
        ),
        (
            "nary, limits hidden",
            format!(
                "<m:nary><m:naryPr><m:subHide/><m:supHide m:val=\"on\"/></m:naryPr>\
                 <m:sub>{a}</m:sub><m:sup>{b}</m:sup><m:e>{x}</m:e></m:nary>"
            ),
            "∫x",
        ),
        ("d", format!("<m:d><m:e>{a}</m:e></m:d>"), "(a)"),
        (
            "d, terms",
            format!(
                "<m:d><m:dPr><m:begChr m:val=\"⟨\"/><m:sepChr m:val=\",\"/>\
                 <m:endChr m:val=\"⟩\"/></m:dPr><m:e>{a}</m:e><m:e>{b}</m:e></m:d>"
            ),
            "⟨a,b⟩",
        ),
        (
            "d, one side",
            format!(
                "<m:d><m:dPr><m:begChr m:val=\"{{\"/><m:endChr m:val=\"\"/></m:dPr>\
                 <m:e>{a}</m:e></m:d>"
            ),
            "{a",
        ),
        (
            "m",
            format!(
                "<m:m><m:mPr><m:mcs><m:mc><m:mcPr><m:count m:val=\"2\"/>\
                 <m:mcJc m:val=\"left\"/></m:mcPr></m:mc></m:mcs></m:mPr>\
                 <m:mr><m:e>{a}</m:e><m:e>{b}</m:e></m:mr>\
                 <m:mr><m:e>{c}</m:e><m:e>{x}</m:e></m:mr></m:m>"
            ),
            "a, b; c, x",
        ),
        (
            "eqArr",
            format!(
                "<m:eqArr><m:e>{}</m:e><m:e>{}</m:e></m:eqArr>",
                r("a&amp;=b"),
                r("c&amp;=x")
            ),
            "a=b; c=x",
        ),
        (
            "func",
            format!(
                "<m:func><m:fName>{}</m:fName><m:e>{x}</m:e></m:func>",
                upright("sin")
            ),
            "sin x",
        ),
        (
            "limLow",
            format!(
                "<m:limLow><m:e>{}</m:e><m:lim>{}</m:lim></m:limLow>",
                upright("lim"),
                r("n→∞")
            ),
            "lim_(n→∞)",
        ),
        (
            "limUpp",
            format!("<m:limUpp><m:e>{a}</m:e><m:lim>{b}</m:lim></m:limUpp>"),
            "a^b",
        ),
        ("acc", format!("<m:acc><m:e>{x}</m:e></m:acc>"), "x\u{302}"),
        (
            "acc, a vector",
            format!("<m:acc><m:accPr><m:chr m:val=\"\u{20D7}\"/></m:accPr><m:e>{x}</m:e></m:acc>"),
            "x\u{20D7}",
        ),
        (
            "bar",
            format!(
                "<m:bar><m:barPr><m:pos m:val=\"top\"/></m:barPr><m:e>{}</m:e></m:bar>",
                r("x+y")
            ),
            "¯(x+y)",
        ),
        ("box", format!("<m:box><m:e>{a}</m:e></m:box>"), "a"),
        (
            "borderBox",
            format!("<m:borderBox><m:e>{a}</m:e></m:borderBox>"),
            "a",
        ),
        (
            "groupChr",
            format!("<m:groupChr><m:e>{}</m:e></m:groupChr>", r("a+b")),
            "⏟(a+b)",
        ),
        ("phant", format!("<m:phant><m:e>{a}</m:e></m:phant>"), "a"),
        (
            "something newer than the reader",
            format!(
                "<m:novel><m:novelPr><m:chr m:val=\"q\"/></m:novelPr><m:e>{a}</m:e>{b}</m:novel>"
            ),
            "ab",
        ),
    ];
    let mut wrong = String::new();
    for (name, xml, want) in cases {
        let got = linear(xml);
        if got != *want {
            wrong.push_str(&format!("{name}: {got:?}, not {want:?}\n"));
        }
        /* The object is what it says it is, not a row of loose runs. */
        let formula = read(xml);
        assert!(formula.is_sound(), "{name}");
        assert!(!formula.is_display(), "{name}");
        if !matches!(*name, "run" | "something newer than the reader") {
            assert!(
                formula.nodes().iter().any(|n| !matches!(
                    n.kind,
                    MathKind::Line | MathKind::Arg(_) | MathKind::Run(_)
                )),
                "{name}: no object"
            );
        }
    }
    assert!(wrong.is_empty(), "{wrong}");
}

/// §22.1.2: what an object is when its properties say nothing.
#[test]
fn absent_properties_are_the_defaults() {
    let kind = |inner: &str| read(inner).node(1).kind.clone();
    let e = format!("<m:e>{}</m:e>", r("x"));
    assert_eq!(
        kind(&format!("<m:nary><m:sub/><m:sup/>{e}</m:nary>")),
        MathKind::Nary {
            operator: Some('∫'),
            limits: None,
            grow: false
        }
    );
    assert_eq!(
        kind(&format!("<m:d>{e}</m:d>")),
        MathKind::Delimiters {
            open: Some('('),
            separator: Some('|'),
            close: Some(')'),
            grow: true
        }
    );
    assert_eq!(
        kind(&format!("<m:groupChr>{e}</m:groupChr>")),
        MathKind::GroupCharacter {
            mark: Some('⏟'),
            above: false,
            mark_on_line: false
        }
    );
    assert_eq!(
        kind(&format!("<m:bar>{e}</m:bar>")),
        MathKind::Bar { above: false }
    );
    assert_eq!(
        kind(&format!("<m:borderBox>{e}</m:borderBox>")),
        MathKind::BorderBox(BoxLines::default())
    );
    assert_eq!(
        kind(&format!("<m:m><m:mr>{e}</m:mr></m:m>")),
        MathKind::Matrix {
            columns: vec![],
            align: MathBlockAlign::Center,
            row_gap: MathGap::Percent(100),
            column_gap: MathGap::Percent(100)
        }
    );
    /* A character with an empty value is no character; one without the
    attribute too. */
    for chr in ["<m:chr m:val=\"\"/>", "<m:chr/>"] {
        assert_eq!(
            kind(&format!("<m:acc><m:accPr>{chr}</m:accPr>{e}</m:acc>")),
            MathKind::Accent { mark: None },
            "{chr}"
        );
    }
}

#[test]
fn properties_are_read() {
    let e = format!("<m:e>{}</m:e>", r("x"));
    let kind = |inner: String| read(&inner).node(1).kind.clone();
    assert_eq!(
        kind(format!(
            "<m:nary><m:naryPr><m:chr m:val=\"∏\"/><m:limLoc m:val=\"subSup\"/>\
             <m:grow m:val=\"1\"/></m:naryPr><m:sub/><m:sup/>{e}</m:nary>"
        )),
        MathKind::Nary {
            operator: Some('∏'),
            limits: Some(LimitPlace::Beside),
            grow: true
        }
    );
    assert_eq!(
        kind(format!(
            "<m:m><m:mPr><m:baseJc m:val=\"top\"/><m:rSpRule m:val=\"3\"/>\
             <m:rSp m:val=\"200\"/><m:cGpRule m:val=\"4\"/><m:cGp m:val=\"3\"/><m:mcs>\
             <m:mc><m:mcPr><m:count m:val=\"2\"/><m:mcJc m:val=\"right\"/></m:mcPr></m:mc>\
             <m:mc><m:mcPr><m:mcJc m:val=\"left\"/></m:mcPr></m:mc></m:mcs></m:mPr>\
             <m:mr>{e}</m:mr></m:m>"
        )),
        MathKind::Matrix {
            columns: vec![
                MathColumnAlign::Right,
                MathColumnAlign::Right,
                MathColumnAlign::Left
            ],
            align: MathBlockAlign::Top,
            row_gap: MathGap::Twips(200),
            column_gap: MathGap::Percent(150)
        }
    );
    assert_eq!(
        kind(format!(
            "<m:eqArr><m:eqArrPr><m:maxDist m:val=\"1\"/><m:baseJc m:val=\"bot\"/>\
             <m:rSpRule m:val=\"1\"/></m:eqArrPr>{e}</m:eqArr>"
        )),
        MathKind::EquationArray {
            align: MathBlockAlign::Bottom,
            row_gap: MathGap::Percent(150),
            full_width: true
        }
    );
    assert_eq!(
        kind(format!(
            "<m:borderBox><m:borderBoxPr><m:hideTop m:val=\"1\"/><m:hideRight/>\
             <m:strikeBLTR m:val=\"true\"/><m:strikeH m:val=\"0\"/></m:borderBoxPr>{e}\
             </m:borderBox>"
        )),
        MathKind::BorderBox(BoxLines {
            top: false,
            right: false,
            strike_rising: true,
            ..BoxLines::default()
        })
    );
    assert_eq!(
        kind(format!(
            "<m:phant><m:phantPr><m:show m:val=\"0\"/><m:zeroWid/></m:phantPr>{e}</m:phant>"
        )),
        MathKind::Phantom {
            show: false,
            zero_width: true,
            zero_ascent: false,
            zero_descent: false
        }
    );
    assert_eq!(
        kind(format!(
            "<m:box><m:boxPr><m:opEmu/><m:diff m:val=\"1\"/></m:boxPr>{e}</m:box>"
        )),
        MathKind::Box {
            operator: true,
            differential: true
        }
    );
    /* `pos` is where the character is, `vertJc` the edge that stands on the
    line; an arrow written over by its label is a character on the line. */
    for (chr, pos, vert, above, on_line) in [
        ("⏞", "top", "bot", true, false),
        ("⏟", "bot", "top", false, false),
        ("→", "top", "", true, true),
        ("⏞", "top", "", true, false),
        ("→", "bot", "bot", false, true),
    ] {
        let vert = match vert {
            "" => String::new(),
            v => format!("<m:vertJc m:val=\"{v}\"/>"),
        };
        assert_eq!(
            kind(format!(
                "<m:groupChr><m:groupChrPr><m:chr m:val=\"{chr}\"/><m:pos m:val=\"{pos}\"/>\
                 {vert}</m:groupChrPr>{e}</m:groupChr>"
            )),
            MathKind::GroupCharacter {
                mark: chr.chars().next(),
                above,
                mark_on_line: on_line
            },
            "{chr} {pos} {vert}"
        );
    }
    /* `<m:argSz>` belongs to the argument it stands in. */
    let sized = read(&format!(
        "<m:sSup><m:e>{}</m:e><m:sup><m:argPr><m:argSz m:val=\"-1\"/></m:argPr>{}</m:sup>\
         </m:sSup>",
        r("x"),
        r("2")
    ));
    let sup = sized.arg(1, MathArg::Sup).expect("sup");
    assert_eq!(sized.node(sup).format.size_step, -1);
}

#[test]
fn runs_carry_their_style_and_formatting() {
    /* The default: a letter is a variable. */
    let plain = run_of(&r("x"));
    assert!(plain.italic && !plain.bold && !plain.normal_text);
    for (sty, bold, italic) in [
        ("p", false, false),
        ("b", true, false),
        ("i", false, true),
        ("bi", true, true),
    ] {
        let run = run_of(&format!(
            "<m:r><m:rPr><m:sty m:val=\"{sty}\"/></m:rPr><w:rPr><w:b/></w:rPr><m:t>x</m:t></m:r>"
        ));
        assert_eq!((run.bold, run.italic), (bold, italic), "{sty}");
    }
    let real = run_of("<m:r><m:rPr><m:scr m:val=\"double-struck\"/></m:rPr><m:t>R</m:t></m:r>");
    assert_eq!(real.alphabet, MathAlphabet::DoubleStruck);
    /* Ordinary text takes its formatting from the run properties. */
    let text = run_of(
        "<m:r><m:rPr><m:nor/></m:rPr><w:rPr><w:rFonts w:ascii=\"Arial\" w:cs=\"Amiri\"/><w:b/>\
         </w:rPr><m:t xml:space=\"preserve\"> if </m:t></m:r>",
    );
    assert!(text.normal_text && text.bold && !text.italic);
    assert_eq!(text.text, " if ");
    assert_eq!(text.font_family.as_deref(), Some("arial"));
    assert_eq!(text.font_family_cs.as_deref(), Some("amiri"));
    /* So does a word run that stands in a formula. */
    let word = run_of("<w:r><w:rPr><w:i/></w:rPr><w:t>where</w:t></w:r>");
    assert!(word.normal_text && word.italic && !word.bold);
    let marks = run_of("<m:r><m:rPr><m:lit/><m:aln/></m:rPr><m:t>=</m:t></m:r>");
    assert!(marks.literal && marks.align_here);

    let f = read(
        "<m:r><w:rPr><w:color w:val=\"FF0000\"/><w:sz w:val=\"48\"/></w:rPr><m:t>x</m:t></m:r>\
         <m:f><m:fPr><m:ctrlPr><w:rPr><w:color w:val=\"0000FF\"/></w:rPr></m:ctrlPr></m:fPr>\
         <m:num/><m:den/></m:f>",
    );
    assert_eq!(f.node(1).format.color, Some([255, 0, 0, 255]));
    assert_eq!(f.node(1).format.half_points, Some(48));
    assert_eq!(f.node(2).format.color, Some([0, 0, 255, 255]));
    /* A tracked change around the object's formatting. */
    let f = read(
        "<m:f><m:fPr><m:ctrlPr><w:ins w:id=\"1\"><w:rPr><w:sz w:val=\"30\"/></w:rPr></w:ins>\
         </m:ctrlPr></m:fPr><m:num/><m:den/></m:f>",
    );
    assert_eq!(f.node(1).format.half_points, Some(30));
}

/// What else a run may hold, and what a reviewer took out.
#[test]
fn run_content_other_than_text() {
    assert_eq!(
        linear("<m:r><m:t>a</m:t><w:tab/><m:t>b</m:t><w:noBreakHyphen/><m:t>c</m:t></m:r>"),
        "a b\u{2011}c"
    );
    assert_eq!(
        linear("<m:r><w:sym w:font=\"Symbol\" w:char=\"F061\"/></m:r>"),
        "α"
    );
    assert_eq!(
        linear("<m:r><m:t>a\n  &lt; &#x62; &amp;\u{FFFC}</m:t></m:r>"),
        "a   < b &"
    );
    assert_eq!(linear("<m:r><m:t><![CDATA[a<b]]></m:t></m:r>"), "a<b");
    assert_eq!(
        linear(&format!(
            "<w:ins w:id=\"1\">{}</w:ins><w:del w:id=\"2\">{}</w:del>\
             <w:moveTo w:id=\"3\">{}</w:moveTo><w:moveFrom w:id=\"4\">{}</w:moveFrom>",
            r("a"),
            r("b"),
            r("c"),
            r("d")
        )),
        "ac"
    );
    assert_eq!(
        linear(&format!(
            "<mc:AlternateContent><mc:Choice Requires=\"unheard\">{}</mc:Choice>\
             <mc:Fallback>{}</mc:Fallback></mc:AlternateContent>",
            r("new"),
            r("old")
        )),
        "old"
    );
    assert_eq!(
        linear("<m:r><w:drawing><w:t>no</w:t></w:drawing><m:t>x</m:t></m:r>"),
        "x"
    );
    /* A bookmark, a proofing mark, a comment's range between the runs. */
    assert_eq!(
        linear(&format!(
            "<w:bookmarkStart w:id=\"0\" w:name=\"b\"/>{}<w:proofErr w:type=\"spellStart\"/>\
             <w:bookmarkEnd w:id=\"0\"/><w:commentRangeStart w:id=\"1\"/>{}",
            r("a"),
            r("b")
        )),
        "ab"
    );
}

#[test]
fn a_display_formula_knows_its_place_and_its_lines() {
    let para = |inner: &str| read_formula(format!("<m:oMathPara>{inner}</m:oMathPara>").as_bytes());
    let one = omath(&r("a"));
    assert!(para(&one).is_display());
    for (jc, want) in [
        ("left", MathJustify::Left),
        ("right", MathJustify::Right),
        ("center", MathJustify::Center),
        ("centerGroup", MathJustify::CenterGroup),
    ] {
        let f = para(&format!(
            "<m:oMathParaPr><m:jc m:val=\"{jc}\"/></m:oMathParaPr>{one}"
        ));
        assert_eq!(f.justify(), want);
    }
    assert_eq!(para(&one).justify(), MathJustify::CenterGroup);

    /* Two formulas are two lines; Word ends the first with a break, which is
    the same line end and not one more. */
    let b = omath(&r("b"));
    assert_eq!(para(&format!("{one}{b}")).linear_text(), "a\nb");
    assert_eq!(
        para(&format!(
            "{}{b}",
            omath(&format!("{}<m:r><w:br/></m:r>", r("a")))
        ))
        .linear_text(),
        "a\nb"
    );
    /* A break inside a formula, two of them, one at its end. */
    let broken = |br: &str| para(&omath(&format!("{}<m:r>{br}</m:r>{}", r("a"), r("b"))));
    assert_eq!(broken("<w:br/>").lines().count(), 2);
    assert_eq!(broken("<w:br/><w:br/>").lines().count(), 3);
    assert_eq!(
        para(&omath(&format!("{}<m:r><w:br/></m:r>", r("a"))))
            .lines()
            .count(),
        1
    );
    /* `<m:brk>` starts a line at an operator. */
    let at_operator = para(&omath(&format!(
        "{}<m:r><m:rPr><m:brk m:alnAt=\"1\"/></m:rPr><m:t>=b</m:t></m:r>",
        r("a")
    )));
    assert_eq!(at_operator.linear_text(), "a\n=b");
    /* Inside an object there are no lines to break. */
    assert_eq!(
        read(&format!(
            "<m:d><m:e>{}<m:r><w:br/></m:r>{}</m:e></m:d>",
            r("a"),
            r("b")
        ))
        .lines()
        .count(),
        1
    );
}

#[test]
fn nothing_to_see_is_no_object() {
    let ns = NamespaceScope::default();
    for xml in [
        "<m:oMath></m:oMath>",
        "<m:oMathPara><m:oMathParaPr><m:jc m:val=\"left\"/></m:oMathParaPr><m:oMath/></m:oMathPara>",
        "<m:oMath><m:r><m:rPr><m:sty m:val=\"p\"/></m:rPr></m:r></m:oMath>",
    ] {
        assert!(formula_object(0, xml.as_bytes(), &ns).is_none(), "{xml}");
    }
    /* An empty fraction is drawn: its rule is there. */
    assert!(formula_object(0, omath("<m:f><m:num/><m:den/></m:f>").as_bytes(), &ns).is_some());
}

/// Hostile formulas: read in bounded time, on a small stack, with the text
/// still there.
#[test]
fn torture() {
    let deep = |n: usize, open: &str, close: &str| {
        omath(&format!("{}{}{}", open.repeat(n), r("x"), close.repeat(n)))
    };
    let wide = |n: usize| omath(&r("ab").repeat(n));
    let cases = [
        (
            "deep fractions",
            deep(5_000, "<m:f><m:num>", "</m:num><m:den/></m:f>"),
        ),
        (
            "deep radicals",
            deep(5_000, "<m:rad><m:deg/><m:e>", "</m:e></m:rad>"),
        ),
        ("deep unknown", deep(50_000, "<m:zz>", "</m:zz>")),
        (
            "deep alternates",
            deep(
                5_000,
                "<mc:AlternateContent><mc:Choice Requires=\"zz\"><m:r/></mc:Choice><mc:Fallback>",
                "</mc:Fallback></mc:AlternateContent>",
            ),
        ),
        (
            "200 levels",
            deep(200, "<m:sSup><m:e>", "</m:e><m:sup/></m:sSup>"),
        ),
        ("wide", wide(100_000)),
        (
            "a matrix of 40 000 cells",
            omath(&format!(
                "<m:m>{}</m:m>",
                format!(
                    "<m:mr>{}</m:mr>",
                    format!("<m:e>{}</m:e>", r("1")).repeat(200)
                )
                .repeat(200)
            )),
        ),
        ("one long text", omath(&r(&"long".repeat(100_000)))),
        (
            "never closed",
            format!("<m:oMath>{}", "<m:f><m:num>".repeat(5_000)),
        ),
    ];
    std::thread::Builder::new()
        .stack_size(256 * 1024)
        .spawn(move || {
            for (name, xml) in cases {
                let start = Instant::now();
                let f = read_formula(xml.as_bytes());
                assert!(f.is_sound(), "{name}");
                assert!(f.linear_text().len() < 512 * 1024, "{name}");
                if name != "never closed" {
                    assert!(!f.is_blank(), "{name}");
                }
                /* What starts over at every tag takes many minutes for one of
                these; the bound leaves room for a busy machine. */
                assert!(
                    start.elapsed() < Duration::from_secs(60),
                    "{name}: {:?}",
                    start.elapsed()
                );
            }
        })
        .expect("thread")
        .join()
        .expect("every formula is read");
}

/// A formula whose namespace was declared between it and the part's root is
/// written with the declaration.
#[test]
fn a_formula_keeps_its_bindings() {
    let xml = "<m:oMath w14:x=\"1\"><m:r><m:t>a</m:t></m:r></m:oMath>";
    let object = |ns: &NamespaceScope| {
        let o = formula_object(0, xml.as_bytes(), ns).expect("a formula");
        String::from_utf8(o.source_xml.expect("bytes")).expect("utf-8")
    };
    let root = |attrs: &str| {
        let doc = format!("<w:document {attrs}/>");
        let mut reader = Reader::from_str(&doc);
        match reader.read_event().expect("root") {
            Event::Empty(e) => NamespaceScope::from_root(&e),
            other => panic!("{other:?}"),
        }
    };
    assert_eq!(
        object(&root("xmlns:w=\"w\" xmlns:m=\"m\" xmlns:w14=\"w14\"")),
        xml
    );
    assert_eq!(
        object(&root("xmlns:w=\"w\" xmlns:w14=\"w14\"")),
        xml.replacen("<m:oMath", &format!("<m:oMath xmlns:m=\"{NS_MATH}\""), 1)
    );
}

#[test]
fn a_pasted_formula_is_taken_without_its_document() {
    let source = "<m:oMathPara xmlns:m=\"http://schemas.openxmlformats.org/officeDocument/2006/math\" \
         xmlns:r=\"r\" w:rsidR=\"00AA\" r:id=\"rId7\"><m:oMathParaPr><m:jc m:val=\"left\"/>\
         </m:oMathParaPr><m:oMath><w:bookmarkStart w:id=\"3\" w:name=\"n\"/><w:ins w:id=\"9\">\
         <m:r><m:rPr><m:sty m:val=\"b\"/></m:rPr><w:rPr><w:rFonts w:ascii=\"Cambria Math\"/>\
         <w:rPrChange w:id=\"4\"><w:rPr/></w:rPrChange></w:rPr><m:t xml:space=\"preserve\">a &amp; b\
         </m:t></m:r></w:ins><w:del w:id=\"5\"><m:r><m:t>old</m:t></m:r></w:del><m:r><w:drawing>\
         <a:blip r:embed=\"rId1\"/></w:drawing><w:commentReference w:id=\"1\"/><m:t>c</m:t></m:r>\
         </m:oMath></m:oMathPara>";
    let object = pasted_formula(source).expect("a formula");
    let InlineKind::Math { formula } = &object.kind else {
        panic!("{:?}", object.kind);
    };
    assert_eq!(formula.linear_text(), "a & bc");
    assert_eq!(formula.justify(), MathJustify::Left);
    let bytes = String::from_utf8(object.source_xml.expect("bytes")).expect("utf-8");
    assert_eq!(
        bytes,
        format!(
            "<m:oMathPara xmlns:m=\"{NS_MATH}\" w:rsidR=\"00AA\"><m:oMathParaPr>\
             <m:jc m:val=\"left\"/></m:oMathParaPr><m:oMath><m:r><m:rPr><m:sty m:val=\"b\"/>\
             </m:rPr><w:rPr><w:rFonts w:ascii=\"Cambria Math\"/></w:rPr>\
             <m:t xml:space=\"preserve\">a &amp; b</m:t></m:r><m:r><m:t>c</m:t></m:r></m:oMath>\
             </m:oMathPara>"
        )
    );
    /* What was pasted once is pasted again unchanged. */
    let again = pasted_formula(&bytes).expect("again");
    assert_eq!(again.source_xml.as_deref(), Some(bytes.as_bytes()));

    let a = omath(&r("a"));
    for bad in [
        String::new(),
        "text".into(),
        format!("{a}{a}"),
        format!("{a}tail"),
        "<w:p/>".into(),
        "<m:oMath><m:r><m:t>a</m:r></m:oMath>".into(),
        "<m:oMath><m:r><m:t>a".into(),
        "<m:oMath m:a=\"1\" m:a=\"2\"><m:r><m:t>a</m:t></m:r></m:oMath>".into(),
        "<m:oMath><m:r><m:t>&nope;</m:t></m:r></m:oMath>".into(),
        "<m:oMath/>".into(),
    ] {
        assert!(pasted_formula(&bad).is_none(), "{bad:?}");
    }
}

/// Nested as no formula is: refused at the bound, not walked to the end, and
/// never a file this reader would not open again.
/// Issue #1002 — the number of an equation goes on counting where it lands;
/// a field that reaches out, or half of one, leaves its text.
#[test]
fn a_pasted_formula_keeps_a_whole_field() {
    let formula = |code: &str, end: &str| {
        format!(
            "<m:oMath><m:r><m:t>a#</m:t></m:r><w:r><w:fldChar w:fldCharType=\"begin\">\
             <w:ffData><w:name w:val=\"n\"/></w:ffData></w:fldChar></w:r><w:r><w:instrText \
             xml:space=\"preserve\"> {code} </w:instrText></w:r><w:r><w:fldChar \
             w:fldCharType=\"separate\"/></w:r><w:r><w:t>4</w:t></w:r>{end}</m:oMath>"
        )
    };
    let end = "<w:r><w:fldChar w:fldCharType=\"end\"/></w:r>";
    let pasted = |xml: &str| {
        let object = pasted_formula(xml).expect("a formula");
        String::from_utf8(object.source_xml.expect("its bytes")).expect("text")
    };
    let kept = pasted(&formula("SEQ Equation \\* ARABIC", end));
    assert_eq!(kept.matches("<w:fldChar").count(), 3, "{kept}");
    assert!(kept.contains(" SEQ Equation \\* ARABIC "), "{kept}");
    assert!(!kept.contains("ffData"), "{kept}");
    for (code, end) in [
        ("INCLUDETEXT c:\\x", end),
        ("DDEAUTO cmd", end),
        ("SEQ Equation", ""),
        ("", end),
    ] {
        let left = pasted(&formula(code, end));
        assert!(
            !left.contains("w:fldChar") && !left.contains("instrText"),
            "{left}"
        );
        assert!(left.contains("<w:t>4</w:t>"), "{left}");
    }
}

#[test]
fn a_pasted_formula_nests_no_deeper_than_a_formula() {
    let nested = |levels: usize, open: &str, close: &str| {
        omath(&(open.repeat(levels) + &r("a") + &close.repeat(levels)))
    };
    let wrapped = |levels| nested(levels, "<w:smartTag>", "</w:smartTag>");
    let roots = |levels| nested(levels, "<m:rad><m:e>", "</m:e></m:rad>");
    assert!(pasted_formula(&wrapped(40)).is_some());
    assert!(pasted_formula(&roots(60)).is_some());
    assert!(pasted_formula(&wrapped(130)).is_none());
    assert!(pasted_formula(&roots(70)).is_none());
    /* Never closed. A reading that starts over at every tag takes minutes
    for it; the bound leaves room for a busy machine. */
    let start = Instant::now();
    let hostile = "<m:oMath>".to_owned() + &"<w:smartTag>".repeat(110_000);
    assert!(pasted_formula(&hostile).is_none());
    assert!(start.elapsed() < Duration::from_secs(20));
}

/// Issue #857 — hidden text is said by every run and every object of a
/// formula, at the place Word gives it in a run's formatting, and by nothing
/// else in the bytes.
#[test]
fn hiding_a_formula_says_so_in_every_run_and_object() {
    const V: &str = "<w:vanish/>";
    let cases = [
        (
            "<m:r><m:t>x</m:t></m:r>",
            "<m:r><w:rPr>V</w:rPr><m:t>x</m:t></m:r>",
        ),
        (
            "<m:r><m:rPr><m:sty m:val=\"p\"/></m:rPr><w:rPr/><m:t>x</m:t></m:r>",
            "<m:r><m:rPr><m:sty m:val=\"p\"/></m:rPr><w:rPr>V</w:rPr><m:t>x</m:t></m:r>",
        ),
        (
            "<m:r><m:rPr/><m:t>x</m:t></m:r><w:r><w:br/></w:r>",
            "<m:r><m:rPr/><w:rPr>V</w:rPr><m:t>x</m:t></m:r><w:r><w:rPr>V</w:rPr><w:br/></w:r>",
        ),
        (
            "<m:r><w:rPr><w:b/><w:vanish w:val=\"0\"/><w:color w:val=\"FF0000\"/><w:rPrChange \
             w:id=\"1\"><w:rPr><w:vanish/></w:rPr></w:rPrChange></w:rPr><m:t>x</m:t></m:r>",
            "<m:r><w:rPr><w:b/>V<w:color w:val=\"FF0000\"/><w:rPrChange \
             w:id=\"1\"><w:rPr><w:vanish/></w:rPr></w:rPrChange></w:rPr><m:t>x</m:t></m:r>",
        ),
        (
            "<m:sSup><m:e><m:r><m:t>x</m:t></m:r></m:e><m:sup/></m:sSup>",
            "<m:sSup><m:sSupPr><m:ctrlPr><w:rPr>V</w:rPr></m:ctrlPr></m:sSupPr><m:e><m:r><w:rPr>V\
             </w:rPr><m:t>x</m:t></m:r></m:e><m:sup/></m:sSup>",
        ),
        (
            "<m:f><m:fPr/><m:num/><m:den/></m:f><m:f><m:fPr><m:type m:val=\"lin\"/></m:fPr>\
             <m:num/><m:den/></m:f>",
            "<m:f><m:fPr><m:ctrlPr><w:rPr>V</w:rPr></m:ctrlPr></m:fPr><m:num/><m:den/></m:f>\
             <m:f><m:fPr><m:type m:val=\"lin\"/><m:ctrlPr><w:rPr>V</w:rPr></m:ctrlPr></m:fPr>\
             <m:num/><m:den/></m:f>",
        ),
        (
            "<m:m><m:mPr><m:mcs><m:mc><m:mcPr><m:count m:val=\"2\"/></m:mcPr></m:mc></m:mcs>\
             <m:ctrlPr><w:ins w:id=\"2\"><w:rPr><w:i/></w:rPr></w:ins></m:ctrlPr></m:mPr><m:mr>\
             <m:e><m:ctrlPr/></m:e></m:mr></m:m>",
            "<m:m><m:mPr><m:mcs><m:mc><m:mcPr><m:count m:val=\"2\"/></m:mcPr></m:mc></m:mcs>\
             <m:ctrlPr><w:ins w:id=\"2\"><w:rPr><w:i/>V</w:rPr></w:ins></m:ctrlPr></m:mPr><m:mr>\
             <m:e><m:ctrlPr><w:rPr>V</w:rPr></m:ctrlPr></m:e></m:mr></m:m>",
        ),
    ];
    let set = |xml: &str, vanish| {
        let xml = Cow::Owned(omath(&format!("{xml}{}", r("y"))).into_bytes());
        String::from_utf8(look::with_vanish(xml, vanish).into_owned()).expect("utf-8")
    };
    let y = "<m:r><w:rPr>V</w:rPr><m:t>y</m:t></m:r>";
    for (bare, hidden) in cases {
        let hidden = omath(&format!("{hidden}{y}"));
        assert_eq!(set(bare, Some(true)), hidden.replace('V', V));
        let shown = hidden.replace('V', "<w:vanish w:val=\"0\"/>");
        assert_eq!(set(bare, Some(false)), shown);
        /* And back: nothing says anything, and what a run recorded about its
        past stays. */
        let bytes = Cow::Owned(hidden.replace('V', V).into_bytes());
        let back = String::from_utf8(look::with_vanish(bytes, None).into_owned()).expect("utf-8");
        assert_eq!(back, hidden.replace('V', ""));
    }
}

/// A formula without bytes is still written as one.
#[test]
fn a_formula_without_bytes_is_written_as_its_text() {
    let formula = read(&r("a&lt;b"));
    let xml = formula_xml(None, &formula, &SpanStyle::default());
    assert_eq!(read_formula(&xml).linear_text(), "a<b");
    assert!(well_formed::defects(&xml).is_none());
}
