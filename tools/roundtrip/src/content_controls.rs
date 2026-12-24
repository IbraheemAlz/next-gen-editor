//! Step 220 — content controls (issue #862), on
//! `format_docx::test_fixtures::content_controls_docx` (committed as
//! `content_controls.docx`): every kind is read, an untouched control keeps
//! its bytes, a changed one gives up only the bytes that say its value.

use super::{assert_document_xml_well_formed, extract_doc_xml, read_docx};
use anyhow::{Context, Result, bail};
use engine::SpanStyle;
use engine::content_control::{
    ControlContent, ControlKind, PlacedControl, with_checked, with_full_date, with_placeholder_flag,
};
use format_docx::test_fixtures::content_controls_docx;
use format_docx::{save_docx, write_docx};

fn doc_xml(bytes: &[u8]) -> Result<String> {
    String::from_utf8(extract_doc_xml(bytes)?).context("utf8 document.xml")
}

fn by_id(controls: &[PlacedControl], id: i64) -> Result<PlacedControl> {
    controls
        .iter()
        .find(|c| c.control.id == Some(id))
        .cloned()
        .with_context(|| format!("control {id}"))
}

fn text(text: &str) -> ControlContent {
    ControlContent {
        text: text.into(),
        style: SpanStyle::default(),
        symbol: None,
    }
}

/// a. Fifteen controls and their locks; the zero-edit
///    save is byte-identical on both save paths.
/// b. A ticked box, a chosen item, a date and a name typed over their
///    placeholders: outside those four controls no byte changes, and inside
///    them the opener keeps everything but its value and the placeholder
///    flag. The re-read shows the new values.
pub(super) fn run_content_controls_roundtrip() -> Result<()> {
    let fixture = content_controls_docx("");
    let archive = read_docx(&fixture).context("read the controls")?;
    let doc = &archive.document;
    let source = doc_xml(&fixture)?;
    for (path, saved) in [
        ("write_docx", write_docx(&archive, doc)?),
        ("save_docx", save_docx(doc)?),
    ] {
        if doc_xml(&saved)? != source {
            bail!("{path}: untouched controls drifted");
        }
    }
    let controls = doc.content_controls();
    if controls.len() != 15 {
        bail!("expected 15 controls, read {}", controls.len());
    }
    let fixed = by_id(&controls, 1008)?.control;
    let locked = by_id(&controls, 1009)?.control;
    if !fixed.control_locked || fixed.content_locked || !locked.content_locked {
        bail!("locks not read: {fixed:?} / {locked:?}");
    }
    println!("[roundtrip] step 220a OK — 15 content controls read; zero-edit save byte-identical");

    let mut edited = doc.clone();
    let mut fill = |id: i64,
                    content: ControlContent,
                    patch: &dyn Fn(&[u8]) -> Option<Vec<u8>>|
     -> Result<()> {
        let c = by_id(&edited.content_controls(), id)?;
        edited = edited
            .with_control_content(&c, &content, patch)
            .with_context(|| format!("fill control {id}"))?
            .0;
        Ok(())
    };
    fill(1001, text("\u{2612}"), &|xml| with_checked(xml, true))?;
    fill(1003, text("North"), &|xml| {
        with_placeholder_flag(xml, false)
    })?;
    fill(1005, text("Thursday, 24 December 2026"), &|xml| {
        with_placeholder_flag(&with_full_date(xml, Some((2026, 12, 24)))?, false)
    })?;
    fill(1007, text("Ann & Co"), &|xml| {
        with_placeholder_flag(xml, false)
    })?;
    let saved = write_docx(&archive, &edited).context("write the values")?;
    assert_document_xml_well_formed(&saved).context("the values")?;
    let got = doc_xml(&saved)?;
    let run = |t: &str| format!("<w:r><w:t>{t}</w:t></w:r>");
    let grey = |t: &str| {
        format!("<w:r><w:rPr><w:rStyle w:val=\"PlaceholderText\"/></w:rPr><w:t>{t}</w:t></w:r>")
    };
    /* The openers, as they must read now. */
    let mut want = source.clone();
    for (from, to) in [
        (
            "<w14:checked w14:val=\"0\"/>".to_owned(),
            "<w14:checked w14:val=\"1\"/>".to_owned(),
        ),
        (
            "<w:showingPlcHdr/><w:dropDownList>".to_owned(),
            "<w:dropDownList>".to_owned(),
        ),
        (grey("Choose an item."), run("North")),
        (
            "<w:showingPlcHdr/><w:date><w:dateFormat".to_owned(),
            "<w:date w:fullDate=\"2026-12-24T00:00:00Z\"><w:dateFormat".to_owned(),
        ),
        (
            grey("Click or tap to enter a date."),
            run("Thursday, 24 December 2026"),
        ),
        (
            "</w:placeholder><w:showingPlcHdr/>".to_owned(),
            "</w:placeholder>".to_owned(),
        ),
        (grey("Enter your full name"), run("Ann &amp; Co")),
    ] {
        if !want.contains(&from) {
            bail!("the fixture has no {from}");
        }
        want = want.replacen(&from, &to, 1);
    }
    /* The box's run is compared by its text: its look is the caller's. */
    let cut = |xml: &str| -> Result<(String, String)> {
        let at = xml.find("<w:id w:val=\"1001\"/>").context("the box")?;
        let from = at + xml[at..].find("<w:sdtContent>").context("its content")?;
        let to = from + xml[from..].find("</w:sdtContent>").context("its end")?;
        Ok((
            format!("{}{}", &xml[..from], &xml[to..]),
            xml[from..to].to_owned(),
        ))
    };
    let ((want, _), (got, ticked)) = (cut(&want)?, cut(&got)?);
    if got != want {
        bail!("bytes outside the values changed:\n--- want ---\n{want}\n--- got ---\n{got}");
    }
    if !ticked.contains("\u{2612}") {
        bail!("the box is not ticked: {ticked}");
    }
    let back = read_docx(&saved).context("reread the values")?.document;
    let again = back.content_controls();
    if !matches!(
        by_id(&again, 1001)?.control.kind,
        ControlKind::CheckBox { checked: true, .. }
    ) {
        bail!("the tick is lost");
    }
    let ControlKind::Date(date) = by_id(&again, 1005)?.control.kind else {
        bail!("the date control is lost");
    };
    if date.full_date != Some((2026, 12, 24)) || by_id(&again, 1007)?.control.placeholder {
        bail!("a value is lost: {date:?}");
    }
    println!("[roundtrip] step 220b OK — four values written, nothing else changed");
    Ok(())
}
