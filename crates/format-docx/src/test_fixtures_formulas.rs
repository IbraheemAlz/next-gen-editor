//! Issue #858 — Office Math fixtures: the elements of a formula in the form
//! Word writes them, and `formulas.docx`, a page that uses every one.

use super::{W_NS, rels, zip_entries};
use crate::parts::omml::NS_MATH;
use crate::schema::NsFamily;
use crate::schema::family::to_family;

const RPR: &str = "<w:rPr><w:rFonts w:ascii=\"Cambria Math\" w:hAnsi=\"Cambria Math\"/></w:rPr>";

fn run_with(rpr: &str, text: &str) -> String {
    let text = text.replace('&', "&amp;").replace('<', "&lt;");
    format!("<m:r>{rpr}{RPR}<m:t xml:space=\"preserve\">{text}</m:t></m:r>")
}

/// A run: variables, numbers, operators.
pub fn run(text: &str) -> String {
    run_with("", text)
}

/// A run set upright: a function's name.
pub fn upright(text: &str) -> String {
    run_with("<m:rPr><m:sty m:val=\"p\"/></m:rPr>", text)
}

/// A run in one of the mathematical alphabets (`<m:scr>` / `<m:sty>`).
pub fn alphabet(scr: &str, sty: &str, text: &str) -> String {
    run_with(
        &format!("<m:rPr><m:scr m:val=\"{scr}\"/><m:sty m:val=\"{sty}\"/></m:rPr>"),
        text,
    )
}

/// Ordinary text in a formula.
pub fn words(text: &str) -> String {
    format!("<m:r><m:rPr><m:nor/></m:rPr><m:t xml:space=\"preserve\">{text}</m:t></m:r>")
}

fn e(content: &str) -> String {
    format!("<m:e>{content}</m:e>")
}

/// `<m:f>`; `kind`: `bar`, `skw`, `lin`, `noBar`.
pub fn fraction(kind: &str, num: &str, den: &str) -> String {
    format!(
        "<m:f><m:fPr><m:type m:val=\"{kind}\"/></m:fPr><m:num>{num}</m:num>\
         <m:den>{den}</m:den></m:f>"
    )
}

pub fn sup(base: &str, sup: &str) -> String {
    format!("<m:sSup>{}<m:sup>{sup}</m:sup></m:sSup>", e(base))
}

pub fn sub(base: &str, sub: &str) -> String {
    format!("<m:sSub>{}<m:sub>{sub}</m:sub></m:sSub>", e(base))
}

pub fn sub_sup(base: &str, sub: &str, sup: &str) -> String {
    format!(
        "<m:sSubSup>{}<m:sub>{sub}</m:sub><m:sup>{sup}</m:sup></m:sSubSup>",
        e(base)
    )
}

pub fn pre_sub_sup(sub: &str, sup: &str, base: &str) -> String {
    format!(
        "<m:sPre><m:sub>{sub}</m:sub><m:sup>{sup}</m:sup>{}</m:sPre>",
        e(base)
    )
}

/// `<m:rad>`; an empty `degree` is hidden, as Word writes a square root.
pub fn root(degree: &str, base: &str) -> String {
    let hide = if degree.is_empty() {
        "<m:radPr><m:degHide m:val=\"1\"/></m:radPr>"
    } else {
        ""
    };
    format!("<m:rad>{hide}<m:deg>{degree}</m:deg>{}</m:rad>", e(base))
}

/// `<m:nary>`; `place`: `undOvr`, `subSup`, or empty for the operator's own.
pub fn nary(operator: char, place: &str, sub: &str, sup: &str, base: &str) -> String {
    let place = if place.is_empty() {
        String::new()
    } else {
        format!("<m:limLoc m:val=\"{place}\"/>")
    };
    format!(
        "<m:nary><m:naryPr><m:chr m:val=\"{operator}\"/>{place}</m:naryPr><m:sub>{sub}</m:sub>\
         <m:sup>{sup}</m:sup>{}</m:nary>",
        e(base)
    )
}

/// `<m:d>` around `terms`; an empty `close` leaves that side open.
pub fn delimited(open: &str, close: &str, terms: &[String]) -> String {
    let terms: String = terms.iter().map(|t| e(t)).collect();
    format!(
        "<m:d><m:dPr><m:begChr m:val=\"{open}\"/><m:endChr m:val=\"{close}\"/></m:dPr>{terms}</m:d>"
    )
}

