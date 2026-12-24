//! Step 95 — issue #191: pictures cropped, padded, turned and mirrored.
//!
//! `<a:srcRect>` and `<a:xfrm rot flipH flipV>` are read into the model
//! (`engine::ImageFraming`), and no save loses them: a zero-edit save is
//! byte-identical, a resize or a drag changes only its own numbers inside the
//! source `<w:drawing>`, and a picture that has no source markup (a paste) is
//! spelled out from the typed fields.

use super::{assert_document_xml_well_formed, extract_doc_xml, read_docx};
use anyhow::{Context, Result, bail};
use engine::{
    Block, BlockPath, DocumentTree, ImageCrop, ImageFraming, InlineKind, InlineObject, LogicalPos,
};
use format_docx::test_fixtures::{
    FRAMED_EXTENT, FRAMED_PICTURE_TEXTS, framed_pictures_document_xml, framed_pictures_docx,
};

/// What the markup of the five pictures says: whole, cropped to its middle,
/// a quarter turn, a quarter of padding on every side, mirrored + tilted.
fn framings() -> [ImageFraming; 5] {
    let base = ImageFraming::default();
    let crop = |left, top, right, bottom| ImageCrop {
        left,
        top,
        right,
        bottom,
    };
    [
        base,
        ImageFraming {
            crop: crop(25_000, 0, 25_000, 15_000),
            ..base
        },
        ImageFraming {
            rotation: 90 * 60_000,
            ..base
        },
        ImageFraming {
            crop: crop(-25_000, -25_000, -25_000, -25_000),
            ..base
        },
        ImageFraming {
            rotation: 30 * 60_000,
            flip_h: true,
            ..base
        },
    ]
}

/// The picture of paragraph `block`: its offset, extent (the UNROTATED frame)
/// and framing.
pub(crate) fn picture(doc: &DocumentTree, block: usize) -> Result<(u32, (i64, i64), ImageFraming)> {
    let object: &InlineObject = doc
        .blocks
        .get(block)
        .and_then(Block::as_paragraph)
        .and_then(|p| p.inline_objects.first())
        .with_context(|| format!("step 95: no picture in paragraph {block}"))?;
    match &object.kind {
        InlineKind::Image {
            width_emu,
            height_emu,
            framing,
            ..
        } => Ok((object.at, (*width_emu, *height_emu), *framing)),
        other => bail!("step 95: paragraph {block} holds {other:?}, not a picture"),
    }
}

/// `doc` saved on both paths; each part well-formed and re-read.
pub(crate) fn save(
    step: &str,
    archive: &format_docx::DocxArchive,
    doc: &DocumentTree,
) -> Result<Vec<(String, DocumentTree)>> {
    let mut out = Vec::new();
    for (path, bytes) in [
        (
            "write_docx",
            format_docx::write_docx(archive, doc).with_context(|| format!("{step} write"))?,
        ),
        (
            "save_docx",
            format_docx::save_docx(doc).with_context(|| format!("{step} ui save"))?,
        ),
    ] {
        assert_document_xml_well_formed(&bytes).with_context(|| format!("{step} {path}"))?;
        let xml = String::from_utf8(extract_doc_xml(&bytes)?).context("utf8")?;
        let reread = read_docx(&bytes).with_context(|| format!("{step} {path} re-read"))?;
        out.push((xml, reread.document));
    }
    Ok(out)
}

/// `source` with paragraph `block` rewritten by `edit`.
pub(crate) fn with_paragraph(source: &str, block: usize, edit: impl Fn(&str) -> String) -> String {
    source
        .split("<w:p>")
        .enumerate()
        .map(|(i, p)| {
            /* Piece 0 is the prolog and the root. */
            if i == block + 1 {
                edit(p)
            } else {
                p.to_string()
            }
        })
        .collect::<Vec<_>>()
        .join("<w:p>")
}

/// The first byte where two parts differ, with what stands there.
pub(crate) fn first_difference(got: &str, want: &str) -> String {
    let at = got
        .bytes()
        .zip(want.bytes())
        .position(|(a, b)| a != b)
        .unwrap_or_else(|| got.len().min(want.len()));
    let around = |s: &str| {
        let bytes = s.as_bytes();
        let (from, to) = (at.saturating_sub(40), (at + 80).min(bytes.len()));
        String::from_utf8_lossy(bytes.get(from..to).unwrap_or_default()).into_owned()
    };
    format!("byte {at}: saved …{}… want …{}…", around(got), around(want))
}

