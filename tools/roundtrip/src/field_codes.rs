//! Step 221 — the code of a field changed in the editor (issue #274): the
//! letters that differ change in the bytes the field came in, everything else
//! of the package stays.

use super::{assert_document_xml_well_formed, extract_doc_xml, read_docx};
use anyhow::{Context, Result, bail};
use engine::{BlockPath, DocumentTree, PathStep};
use format_docx::test_fixtures::docx_with_body;
use format_docx::{save_docx, write_docx};

const FORM: &str = "<w:p w:rsidR=\"00A1B2C3\"><w:r><w:t xml:space=\"preserve\">City: </w:t></w:r>\
     <w:r w:rsidR=\"00A1B2C3\"><w:rPr><w:b/></w:rPr><w:fldChar w:fldCharType=\"begin\"><w:ffData>\
     <w:name w:val=\"City\"/><w:enabled/><w:calcOnExit w:val=\"0\"/><w:textInput><w:default \
     w:val=\"Riyadh\"/><w:maxLength w:val=\"12\"/></w:textInput></w:ffData></w:fldChar></w:r>\
     <w:bookmarkStart w:id=\"3\" w:name=\"City\"/><w:r w:rsidR=\"00D4E5F6\"><w:rPr><w:b/></w:rPr>\
     <w:instrText xml:space=\"preserve\"> FORMTEXT </w:instrText></w:r><w:r><w:rPr><w:b/></w:rPr>\
     <w:fldChar w:fldCharType=\"separate\"/></w:r><w:r><w:rPr><w:b/></w:rPr><w:t>Riyadh</w:t></w:r>\
     <w:r><w:rPr><w:b/></w:rPr><w:fldChar w:fldCharType=\"end\"/></w:r><w:bookmarkEnd w:id=\"3\"/>\
     </w:p>";

/// `IF { MERGEFIELD Sex } = "M" "Mr" "Ms"`, its code in five runs.
const MERGE: &str = "<w:p><w:r><w:fldChar w:fldCharType=\"begin\" w:dirty=\"true\"/></w:r><w:r>\
     <w:instrText xml:space=\"preserve\"> IF </w:instrText></w:r><w:r><w:fldChar \
     w:fldCharType=\"begin\"/></w:r><w:r><w:instrText xml:space=\"preserve\"> MERGEFIELD Sex \
     </w:instrText></w:r><w:r><w:fldChar w:fldCharType=\"separate\"/></w:r><w:r><w:t>F</w:t></w:r>\
     <w:r><w:fldChar w:fldCharType=\"end\"/></w:r><w:r><w:instrText xml:space=\"preserve\"> = \
     &quot;M&quot; &quot;Mr&quot; &quot;Ms&quot; </w:instrText></w:r><w:r><w:fldChar \
     w:fldCharType=\"separate\"/></w:r><w:r><w:t>Ms</w:t></w:r><w:r><w:fldChar \
     w:fldCharType=\"end\"/></w:r></w:p>";

const SIMPLE: &str = "<w:p><w:fldSimple w:instr=\" AUTHOR  \\* Upper \" w:fldLock=\"1\"><w:r>\
     <w:t>ANN</w:t></w:r></w:fldSimple></w:p>";

fn doc_xml(bytes: &[u8]) -> Result<String> {
    String::from_utf8(extract_doc_xml(bytes)?).context("utf8 document.xml")
}

/// a. A changed code of a form field, of one with a field in it and of a
///    `<w:fldSimple>`, in a paragraph and in a cell: the source with the new
///    letters, on both save paths.
/// b. Read again and changed back: the source.
pub(super) fn run_field_codes_roundtrip() -> Result<()> {
    let cell = format!(
        "<w:tbl><w:tblPr><w:tblW w:w=\"0\" w:type=\"auto\"/></w:tblPr><w:tblGrid><w:gridCol \
         w:w=\"4000\"/></w:tblGrid><w:tr><w:tc><w:tcPr><w:tcW w:w=\"4000\" w:type=\"dxa\"/>\
         </w:tcPr>{FORM}</w:tc></w:tr></w:tbl><w:p/>"
    );
    let source = docx_with_body(&[FORM, MERGE, SIMPLE, &cell].concat());
    let top = BlockPath::top;
    let in_cell = top(3)
        .push(PathStep::Cell { row: 0, col: 0 })
        .push(PathStep::Block(0));
    /* Where the field is, its code, the new one, and the letters in the file. */
    let edits = [
        (top(0), "FORMTEXT", "FORMTEXT \\* Upper", " FORMTEXT "),
        (
            top(1),
            "IF { MERGEFIELD Sex } = \"M\" \"Mr\" \"Ms\"",
            "IF { MERGEFIELD Sex } = \"M\" \"Mr\" \"Mrs\"",
            "&quot;Ms&quot; ",
        ),
        (
            top(2),
            "AUTHOR  \\* Upper",
            "AUTHOR  \\* Lower",
            " AUTHOR  \\* Upper ",
        ),
        (in_cell, "FORMTEXT", "FORMTEXT \\* Upper", " FORMTEXT "),
    ];
    let set = |doc: &DocumentTree, from_new: bool| -> Result<DocumentTree> {
        let mut doc = doc.clone();
        for (path, old, new, _) in &edits {
            let (from, to) = if from_new { (new, old) } else { (old, new) };
            let p = doc.paragraph_at_path(path).context("its paragraph")?;
            if p.fields.len() != 1 || p.fields[0].instruction != *from {
                bail!("{from}: read as {:?}", p.fields);
            }
            doc = doc
                .set_field_instruction_at(path, 0, to)
                .with_context(|| format!("set {to}"))?;
        }
        Ok(doc)
    };
    let archive = read_docx(&source).context("read the fields")?;
    let before = doc_xml(&source)?;
    let mut want = before.clone();
    let mut from = 0;
    for (_, old, new, letters) in &edits {
        let quoted = |s: &str| s.replace('"', "&quot;");
        let (old, new) = (quoted(old), quoted(new));
        /* The part of the code that differs stands in one run. */
        let changed = if letters.contains(&old) {
            letters.replace(&old, &new)
        } else {
            letters.replace("Ms", "Mrs")
        };
        let at = from + want[from..].find(letters).context("its letters")?;
        want.replace_range(at..at + letters.len(), &changed);
        from = at + changed.len();
    }
    let edited = set(&archive.document, false)?;
    for (path, saved) in [
        ("write_docx", write_docx(&archive, &edited)?),
        ("save_docx", save_docx(&edited)?),
    ] {
        assert_document_xml_well_formed(&saved).context(path)?;
        let got = doc_xml(&saved)?;
        if got != want {
            bail!("{path}: more than the codes changed:\n--- want ---\n{want}\n--- got ---\n{got}");
        }
    }
    println!("[roundtrip] step 221a OK — four edited field codes: only their letters changed");

    let again = read_docx(&write_docx(&archive, &edited)?).context("read it again")?;
    let back = set(&again.document, true)?;
    if doc_xml(&write_docx(&again, &back)?)? != before {
        bail!("the old codes did not give the source back");
    }
    println!("[roundtrip] step 221b OK — and back: the source, byte for byte");
    Ok(())
}
