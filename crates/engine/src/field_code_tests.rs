//! Issue #274 — the source of a field stays with it when its code changes;
//! in right-to-left text its runs say so (issue #827).

use super::marked_right_to_left;

fn marked(xml: &str) -> String {
    String::from_utf8(marked_right_to_left(xml.as_bytes())).unwrap()
}

#[test]
fn every_run_of_a_code_says_that_it_is_right_to_left() {
    const RTL: &str = "<w:rPr><w:rtl/></w:rPr>";
    let begin = "<w:fldChar w:fldCharType=\"begin\"><w:ffData><w:name w:val=\"r\"/></w:ffData>\
                 </w:fldChar>";
    let code = "<w:instrText xml:space=\"preserve\"> DATE </w:instrText>";
    for (source, want) in [
        (
            format!("<w:r w:rsidR=\"00A1\">{begin}</w:r><w:r>{code}</w:r>"),
            format!("<w:r w:rsidR=\"00A1\">{RTL}{begin}</w:r><w:r>{RTL}{code}</w:r>"),
        ),
        (
            format!("<w:r><w:rPr/>{code}</w:r>"),
            format!("<w:r>{RTL}{code}</w:r>"),
        ),
        /* At its place among the properties (§17.3.2.28). */
        (
            format!("<w:r><w:rPr><w:b/><w:lang w:bidi=\"ar-SA\"/></w:rPr>{code}</w:r>"),
            format!("<w:r><w:rPr><w:b/><w:rtl/><w:lang w:bidi=\"ar-SA\"/></w:rPr>{code}</w:r>"),
        ),
        (
            format!("<w:r><w:rPr><w:b/></w:rPr >{code}</w:r>"),
            format!("<w:r><w:rPr><w:b/><w:rtl/></w:rPr >{code}</w:r>"),
        ),
        /* A field nested in the code has runs of its own. */
        (
            format!("<w:r>{RTL}{code}</w:r><w:bookmarkStart w:id=\"1\" w:name=\"r\"/><w:r>x</w:r>"),
            format!(
                "<w:r>{RTL}{code}</w:r><w:bookmarkStart w:id=\"1\" w:name=\"r\"/>\
                 <w:r>{RTL}x</w:r>"
            ),
        ),
    ] {
        assert_eq!(marked(&source), want);
        assert_eq!(marked(&want), want, "said once");
    }
    let said = "<w:r><w:rPr><w:rtl w:val=\"0\"/></w:rPr>x</w:r>";
    assert_eq!(marked(said), said, "what it says about it stays");
    let simple = "<w:fldSimple w:instr=\" PAGE \">";
    assert_eq!(marked(simple), simple);
}
