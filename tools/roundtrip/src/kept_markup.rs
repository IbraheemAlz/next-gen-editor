//! Steps 331 to 337 — what stands around and between the words of a
//! paragraph (issues #151 / #272 / #306 / #450 / #458 / #466), around the
//! blocks of a header (#136) and in and around a table (#289 / #290): a
//! letter typed anywhere in there is the only thing a save adds.

use super::field_updates::{NS_W, document, package, part};
use super::{assert_document_xml_well_formed, extract_doc_xml, read_docx, rewritten_region};
use anyhow::{Context, Result, bail};
use engine::{BlockPath, LogicalPos, PathStep, StoryRef, StoryRoot};
use format_docx::test_fixtures::docx_with_body;
use format_docx::write_docx;

fn run(text: &str) -> String {
    format!("<w:r><w:t>{text}</w:t></w:r>")
}

/// Type a letter at every place of the paragraph that holds `inner` and
/// reads as `text`: `document.xml` is the source and something put in, the
/// letter is where it was typed, and the file reads as the same text.
fn typing_only_adds(step: &str, inner: &str, text: &str) -> Result<()> {
    let fixture = docx_with_body(&format!("<w:p>{inner}</w:p>"));
    let archive = read_docx(&fixture).with_context(|| format!("{step}: read {inner}"))?;
    let doc = &archive.document;
    let source = extract_doc_xml(&fixture)?;
    if extract_doc_xml(&write_docx(&archive, doc)?)? != source {
        bail!("{step}: an unedited save differs: {inner}");
    }
    let read = |doc: &engine::DocumentTree| doc.nth_paragraph(0).map(|p| p.text.clone());
    if read(doc).as_deref() != Some(text) {
        bail!("{step}: read as {:?}, not {text:?}: {inner}", read(doc));
    }
    for at in (0..=text.len()).filter(|at| text.is_char_boundary(*at)) {
        let pos = LogicalPos::new(BlockPath::top(0), at as u32);
        let edited = doc.insert_text(pos, "X");
        let saved = write_docx(&archive, &edited).with_context(|| format!("{step}: save"))?;
        assert_document_xml_well_formed(&saved).with_context(|| format!("{step}: {inner}"))?;
        let out = extract_doc_xml(&saved)?;
        let (from, lost, more) = rewritten_region(&source, &out);
        let new = &out[from..from + more as usize];
        if lost != 0 || !new.contains(&b'X') {
            bail!(
                "{step}: typed at {at}, {lost} bytes of the source changed:\n{inner}\n{}",
                String::from_utf8_lossy(&out)
            );
        }
        let again = read_docx(&saved).with_context(|| format!("{step}: read again"))?;
        let want = format!("{}X{}", &text[..at], &text[at..]);
        if read(&again.document).as_deref() != Some(want.as_str()) {
            bail!(
                "{step}: typed at {at}, reads as {:?}",
                read(&again.document)
            );
        }
    }
    Ok(())
}