pub fn matrix(rows: &[&[&str]]) -> String {
    let rows: String = rows
        .iter()
        .map(|row| {
            let cells: String = row.iter().map(|c| e(&run(c))).collect();
            format!("<m:mr>{cells}</m:mr>")
        })
        .collect();
    format!("<m:m>{rows}</m:m>")
}

/// `<m:eqArr>`; `&` in a row's text is an alignment point.
pub fn equations(properties: &str, rows: &[String]) -> String {
    let rows: String = rows.iter().map(|r| e(r)).collect();
    format!("<m:eqArr><m:eqArrPr>{properties}</m:eqArrPr>{rows}</m:eqArr>")
}

pub fn function(name: &str, argument: &str) -> String {
    format!("<m:func><m:fName>{name}</m:fName>{}</m:func>", e(argument))
}

pub fn limit_below(base: &str, limit: &str) -> String {
    format!("<m:limLow>{}<m:lim>{limit}</m:lim></m:limLow>", e(base))
}

pub fn limit_above(base: &str, limit: &str) -> String {
    format!("<m:limUpp>{}<m:lim>{limit}</m:lim></m:limUpp>", e(base))
}

pub fn accent(mark: char, base: &str) -> String {
    format!(
        "<m:acc><m:accPr><m:chr m:val=\"{mark}\"/></m:accPr>{}</m:acc>",
        e(base)
    )
}

/// `<m:bar>`; `position`: `top` or `bot`.
pub fn bar(position: &str, base: &str) -> String {
    format!(
        "<m:bar><m:barPr><m:pos m:val=\"{position}\"/></m:barPr>{}</m:bar>",
        e(base)
    )
}

pub fn border_box(properties: &str, base: &str) -> String {
    format!(
        "<m:borderBox><m:borderBoxPr>{properties}</m:borderBoxPr>{}</m:borderBox>",
        e(base)
    )
}

/// `<m:groupChr>`; `position`: `top` or `bot`.
pub fn group(mark: char, position: &str, base: &str) -> String {
    format!(
        "<m:groupChr><m:groupChrPr><m:chr m:val=\"{mark}\"/><m:pos m:val=\"{position}\"/>\
         </m:groupChrPr>{}</m:groupChr>",
        e(base)
    )
}

pub fn phantom(properties: &str, base: &str) -> String {
    format!(
        "<m:phant><m:phantPr>{properties}</m:phantPr>{}</m:phant>",
        e(base)
    )
}

/// `<m:oMath>`: a formula in a line of text.
pub fn inline(content: &str) -> String {
    format!("<m:oMath>{content}</m:oMath>")
}

/// `<m:oMathPara>`: one that stands on its own; `jc` may be empty.
pub fn display(jc: &str, content: &str) -> String {
    let jc = if jc.is_empty() {
        String::new()
    } else {
        format!("<m:oMathParaPr><m:jc m:val=\"{jc}\"/></m:oMathParaPr>")
    };
    format!("<m:oMathPara>{jc}<m:oMath>{content}</m:oMath></m:oMathPara>")
}

/// `x = (−b ± √(b² − 4ac)) / 2a`.
pub fn quadratic() -> String {
    run("x=")
        + &fraction(
            "bar",
            &(run("-b±") + &root("", &(sup(&run("b"), &run("2")) + &run("-4ac")))),
            &run("2a"),
        )
}

fn sum_and_integral() -> String {
    nary(
        '∑',
        "undOvr",
        &run("i=1"),
        &run("n"),
        &sup(&run("i"), &run("2")),
    ) + &run("=")
        + &nary(
            '∫',
            "subSup",
            &run("0"),
            &run("∞"),
            &(sup(&run("e"), &run("-x")) + &run("dx")),
        )
}

