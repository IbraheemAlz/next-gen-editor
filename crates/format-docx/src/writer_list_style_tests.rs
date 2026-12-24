//! Issues #630 / #451 / #432 — lists a STYLE binds, a paragraph's own
//! `<w:numPr>`, a style's `<w:numPr>` and paragraph borders set by the
//! border command, through read → edit → `write_docx` → re-read
//! (`list_style_numbering.docx`, `test_fixtures::list_style`).
//!
//! - #630: the list a paragraph is in is its own `<w:numPr>`, else its
//!   style's — on read AND on `ApplyStyle`; only the paragraph's own
//!   binding is written to `document.xml` (an inherited one stays on
//!   `styles.xml`), and leaving a style's list writes Word's removal.
//! - #451: a style's `<w:numPr>` is written (patched in place on
//!   `styles.xml`, emitted for a new style / a regenerated part); a
//!   paragraph's `<w:numPr>` keeps its tracked numbering change (`<w:ins>`)
//!   and `<w:numberingChange>` when the binding changes.
//! - #432: borders the command sets are direct formatting — a restyle
//!   keeps them, the save writes them, the re-read shows them.

use super::*;
use crate::opc::archive::read_docx;
use crate::test_fixtures::{
    LIST_LEVEL_BODY, LIST_STYLE_BODY, LIST_STYLE_NUMBERING_XML, LIST_STYLE_STYLES_XML,
    LIST_STYLE_TEXTS, list_level_docx, list_style_numbering_docx,
};
use engine::{BlockPath, BorderStroke, BorderStyle, CellBorders, ListItem, LogicalPos, NumPr};

fn entry(bytes: &[u8], name: &str) -> String {
    let mut zip = zip::ZipArchive::new(Cursor::new(bytes)).expect("zip");
    let mut f = zip.by_name(name).expect(name);
    let mut s = String::new();
    std::io::Read::read_to_string(&mut f, &mut s).expect("utf8");
    s
}

fn open() -> DocxArchive {
    read_docx(&list_style_numbering_docx()).expect("read fixture")
}

fn at(block: u32) -> LogicalPos {
    LogicalPos::new(BlockPath::top(block), 0)
}

fn para(doc: &DocumentTree, i: u32) -> &Paragraph {
    doc.nth_paragraph(i).expect("paragraph")
}

const fn item(num_id: u32, ilvl: u8) -> Option<ListItem> {
    Some(ListItem { num_id, ilvl })
}

/// The `<w:numPr>` a level spells with both halves.
fn num_pr(num_id: u32, ilvl: u8) -> Option<NumPr> {
    item(num_id, ilvl).map(NumPr::from)
}

/// `(list_item, resolved_marker)` of every paragraph.
fn lists(doc: &DocumentTree) -> Vec<(Option<ListItem>, Option<String>)> {
    (0..LIST_STYLE_TEXTS.len() as u32)
        .map(|i| {
            let p = para(doc, i);
            (p.list_item, p.resolved_marker.clone())
        })
        .collect()
}

/// The `n`-th `<w:p …>…</w:p>` (or self-closing) element of a body.
fn nth_p(document_xml: &str, n: usize) -> String {
    let mut rest = document_xml;
    let mut k = 0;
    while let Some(i) = rest.find("<w:p>").or_else(|| rest.find("<w:p ")) {
        let tail = &rest[i..];
        let end = tail
            .find("</w:p>")
            .map_or(tail.len(), |e| e + "</w:p>".len());
        if k == n {
            return tail[..end].to_string();
        }
        k += 1;
        rest = &tail[end..];
    }
    panic!("no paragraph {n}");
}

fn save_and_reread(archive: &DocxArchive, doc: &DocumentTree) -> (Vec<u8>, DocxArchive) {
    let bytes = write_docx(archive, doc).expect("write");
    let back = read_docx(&bytes).expect("re-read");
    (bytes, back)
}