/// Step 331 — bookmarks, smart tags, custom XML and direction wrappers, also
/// where a link, a tracked change or a field begins or ends with them.
pub(super) fn run_wrapper_roundtrip() -> Result<()> {
    let marks = [
        (
            "<w:bookmarkStart w:id=\"3\" w:name=\"Here\"/>",
            "<w:bookmarkEnd w:id=\"3\"/>",
            ("", ""),
        ),
        (
            "<w:smartTag w:uri=\"urn:x\" w:element=\"place\"><w:smartTagPr>\
             <w:attr w:name=\"a\" w:val=\"b\"/></w:smartTagPr>",
            "</w:smartTag>",
            ("", ""),
        ),
        (
            "<w:customXml w:uri=\"urn:x\" w:element=\"place\">",
            "</w:customXml>",
            ("", ""),
        ),
        (
            "<w:dir w:val=\"rtl\">",
            "</w:dir>",
            ("\u{202b}", "\u{202c}"),
        ),
    ];
    let others = [
        ("<w:hyperlink w:anchor=\"x\">", "</w:hyperlink>"),
        (
            "<w:ins w:id=\"1\" w:author=\"A\" w:date=\"2026-01-01T00:00:00Z\">",
            "</w:ins>",
        ),
        ("<w:fldSimple w:instr=\" AUTHOR \">", "</w:fldSimple>"),
        (
            "<w:r><w:fldChar w:fldCharType=\"begin\"/></w:r>\
             <w:r><w:instrText xml:space=\"preserve\"> AUTHOR </w:instrText></w:r>\
             <w:r><w:fldChar w:fldCharType=\"separate\"/></w:r>",
            "<w:r><w:fldChar w:fldCharType=\"end\"/></w:r>",
        ),
    ];
    let (one, two, six) = (run("one"), run("two"), run("six"));
    let mut shapes = 0;
    for (open, close, (before, after)) in marks {
        let text = format!("one{before}two{after}six");
        typing_only_adds("331", &format!("{one}{open}{two}{close}{six}"), &text)?;
        for (start, end) in others {
            for inner in [
                format!("{one}{open}{start}{two}{end}{close}{six}"),
                format!("{one}{start}{open}{two}{close}{end}{six}"),
            ] {
                typing_only_adds("331", &inner, &text)?;
                shapes += 1;
            }
        }
    }
    println!(
        "[roundtrip] step 331 OK — {shapes} pairs of a bookmark, a smart tag, custom XML or a \
         direction wrapper with a link, a change or a field keep their places at every edit"
    );
    Ok(())
}

/// Step 332 — a run with several text elements, with hyphens spelled both
/// ways and with elements the editor does not know between its words.
pub(super) fn run_run_content_roundtrip() -> Result<()> {
    for (content, text) in [
        ("<w:t>one</w:t><w:t>two</w:t>", "onetwo"),
        (
            "<w:t>one</w:t><w:t xml:space=\"preserve\"> two</w:t><w:tab/><w:t>six</w:t>",
            "one two\tsix",
        ),
        (
            "<w:t>one</w:t><w:br w:clear=\"all\"/><w:t>two</w:t>",
            "one\u{2028}two",
        ),
        (
            "<w:t>one</w:t><w:pgNum/><w:lastRenderedPageBreak/><w:t>two</w:t>",
            "onetwo",
        ),
        (
            "<w:t>a\u{AD}b</w:t><w:softHyphen/><w:t>c\u{2011}d</w:t><w:noBreakHyphen/>",
            "a\u{AD}b\u{AD}c\u{2011}d\u{2011}",
        ),
    ] {
        let run = format!("<w:r><w:rPr><w:b/></w:rPr>{content}</w:r>");
        typing_only_adds("332", &run, text)?;
    }
    println!(
        "[roundtrip] step 332 OK — a run keeps its text elements, its hyphens' spelling and what stands between them"
    );
    Ok(())
}

/// Step 333 — a phonetic guide: its word is text, its small text is kept.
pub(super) fn run_phonetic_guide_roundtrip() -> Result<()> {
    let guide = "<w:r><w:rPr><w:rFonts w:hint=\"eastAsia\"/></w:rPr><w:ruby><w:rubyPr>\
         <w:rubyAlign w:val=\"distributeSpace\"/><w:hps w:val=\"10\"/><w:hpsRaise w:val=\"18\"/>\
         <w:hpsBaseText w:val=\"21\"/><w:lid w:val=\"ja-JP\"/></w:rubyPr>\
         <w:rt><w:r><w:rPr><w:sz w:val=\"10\"/></w:rPr><w:t>up</w:t></w:r></w:rt>\
         <w:rubyBase><w:r><w:rPr><w:b/></w:rPr><w:t>two</w:t></w:r></w:rubyBase></w:ruby></w:r>";
    let (one, six) = (run("one"), run("six"));
    typing_only_adds("333", &format!("{one}{guide}{six}"), "onetwosix")?;
    typing_only_adds("333", guide, "two")?;
    /* The guide goes with its word. */
    let fixture = docx_with_body(&format!("<w:p>{one}{guide}{six}</w:p>"));
    let archive = read_docx(&fixture)?;
    let at = |offset| LogicalPos::new(BlockPath::top(0), offset);
    let cut = archive.document.delete_range(at(3), at(6));
    let saved = extract_doc_xml(&write_docx(&archive, &cut)?)?;
    let want = String::from_utf8(extract_doc_xml(&fixture)?)?.replace(guide, "");
    if saved != want.as_bytes() {
        bail!(
            "333: the word deleted:\n{}",
            String::from_utf8_lossy(&saved)
        );
    }
    println!("[roundtrip] step 333 OK — a phonetic guide stays over its word and goes with it");
    Ok(())
}