/// The paragraphs of [`formulas_docx`]: the text in front of the formula, the
/// formula, the text behind it, and what the formula says.
pub fn formula_paragraphs() -> Vec<(&'static str, String, &'static str, &'static str)> {
    let x = || run("x");
    vec![
        (
            "The roots are ",
            inline(&quadratic()),
            " in a line of text.",
            "x=(-b±√(b^2-4ac))/2a",
        ),
        (
            "Fractions: ",
            inline(
                &(fraction("bar", &run("a"), &run("b"))
                    + &run("+")
                    + &fraction("skw", &run("a"), &run("b"))
                    + &run("+")
                    + &fraction("lin", &run("a"), &run("b"))
                    + &run("+")
                    + &delimited("(", ")", &[fraction("noBar", &run("n"), &run("k"))])),
            ),
            " and a gap.",
            "a/b+a/b+a/b+(n¦k)",
        ),
        (
            "Scripts: ",
            inline(
                &(sub(&run("a"), &run("ij"))
                    + &run("+")
                    + &sub_sup(&x(), &run("i"), &run("2"))
                    + &run("+")
                    + &pre_sub_sup(&run("2"), &run("14"), &run("C"))
                    + &run("+")
                    + &sup(&run("e"), &sup(&x(), &run("2")))),
            ),
            " and roots ",
            "a_ij+x_i^2+(_2^14)C+e^(x^2)",
        ),
        (
            "Roots: ",
            inline(
                &(root("", &fraction("bar", &run("1"), &run("x+1")))
                    + &run("+")
                    + &root(&run("3"), &run("x+y"))),
            ),
            ".",
            "√(1/(x+1))+∛(x+y)",
        ),
        (
            "Sums: ",
            inline(&sum_and_integral()),
            " with their limits beside them.",
            "∑_(i=1)^n i^2=∫_0^∞ e^(-x)dx",
        ),
        (
            "Brackets: ",
            inline(
                &(delimited(
                    "(",
                    ")",
                    &[fraction(
                        "bar",
                        &run("a"),
                        &fraction("bar", &run("b"), &run("c")),
                    )],
                ) + &delimited("[", "]", &[matrix(&[&["a", "b"], &["c", "d"]])])
                    + &delimited("⟨", "⟩", &[run("u"), run("v")])
                    + &run("f")
                    + &delimited("(", ")", &[x()])
                    + &run("=")
                    + &delimited(
                        "{",
                        "",
                        &[equations("", &[run("&x,  x≥0"), run("&-x,  x<0")])],
                    )),
            ),
            ".",
            "(a/(b/c))[a, b; c, d]⟨u|v⟩f(x)={x,  x≥0; -x,  x<0",
        ),
        (
            "Functions: ",
            inline(
                &(function(&upright("sin"), &x())
                    + &run("+")
                    + &function(
                        &limit_below(&upright("lim"), &run("n→∞")),
                        &fraction("bar", &run("1"), &run("n")),
                    )),
            ),
            ".",
            "sin x+lim_(n→∞) 1/n",
        ),
        (
            "Marks: ",
            inline(
                &(accent('\u{302}', &x())
                    + &run("+")
                    + &accent('\u{20D7}', &run("v"))
                    + &run("+")
                    + &bar("top", &run("x+y"))
                    + &run("+")
                    + &limit_below(&group('⏟', "bot", &run("a+b+c")), &run("3"))
                    + &run("+")
                    + &border_box("", &(run("E=m") + &sup(&run("c"), &run("2"))))),
            ),
            ".",
            "x\u{302}+v\u{20D7}+¯(x+y)+⏟(a+b+c)_3+E=mc^2",
        ),
        (
            "Letters: ",
            inline(
                &(run("α+β=γ")
                    + &words(" where ")
                    + &alphabet("double-struck", "p", "R")
                    + &run(",")
                    + &alphabet("script", "p", "L")
                    + &run(",")
                    + &alphabet("fraktur", "p", "g")
                    + &run(",")
                    + &alphabet("roman", "bi", "v")),
            ),
            " and words.",
            "α+β=γ where ℝ,ℒ,𝔤,v",
        ),
        (
            "Arabic: ",
            inline(&(run("المساحة=") + &run("π") + &sup(&run("نق"), &run("2")))),
            ".",
            "المساحة=πنق^2",
        ),
        ("", display("", &quadratic()), "", "x=(-b±√(b^2-4ac))/2a"),
        (
            "",
            display("left", &sum_and_integral()),
            "",
            "∑_(i=1)^n i^2=∫_0^∞ e^(-x)dx",
        ),
        (
            "",
            display(
                "",
                &equations(
                    "<m:maxDist m:val=\"1\"/>",
                    &[run("E=m") + &sup(&run("c"), &run("2")) + &run("#(1)")],
                ),
            ),
            "",
            "E=mc^2 (1)",
        ),
    ]
}