#[test]
fn a_style_numpr_binds_the_list_on_read() {
    let archive = open();
    let doc = &archive.document;
    for (i, text) in LIST_STYLE_TEXTS.iter().enumerate() {
        assert_eq!(para(doc, i as u32).text, *text);
    }
    assert_eq!(
        lists(doc),
        vec![
            (None, None),
            (item(1, 0), Some("1.".into())),
            (item(2, 0), Some("\u{2022}".into())),
            (item(2, 0), Some("\u{2022}".into())),
            (None, None),
            (None, None),
        ]
    );
    /* Only paragraph 2 binds itself; 1 and 3 inherit from their style. */
    let own: Vec<Option<NumPr>> = (0..6)
        .map(|i| para(doc, i).direct_overrides.list_item)
        .collect();
    assert_eq!(own, vec![None, None, num_pr(2, 0), None, None, None]);
    /* `Heading1` spells no level (issue #651: neither does the model). */
    assert_eq!(
        doc.styles["Heading1"].para.list_item,
        Some(NumPr {
            num_id: Some(1),
            ilvl: None
        })
    );
    assert_eq!(doc.styles["ListBullet"].para.list_item, num_pr(2, 0));
}

#[test]
fn a_zero_edit_save_is_byte_identical() {
    let archive = open();
    let bytes = write_docx(&archive, &archive.document).expect("write");
    let source = list_style_numbering_docx();
    for part in ["word/document.xml", "word/styles.xml", "word/numbering.xml"] {
        assert_eq!(entry(&bytes, part), entry(&source, part), "{part}");
    }
    assert!(entry(&bytes, "word/document.xml").contains(LIST_STYLE_BODY));
    assert_eq!(entry(&bytes, "word/styles.xml"), LIST_STYLE_STYLES_XML);
    assert_eq!(
        entry(&bytes, "word/numbering.xml"),
        LIST_STYLE_NUMBERING_XML
    );
}

/// #630 — `ApplyStyle ListBullet` makes the paragraph a bullet at once;
/// the save spells only `<w:pStyle>` (the binding stays on `styles.xml`)
/// and the re-read is the same list.
#[test]
fn applying_a_list_style_binds_its_list_and_writes_no_direct_numpr() {
    let archive = open();
    let doc = archive
        .document
        .set_paragraph_style(at(0), at(0), Some("ListBullet".into()));
    let p = para(&doc, 0);
    assert_eq!(
        p.list_item,
        item(2, 0),
        "the style's list, without a reopen"
    );
    assert_eq!(p.resolved_marker.as_deref(), Some("\u{2022}"));
    assert_eq!(p.direct_overrides.list_item, None, "nothing direct");
    let (bytes, back) = save_and_reread(&archive, &doc);
    assert_eq!(
        nth_p(&entry(&bytes, "word/document.xml"), 0),
        r#"<w:p><w:pPr><w:pStyle w:val="ListBullet"/></w:pPr><w:r><w:t xml:space="preserve">Introduction</w:t></w:r></w:p>"#
    );
    assert_eq!(lists(&back.document), lists(&doc));
}