/// Step 334 — field code no field of the editor stands for: one without a
/// name, one that never ends, one that goes on outside its element.
pub(super) fn run_field_code_roundtrip() -> Result<()> {
    let mark = |kind: &str| format!("<w:r><w:fldChar w:fldCharType=\"{kind}\"/></w:r>");
    let (begin, separate, end) = (mark("begin"), mark("separate"), mark("end"));
    let code = "<w:r><w:instrText xml:space=\"preserve\"> AUTHOR </w:instrText></w:r>";
    let block = |inner: &str| {
        format!(
            "<mc:AlternateContent xmlns:mc=\"http://schemas.openxmlformats.org/markup-compatibility/2006\">\
             <mc:Choice Requires=\"w14\">{inner}</mc:Choice><mc:Fallback>{}</mc:Fallback>\
             </mc:AlternateContent>",
            run("old")
        )
    };
    let (one, two, six) = (run("one"), run("two"), run("six"));
    for (inner, text) in [
        (
            format!("{one}{begin}{separate}{two}{end}{six}"),
            "onetwosix",
        ),
        (format!("{one}{begin}{code}{separate}{two}"), "onetwo"),
        (format!("{one}{begin}{code}"), "one"),
        (format!("{one}{}", block(&format!("{begin}{code}"))), "one"),
        (
            format!(
                "{one}{}{end}{six}",
                block(&format!("{begin}{code}{separate}"))
            ),
            "onesix",
        ),
        (
            format!(
                "{one}{}{six}",
                block(&format!("{begin}{code}{separate}{two}{end}"))
            ),
            "onetwosix",
        ),
    ] {
        typing_only_adds("334", &inner, text)?;
    }
    println!("[roundtrip] step 334 OK — field code without a field keeps its bytes and its place");
    Ok(())
}

/// Step 335 — a tracked change whose start tag says more than the editor
/// knows, or spells it in another way.
pub(super) fn run_change_tag_roundtrip() -> Result<()> {
    let (one, six) = (run("one"), run("six"));
    let tags = ["ins", "del", "moveFrom", "moveTo"];
    for tag in tags {
        let text = if tag == "del" { "delText" } else { "t" };
        let two = format!("<w:r><w:{text}>two</w:{text}></w:r>");
        for more in [
            "w:id=\"7\" w:author=\"Rana\" w:date=\"2026-12-24T09:00:00Z\" \
             xmlns:w16du=\"http://schemas.microsoft.com/office/word/2023/wordml/word16du\" \
             w16du:dateUtc=\"2026-12-24T06:00:00Z\"",
            "w:author='Rana &amp; Co'\n  w:id = '7' w:rsidR=\"00AB12CD\" ",
        ] {
            let inner = format!("{one}<w:{tag} {more}>{two}</w:{tag}>{six}");
            typing_only_adds("335", &inner, "onetwosix")?;
        }
    }
    println!(
        "[roundtrip] step 335 OK — {} kinds of tracked changes keep every attribute at an edit",
        tags.len()
    );
    Ok(())
}