/// The `<w:body>` content of [`formulas_docx`].
pub fn formulas_body() -> String {
    let text = |t: &str| {
        if t.is_empty() {
            String::new()
        } else {
            format!("<w:r><w:t xml:space=\"preserve\">{t}</w:t></w:r>")
        }
    };
    let paragraphs: String = formula_paragraphs()
        .into_iter()
        .map(|(before, formula, after, _)| {
            format!("<w:p>{}{formula}{}</w:p>", text(before), text(after))
        })
        .collect();
    /* The direction of an Arabic paragraph is the text's around the formula,
    not the formula's. */
    let arabic = format!(
        "<w:p><w:pPr><w:bidi/></w:pPr><w:r><w:rPr><w:rtl/></w:rPr>\
         <w:t xml:space=\"preserve\">مساحة الدائرة هي </w:t></w:r>{}<w:r><w:rPr><w:rtl/></w:rPr>\
         <w:t xml:space=\"preserve\"> كما نعلم.</w:t></w:r></w:p>",
        inline(&(run("A=π") + &sup(&run("r"), &run("2"))))
    );
    paragraphs + &arabic
}

/// A package whose body is `body`, with `m` bound on the root as Word does.
pub fn docx_with_formulas(body: &str) -> Vec<u8> {
    package(body, NsFamily::Transitional)
}

/// Issue #325 — the same in the Strict namespaces.
pub fn strict_docx_with_formulas(body: &str) -> Vec<u8> {
    package(body, NsFamily::Strict)
}

fn package(body: &str, family: NsFamily) -> Vec<u8> {
    let document = format!(
        "<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?>\n\
         <w:document xmlns:w=\"{W_NS}\" xmlns:m=\"{NS_MATH}\"><w:body>{body}\
         <w:sectPr><w:pgSz w:w=\"11906\" w:h=\"16838\"/>\
         <w:pgMar w:top=\"1000\" w:right=\"1000\" w:bottom=\"1000\" w:left=\"1000\" \
         w:header=\"500\" w:footer=\"500\" w:gutter=\"0\"/></w:sectPr>\
         </w:body></w:document>"
    );
    let styles = format!(
        "<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?>\n\
         <w:styles xmlns:w=\"{W_NS}\"><w:docDefaults><w:rPrDefault><w:rPr>\
         <w:sz w:val=\"28\"/><w:szCs w:val=\"28\"/></w:rPr></w:rPrDefault><w:pPrDefault><w:pPr>\
         <w:spacing w:after=\"120\"/></w:pPr></w:pPrDefault></w:docDefaults></w:styles>"
    );
    let content_types = "<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?>\
<Types xmlns=\"http://schemas.openxmlformats.org/package/2006/content-types\">\
<Default Extension=\"rels\" ContentType=\"application/vnd.openxmlformats-package.relationships+xml\"/>\
<Default Extension=\"xml\" ContentType=\"application/xml\"/>\
<Override PartName=\"/word/document.xml\" ContentType=\"application/vnd.openxmlformats-officedocument.wordprocessingml.document.main+xml\"/>\
<Override PartName=\"/word/styles.xml\" ContentType=\"application/vnd.openxmlformats-officedocument.wordprocessingml.styles+xml\"/>\
</Types>";
    let dot_rels = rels(&[(
        "rId1",
        "http://schemas.openxmlformats.org/officeDocument/2006/relationships/officeDocument",
        "word/document.xml",
    )]);
    let doc_rels = rels(&[(
        "rId1",
        "http://schemas.openxmlformats.org/officeDocument/2006/relationships/styles",
        "styles.xml",
    )]);
    let parts = [
        ("[Content_Types].xml", content_types),
        ("_rels/.rels", dot_rels.as_str()),
        ("word/document.xml", document.as_str()),
        ("word/styles.xml", styles.as_str()),
        ("word/_rels/document.xml.rels", doc_rels.as_str()),
    ]
    .map(|(name, xml)| (name, to_family(xml, family)));
    zip_entries(
        parts
            .iter()
            .map(|(name, xml)| (*name, xml.as_bytes()))
            .collect(),
    )
}

/// Issue #858 — a page of formulas: every element once, inline and display,
/// in Latin, Greek and Arabic letters. The source of `tools/roundtrip`'s
/// `formulas.docx` and the visual-diff `formulas` golden.
pub fn formulas_docx() -> Vec<u8> {
    docx_with_formulas(&formulas_body())
}