/// #630 — a numbered heading restyled `Normal` leaves the heading's list
/// (it was the style's); a paragraph's OWN list survives a restyle, also
/// into a style with a list of its own.
#[test]
fn a_restyle_drops_the_old_style_list_and_keeps_the_own_one() {
    let archive = open();
    let doc = archive
        .document
        .set_paragraph_style(at(1), at(1), Some("Normal".into()))
        .set_paragraph_style(at(2), at(2), Some("Heading1".into()));
    assert_eq!(para(&doc, 1).list_item, None);
    assert_eq!(para(&doc, 1).resolved_marker, None);
    assert_eq!(para(&doc, 2).list_item, item(2, 0), "own binding wins");
    let (bytes, back) = save_and_reread(&archive, &doc);
    let xml = entry(&bytes, "word/document.xml");
    assert!(!nth_p(&xml, 1).contains("<w:numPr>"), "{}", nth_p(&xml, 1));
    assert!(nth_p(&xml, 2).contains(r#"<w:numId w:val="2"/>"#));
    assert_eq!(lists(&back.document), lists(&doc));
}

/// #630 — turning the list off on a `ListBullet` paragraph is Word's
/// explicit removal (`numId` 0): dropping the binding alone would bring
/// the style's bullet back on the re-read (and on the next restyle).
#[test]
fn leaving_a_style_list_writes_the_removal() {
    let archive = open();
    let doc = archive.document.clear_list_item_on_range(at(3), at(3));
    let p = para(&doc, 3);
    assert_eq!(p.list_item, None);
    assert_eq!(p.resolved_marker, None);
    assert_eq!(p.direct_overrides.list_item, num_pr(0, 0));
    let restyled = doc.set_paragraph_style(at(3), at(3), Some("ListBullet".into()));
    assert_eq!(para(&restyled, 3).list_item, None, "a restyle keeps it off");
    let (bytes, back) = save_and_reread(&archive, &doc);
    assert!(
        nth_p(&entry(&bytes, "word/document.xml"), 3)
            .contains(r#"<w:numPr><w:ilvl w:val="0"/><w:numId w:val="0"/></w:numPr>"#)
    );
    assert_eq!(para(&back.document, 3).list_item, None);
    assert_eq!(lists(&back.document), lists(&doc));
}

/// #451 — a list-level change re-writes `<w:ilvl>` only: the tracked
/// numbering change and `<w:numberingChange>` the model does not own stay
/// inside the paragraph's `<w:numPr>`.
#[test]
fn a_level_change_keeps_the_tracked_numbering_change() {
    let archive = open();
    let doc = archive.document.change_list_level_on_range(at(2), at(2), 1);
    assert_eq!(para(&doc, 2).list_item, item(2, 1));
    let (bytes, back) = save_and_reread(&archive, &doc);
    let p = nth_p(&entry(&bytes, "word/document.xml"), 2);
    assert!(
        p.contains(concat!(
            r#"<w:numPr><w:ilvl w:val="1"/><w:numId w:val="2"/>"#,
            r#"<w:numberingChange w:id="8" w:author="Reviewer" w:date="2026-01-01T00:00:00Z" w:original=""/>"#,
            r#"<w:ins w:id="9" w:author="Reviewer" w:date="2026-01-01T00:00:00Z"/></w:numPr>"#,
        )),
        "{p}"
    );
    assert_eq!(para(&back.document, 2).list_item, item(2, 1));
    assert_eq!(
        para(&back.document, 2).resolved_marker.as_deref(),
        Some("o")
    );
}

/// #451 — a style whose list binding changes has its `<w:numPr>`
/// re-written in place (every other byte of `styles.xml` kept); a style
/// edit that leaves the binding alone keeps the source `<w:numPr>`
/// spelling (no `<w:ilvl>` is added to `Heading1`'s).
#[test]
fn modify_style_writes_the_style_numpr_back() {
    let archive = open();
    let rebound = archive.document.modify_style(
        "ListBullet",
        Some(ParaProperties {
            list_item: num_pr(1, 0),
            ..Default::default()
        }),
        None,
        None,
        None,
    );
    assert_eq!(para(&rebound, 3).list_item, item(1, 0), "re-cascaded");
    assert_eq!(para(&rebound, 3).resolved_marker.as_deref(), Some("2."));
    let (bytes, back) = save_and_reread(&archive, &rebound);
    assert_eq!(
        entry(&bytes, "word/styles.xml"),
        LIST_STYLE_STYLES_XML.replacen(
            r#"<w:numPr><w:ilvl w:val="0"/><w:numId w:val="2"/></w:numPr><w:contextualSpacing/>"#,
            r#"<w:numPr><w:ilvl w:val="0"/><w:numId w:val="1"/></w:numPr><w:contextualSpacing/>"#,
            1
        )
    );
    assert_eq!(
        back.document.styles["ListBullet"].para.list_item,
        num_pr(1, 0)
    );
    assert_eq!(lists(&back.document), lists(&rebound));

    let centred = archive.document.modify_style(
        "Heading1",
        Some(ParaProperties {
            alignment: Some(engine::Alignment::Center),
            ..Default::default()
        }),
        None,
        None,
        None,
    );
    let styles = entry(
        &write_docx(&archive, &centred).expect("write"),
        "word/styles.xml",
    );
    assert!(
        styles.contains(r#"<w:numPr><w:numId w:val="1"/></w:numPr>"#),
        "{styles}"
    );
    assert!(styles.contains(r#"<w:jc w:val="center"/>"#), "{styles}");
}

/// #451 — a style the source part does not have, and a part rebuilt from
/// the model, carry the style's `<w:numPr>` in schema order.
#[test]
fn a_new_or_regenerated_style_writes_its_numpr() {
    let archive = open();
    let mut doc = archive.document.clone();
    let mut fresh = doc.styles["ListBullet"].clone();
    fresh.id = "ListNumber".into();
    fresh.name = "List Number".into();
    fresh.para.list_item = num_pr(1, 0);
    doc.styles.insert("ListNumber".into(), fresh);
    /* What an engine-authored style (a regenerated TOC's levels) sets. */
    doc.styles_dirty = true;
    let doc = doc.set_paragraph_style(at(4), at(4), Some("ListNumber".into()));
    assert_eq!(para(&doc, 4).list_item, item(1, 0));
    let (bytes, back) = save_and_reread(&archive, &doc);
    let styles = entry(&bytes, "word/styles.xml");
    assert!(
        styles.contains(concat!(
            r#"<w:style w:type="paragraph" w:styleId="ListNumber"><w:name w:val="List Number"/>"#,
            /* Issue #658 — the clone keeps `List Bullet`'s gallery flags. */
            r#"<w:basedOn w:val="Normal"/><w:uiPriority w:val="99"/><w:unhideWhenUsed/>"#,
            r#"<w:pPr><w:numPr><w:ilvl w:val="0"/><w:numId w:val="1"/></w:numPr>"#,
        )),
        "{styles}"
    );
    assert_eq!(
        back.document.styles["ListNumber"].para.list_item,
        num_pr(1, 0)
    );
    assert_eq!(lists(&back.document), lists(&doc));

    let rebuilt = String::from_utf8(build_styles_xml(&doc)).expect("utf8");
    for id in ["Heading1", "ListBullet", "ListNumber"] {
        let at = rebuilt
            .find(&format!(r#"w:styleId="{id}""#))
            .unwrap_or_else(|| panic!("{id}"));
        let style = &rebuilt[at..at + rebuilt[at..].find("</w:style>").expect("end")];
        let want = match id {
            "Heading1" => r#"<w:numPr><w:numId w:val="1"/></w:numPr>"#,
            "ListBullet" => r#"<w:numPr><w:ilvl w:val="0"/><w:numId w:val="2"/></w:numPr>"#,
            _ => r#"<w:numPr><w:ilvl w:val="0"/><w:numId w:val="1"/></w:numPr>"#,
        };
        assert!(style.contains(want), "{style}");
    }
}

/// `(list, marker, marker indent)` of the first five paragraphs.
fn levels(doc: &DocumentTree) -> Vec<(Option<ListItem>, Option<String>, Option<i32>)> {
    (0..5)
        .map(|i| {
            let p = para(doc, i);
            let left = p.resolved_list_indent.map(|ind| ind.start_twips);
            (p.list_item, p.resolved_marker.clone(), left)
        })
        .collect()
}

/// #651 — a `<w:numPr>` holding only `<w:ilvl>` moves the paragraph within
/// the list its style names, and a style holding only it moves within its
/// parent's (it used to read as `numId` 0 and take the paragraph out of the
/// list). Every save keeps spelling the level alone.
#[test]
fn a_numpr_with_only_a_level_moves_within_the_styles_list() {
    let archive = read_docx(&list_level_docx()).expect("read");
    let doc = &archive.document;
    let (top, second) = (
        (item(2, 0), Some("\u{2022}".to_string()), Some(720)),
        (item(2, 1), Some("o".to_string()), Some(1440)),
    );
    let want = vec![top.clone(), second.clone(), second, top, (None, None, None)];
    assert_eq!(levels(doc), want);

    let bytes = write_docx(&archive, doc).expect("write");
    assert!(entry(&bytes, "word/document.xml").contains(LIST_LEVEL_BODY));

    /* Every paragraph dirty: each `<w:pPr>` is written again, in the source's
    words, on the save against the package and on the one without. */
    let mut typed = doc.clone();
    for i in 0..5 {
        typed = typed.insert_text(at(i), "x");
    }
    for bytes in [
        write_docx(&archive, &typed).expect("write"),
        save_docx(&typed).expect("save"),
    ] {
        let xml = entry(&bytes, "word/document.xml");
        let mut body = LIST_LEVEL_BODY.to_string();
        for text in ["Top", "Level by the p", "Level by the s", "Back", "No list"] {
            body = body.replace(&format!(">{text}"), &format!(">x{text}"));
        }
        assert!(xml.contains(&body), "{xml}");
        assert_eq!(levels(&read_docx(&bytes).expect("re-read").document), want);
    }

    /* Shift+Tab on the paragraph that spells a level: it is on the level of
    its style again and spells none (issue #1199). */
    let up = doc.change_list_level_on_range(at(1), at(1), -1);
    assert_eq!(para(&up, 1).list_item, item(2, 0));
    let (bytes, back) = save_and_reread(&archive, &up);
    let own = r#"<w:pStyle w:val="ListBullet"/><w:numPr><w:ilvl w:val="1"/></w:numPr>"#;
    let body = LIST_LEVEL_BODY.replace(own, r#"<w:pStyle w:val="ListBullet"/>"#);
    assert_ne!(body, LIST_LEVEL_BODY);
    assert!(entry(&bytes, "word/document.xml").contains(&body));
    assert_eq!(levels(&back.document), levels(&up));
}

/// #651 — editing a style that holds only a level, and rebuilding the part
/// from the model, keep it a level alone.
#[test]
fn a_style_with_only_a_level_is_written_with_only_a_level() {
    let archive = read_docx(&list_level_docx()).expect("read");
    let centred = archive.document.modify_style(
        "ListBullet2",
        Some(ParaProperties {
            alignment: Some(engine::Alignment::Center),
            ..Default::default()
        }),
        None,
        None,
        None,
    );
    let level_only = r#"<w:numPr><w:ilvl w:val="1"/></w:numPr>"#;
    let (bytes, back) = save_and_reread(&archive, &centred);
    let styles = entry(&bytes, "word/styles.xml");
    assert_eq!(styles.matches(level_only).count(), 1, "{styles}");
    assert_eq!(levels(&back.document), levels(&archive.document));
    let rebuilt = String::from_utf8(build_styles_xml(&centred)).expect("utf8");
    assert_eq!(rebuilt.matches(level_only).count(), 1, "{rebuilt}");
    assert!(!rebuilt.contains(r#"<w:numId w:val="0"/>"#), "{rebuilt}");
}

/// #651 — a level is any `u8` the source spells: 255 (no such level exists)
/// overflowed the "deeper levels" walk of both marker resolvers.
#[test]
fn a_level_past_the_last_one_reads_and_restamps() {
    let mut package = Vec::new();
    {
        let source = list_level_docx();
        let mut zip = zip::ZipArchive::new(Cursor::new(source.as_slice())).expect("zip");
        let mut out = ZipWriter::new(Cursor::new(&mut package));
        for i in 0..zip.len() {
            let mut f = zip.by_index(i).expect("entry");
            let mut b = String::new();
            std::io::Read::read_to_string(&mut f, &mut b).expect("utf8");
            let b = b.replace(r#"<w:ilvl w:val="1"/>"#, r#"<w:ilvl w:val="255"/>"#);
            out.start_file(f.name(), SimpleFileOptions::default())
                .expect("start");
            out.write_all(b.as_bytes()).expect("write");
        }
        out.finish().expect("finish");
    }
    let doc = read_docx(&package).expect("read").document;
    assert_eq!(para(&doc, 1).list_item, item(2, 255));
    assert_eq!(para(&doc, 2).list_item, item(2, 255));
    let doc = doc.toggle_list_on_range(at(4), at(4), engine::numbering::ListSynthesisKind::Bullet);
    assert_eq!(para(&doc, 0).resolved_marker.as_deref(), Some("\u{2022}"));
}

fn bottom_rule() -> CellBorders {
    CellBorders {
        bottom: Some(BorderStroke {
            style: BorderStyle::Double,
            size_eighth_pt: 12,
            color: Some([0x1F, 0x4E, 0x79, 0xFF]),
            ..Default::default()
        }),
        ..Default::default()
    }
}

/// #432 — a bottom border set by the command survives `ApplyStyle` (it is
/// the paragraph's own `<w:pBdr>`), is written, and re-reads.
#[test]
fn command_borders_survive_a_restyle_and_a_save() {
    let archive = open();
    let doc = archive
        .document
        .set_paragraph_borders(at(4), at(4), Some(bottom_rule()))
        .set_paragraph_style(at(4), at(4), Some("Heading1".into()));
    /* The command carries no `w:space`; a new edge takes Word's 1 pt
    (issue #648). */
    let mut placed = bottom_rule();
    placed.bottom.as_mut().expect("bottom").space_pt = Some(1);
    let p = para(&doc, 4);
    assert_eq!(p.direct_overrides.borders, Some(placed.clone()));
    assert_eq!(p.props.borders, Some(placed), "kept by the restyle");
    let (bytes, back) = save_and_reread(&archive, &doc);
    assert!(nth_p(&entry(&bytes, "word/document.xml"), 4).contains(
        r#"<w:pBdr><w:bottom w:val="double" w:sz="12" w:space="1" w:color="1F4E79"/></w:pBdr>"#
    ));
    assert_eq!(para(&back.document, 4).props.borders, p.props.borders);
    assert_eq!(
        para(&back.document, 4).direct_overrides.borders,
        p.direct_overrides.borders
    );
}

/// #432 — clearing the borders of a `Boxed` paragraph removes the
/// style's top edge with Word's explicit `none`; the re-read paints
/// nothing.
#[test]
fn clearing_a_style_border_writes_the_removal() {
    let archive = open();
    let before = para(&archive.document, 5).props.borders.clone();
    assert!(
        before.as_ref().is_some_and(|b| b.top.is_some()),
        "{before:?}"
    );
    let doc = archive.document.set_paragraph_borders(at(5), at(5), None);
    let shown = para(&doc, 5).props.borders.clone().expect("edges");
    assert_eq!(shown.top.map(|s| s.style), Some(BorderStyle::None));
    let (bytes, back) = save_and_reread(&archive, &doc);
    assert!(
        nth_p(&entry(&bytes, "word/document.xml"), 5)
            .contains(r#"<w:pBdr><w:top w:val="none" w:sz="0"/></w:pBdr>"#)
    );
    let reread = para(&back.document, 5)
        .props
        .borders
        .clone()
        .expect("edges");
    assert_eq!(reread.top.map(|s| s.style), Some(BorderStyle::None));
}