/// Step 336 — a header whose root binds and spells what the document's does
/// not, with comments around it (issue #136): a letter typed into it is all
/// the save adds, and no save is refused for a name only that root knows.
pub(super) fn run_header_root_roundtrip() -> Result<()> {
    let source = format!(
        "<?xml version='1.0' encoding=\"UTF-8\"?>\n<!-- by acme -->\n<w:hdr xmlns:w=\"{NS_W}\" \
         xmlns:mc=\"http://schemas.openxmlformats.org/markup-compatibility/2006\"\n  \
         xmlns:acme = 'urn:acme' mc:Ignorable=\"acme\" >\n  <w:p acme:key=\"7\"><w:r>\
         <w:t>onetwo</w:t></w:r></w:p>\n  <!-- last -->\n</w:hdr >\n<!-- end -->\n"
    );
    let body = "<w:p/><w:sectPr><w:headerReference w:type=\"default\" r:id=\"rId2\"/></w:sectPr>";
    let fixture = package(&document(body), Some(&source));
    let archive = read_docx(&fixture).context("336: read")?;
    let doc = &archive.document;
    let header = StoryRef::of(StoryRoot::Header("rId2".into()));
    let tree = doc.story_tree(&header).context("336: no header")?;
    let edited = tree.insert_text(LogicalPos::new(BlockPath::top(0), 3), "X");
    let edited = doc
        .with_story_blocks(&header, edited.blocks.iter().cloned().collect())
        .context("336: no header")?;
    for (doc, want) in [
        (doc, source.clone()),
        (&edited, source.replace("onetwo", "oneXtwo")),
    ] {
        let saved = write_docx(&archive, doc).context("336: save")?;
        let out = part(&saved, "word/header1.xml")?;
        if out != want {
            bail!("336: header1.xml\nwant {want}\ngot  {out}");
        }
    }
    println!("[roundtrip] step 336 OK — an edited header keeps its root and what is around it");
    Ok(())
}

/// Step 337 — elements the editor does not know around a table, its rows, its
/// cells and their text, comments between them, and start tags spelled in
/// another way (issues #289 / #290).
pub(super) fn run_table_markup_roundtrip() -> Result<()> {
    let note =
        "<!-- note --><acme:note xmlns:acme=\"urn:acme\">said <acme:b>so</acme:b></acme:note>";
    let around = |inner: &str| format!("<acme:g xmlns:acme=\"urn:acme\">\n{inner} </acme:g>");
    let cell = |word: &str| {
        let words = run(word);
        format!("<w:tc ><w:p w:rsidR='00AA11BB' >{words}</w:p>{note}</w:tc>")
    };
    let row = |one: &str, two: &str| {
        let two = around(&cell(two));
        format!(
            "<w:tr  w:rsidR = \"00AA11BB\">{}{note}{two}</w:tr>",
            cell(one)
        )
    };
    let (first, second) = (row("alpha", "beta"), around(&row("gamma", "delta")));
    let table = around(&format!(
        "<w:tbl><w:tblPr/><w:tblGrid><w:gridCol w:w=\"4000\"/><w:gridCol w:w=\"4000\"/>\
         </w:tblGrid>{note}{first}\n{note}{second}</w:tbl>"
    ));
    let fixture = docx_with_body(&format!(
        "<w:p/>{note}<w:sdt><w:sdtPr><w:id w:val=\"7\"/></w:sdtPr><w:sdtContent>{table}\
         </w:sdtContent></w:sdt>{note}<w:p/>"
    ));
    let source = String::from_utf8(extract_doc_xml(&fixture)?)?;
    let archive = read_docx(&fixture).context("337: read")?;
    let doc = &archive.document;
    if extract_doc_xml(&write_docx(&archive, doc)?)? != source.as_bytes() {
        bail!("337: an unedited save differs");
    }
    let words = ["alpha", "beta", "gamma", "delta"];
    for (i, word) in words.into_iter().enumerate() {
        let (row, col) = (i as u32 / 2, i as u32 % 2);
        let mut path = BlockPath::top(1);
        path.steps.push(PathStep::Cell { row, col });
        path.steps.push(PathStep::Block(0));
        let edited = doc.insert_text(LogicalPos::new(path, 2), "X");
        let saved = write_docx(&archive, &edited).with_context(|| format!("337: {word}"))?;
        assert_document_xml_well_formed(&saved).with_context(|| format!("337: {word}"))?;
        let out = String::from_utf8(extract_doc_xml(&saved)?)?;
        let want = source.replace(word, &format!("{}X{}", &word[..2], &word[2..]));
        if out != want {
            bail!("337: typed into {word}\nwant {want}\ngot  {out}");
        }
    }
    println!(
        "[roundtrip] step 337 OK — {} cells typed into, all markup around and between them kept",
        words.len()
    );
    Ok(())
}