/// a. The crop, padding, rotation and mirror of every picture are read, the
///    extent is the unrotated frame; a zero-edit save is byte-identical.
/// b. Typing beside each picture is a pure insertion: the drawing stays.
/// c. A resize of each picture changes only its extents (and the share of
///    `<wp:effectExtent>` its new bounding box needs); crop, rotation, mirror,
///    alternative text and `<a:extLst>` stay byte for byte.
/// d. A drag of the floating picture changes only its two positions.
/// e. A picture with no source markup is spelled out in schema order and
///    re-reads as the same picture.
pub(crate) fn run_picture_framing_roundtrip() -> Result<()> {
    let bytes = framed_pictures_docx();
    let source = framed_pictures_document_xml();
    let archive = read_docx(&bytes).context("step 95: read")?;
    let doc = &archive.document;
    let framings = framings();
    let (cx, cy) = FRAMED_EXTENT;

    /* a. */
    for (i, want) in framings.iter().enumerate() {
        let (_, extent, framing) = picture(doc, i)?;
        if framing != *want || extent != FRAMED_EXTENT {
            bail!("step 95a: picture {i} read as {extent:?} {framing:?}, want {want:?}");
        }
    }
    for (xml, _) in save("step 95a", &archive, doc)? {
        if xml != source {
            bail!(
                "step 95a: a zero-edit save changed the part at {}",
                first_difference(&xml, &source)
            );
        }
    }
    println!(
        "[roundtrip] step 95a OK — srcRect / rot / flipH read; a zero-edit save is byte-identical"
    );

    /* b. */
    for (i, text) in FRAMED_PICTURE_TEXTS.iter().enumerate() {
        let typed = doc.insert_text(
            LogicalPos::new(BlockPath::top(i as u32), text.len() as u32),
            "!",
        );
        let want = with_paragraph(&source, i, |p| {
            /* The last run of the paragraph takes the character. */
            let at = p.rfind("</w:t></w:r></w:p>").unwrap_or(p.len());
            format!("{}!{}", &p[..at], &p[at..])
        });
        for (xml, _) in save("step 95b", &archive, &typed)? {
            if xml != want {
                bail!(
                    "step 95b: typing beside picture {i} rewrote the part at {}",
                    first_difference(&xml, &want)
                );
            }
        }
    }
    println!("[roundtrip] step 95b OK — typing beside each picture is a pure insertion");

    /* c. */
    let (nw, nh) = (cx / 2, cy / 2);
    for (i, framing) in framings.iter().enumerate() {
        let (at, _, _) = picture(doc, i)?;
        let resized = doc.resize_inline_image_at(&BlockPath::top(i as u32), at, nw, nh);
        let (h, v) = framing.effect_extent_emu(cx, cy);
        let (new_h, new_v) = framing.effect_extent_emu(nw, nh);
        let want = with_paragraph(&source, i, |p| {
            p.replace(
                &format!(r#"cx="{cx}" cy="{cy}""#),
                &format!(r#"cx="{nw}" cy="{nh}""#),
            )
            .replace(
                &format!(r#"l="{h}" t="{v}" r="{h}" b="{v}""#),
                &format!(r#"l="{new_h}" t="{new_v}" r="{new_h}" b="{new_v}""#),
            )
        });
        for (xml, reread) in save("step 95c", &archive, &resized)? {
            if xml != want {
                bail!(
                    "step 95c: a resize of picture {i} changed more than its extents, at {}",
                    first_difference(&xml, &want)
                );
            }
            let (_, extent, back) = picture(&reread, i)?;
            if extent != (nw, nh) || back != *framing {
                bail!("step 95c: picture {i} re-read as {extent:?} {back:?}");
            }
        }
    }
    println!(
        "[roundtrip] step 95c OK — a resize changes the extents only and keeps crop, rotation, mirror and alternative text"
    );

    /* d. */
    let (at, _, _) = picture(doc, 4)?;
    let moved = doc.move_floating_image_at(&BlockPath::top(4), at, 914_400, -63_500);
    let want = source
        .replace(
            "<wp:align>right</wp:align>",
            "<wp:posOffset>914400</wp:posOffset>",
        )
        .replace(
            "<wp:posOffset>342900</wp:posOffset>",
            "<wp:posOffset>-63500</wp:posOffset>",
        );
    for (xml, reread) in save("step 95d", &archive, &moved)? {
        if xml != want {
            bail!(
                "step 95d: a drag changed more than the position, at {}",
                first_difference(&xml, &want)
            );
        }
        if picture(&reread, 4)?.2 != framings[4] {
            bail!("step 95d: the dragged picture lost its rotation / mirror");
        }
    }
    println!("[roundtrip] step 95d OK — a drag changes the two positions only");

    /* e. */
    let mut bare = doc.clone();
    for b in bare.blocks.iter_mut() {
        if let Block::Paragraph(p) = b {
            for object in &mut p.inline_objects {
                object.source_xml = None;
            }
            (p.dirty, p.source_xml) = (true, None);
        }
    }
    for (xml, reread) in save("step 95e", &archive, &bare)? {
        for want in [
            r#"<a:srcRect l="25000" r="25000" b="15000"/><a:stretch>"#,
            r#"<a:srcRect l="-25000" t="-25000" r="-25000" b="-25000"/><a:stretch>"#,
            r#"<a:xfrm rot="5400000"><a:off"#,
            r#"<a:xfrm rot="1800000" flipH="1"><a:off"#,
        ] {
            if xml.matches(want).count() != 1 {
                bail!("step 95e: a regenerated picture does not spell {want}\n{xml}");
            }
        }
        for (i, framing) in framings.iter().enumerate() {
            let (_, extent, back) = picture(&reread, i)?;
            if extent != FRAMED_EXTENT || back != *framing {
                bail!("step 95e: picture {i} re-read as {extent:?} {back:?}");
            }
        }
    }
    println!(
        "[roundtrip] step 95e OK — a picture with no source markup is written with its crop, rotation and mirror"
    );
    Ok(())
}
