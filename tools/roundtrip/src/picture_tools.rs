//! Steps 265 to 269 - what the picture tools change in the file.
//!
//! A picture's `<w:drawing>` is edited in its source bytes: every step here
//! compares the whole `word/document.xml` with the source in which only the
//! named elements were replaced.

use super::picture_framing::{first_difference, picture, save, with_paragraph};
use super::read_docx;
use anyhow::{Context, Result, bail};
use engine::{
    BlockPath, DocumentTree, ImageCrop, ImageFraming, PictureFrameChange, PictureWrap, WrapKind,
};
use format_docx::test_fixtures::{
    FRAMED_EXTENT, bordered_picture_docx, charts_docx, framed_pictures_document_xml,
    framed_pictures_docx, shapes_docx,
};

/// One changed document on both save paths: `document.xml` is exactly `want`.
fn expect(
    step: &str,
    archive: &format_docx::DocxArchive,
    doc: &DocumentTree,
    want: &str,
) -> Result<Vec<DocumentTree>> {
    save(step, archive, doc)?
        .into_iter()
        .map(|(xml, reread)| {
            if xml != want {
                bail!(
                    "{step}: the save changed more than it should, at {}",
                    first_difference(&xml, want)
                );
            }
            Ok(reread)
        })
        .collect()
}

/// Step 265 - issue #853: crop, turn and mirror.
///
/// a. Each picture of the fixture cropped, turned and mirrored in one edit:
///    only `<a:srcRect>`, the attributes of `<a:xfrm>`, the extents and
///    `<wp:effectExtent>` change, and the file reads back as that picture.
/// b. Each one reset to the whole, upright picture: the crop and the turn
///    leave the file, everything else stays.
/// c. An edit taken back by hand is the source again, byte for byte.
pub(crate) fn run_picture_frame_roundtrip() -> Result<()> {
    let archive = read_docx(&framed_pictures_docx()).context("step 265: read")?;
    let source = framed_pictures_document_xml();
    let doc = &archive.document;
    let (cx, cy) = FRAMED_EXTENT;
    let change = |doc: &DocumentTree, i: usize, framing: ImageFraming, size: (i64, i64)| {
        let (at, _, _) = picture(doc, i)?;
        doc.try_set_picture_frame_at(
            &BlockPath::top(i as u32),
            at,
            PictureFrameChange {
                framing: Some(framing),
                size_emu: Some(size),
                ..Default::default()
            },
        )
        .with_context(|| format!("step 265: picture {i} did not change"))
    };
    /* The tags of picture `i` as the source has them. */
    let tags = |i: usize| -> Result<(String, String, String)> {
        let p = source.split("<w:p>").nth(i + 1).context("a paragraph")?;
        let tag = |name: &str| {
            let at = p.find(&format!("<{name}")).unwrap_or(p.len());
            let len = p[at..].find('>').map_or(0, |n| n + 1);
            p[at..at + len].to_string()
        };
        Ok((tag("a:srcRect"), tag("a:xfrm"), tag("wp:effectExtent")))
    };
    for i in 0..5 {
        let (_, _, was) = picture(doc, i)?;
        let (src_rect, transform, effect) = tags(i)?;
        let (h, v) = was.effect_extent_emu(cx, cy);
        if effect != format!(r#"<wp:effectExtent l="{h}" t="{v}" r="{h}" b="{v}"/>"#) {
            bail!("step 265: the fixture's effect extent {effect} is not its turn's");
        }
        /* a. */
        let framing = ImageFraming {
            crop: ImageCrop {
                left: 10_000,
                top: 0,
                right: 40_000,
                bottom: -5_000,
            },
            rotation: 45 * 60_000,
            flip_h: false,
            flip_v: true,
            washout: false,
        };
        let size = (cx / 2, cy + 50_000);
        let edited = change(doc, i, framing, size)?;
        let (h, v) = framing.effect_extent_emu(size.0, size.1);
        let cropped = r#"<a:srcRect l="10000" r="40000" b="-5000"/>"#;
        let want = with_paragraph(&source, i, |p| {
            let p = if src_rect.is_empty() {
                p.replace("<a:stretch>", &format!("{cropped}<a:stretch>"))
            } else {
                p.replace(&src_rect, cropped)
            };
            p.replace(
                &transform,
                &if was.flip_h || was.rotation != 0 {
                    r#"<a:xfrm rot="2700000" flipV="1">"#.to_string()
                } else {
                    transform.replace('>', r#" rot="2700000" flipV="1">"#)
                },
            )
            .replace(
                &effect,
                &format!(r#"<wp:effectExtent l="{h}" t="{v}" r="{h}" b="{v}"/>"#),
            )
            .replace(
                &format!(r#"cx="{cx}" cy="{cy}""#),
                &format!(r#"cx="{}" cy="{}""#, size.0, size.1),
            )
        });
        for reread in expect("step 265a", &archive, &edited, &want)? {
            let (_, extent, back) = picture(&reread, i)?;
            if extent != size || back != framing {
                bail!("step 265a: picture {i} re-read as {extent:?} {back:?}");
            }
        }
        /* b. */
        if was != ImageFraming::default() {
            let reset = change(doc, i, ImageFraming::default(), FRAMED_EXTENT)?;
            let want = with_paragraph(&source, i, |p| {
                p.replace(&src_rect, "<a:srcRect/>")
                    .replace(&transform, "<a:xfrm>")
                    .replace(&effect, r#"<wp:effectExtent l="0" t="0" r="0" b="0"/>"#)
            });
            for reread in expect("step 265b", &archive, &reset, &want)? {
                if picture(&reread, i)?.2 != ImageFraming::default() {
                    bail!("step 265b: picture {i} is still framed");
                }
            }
        }
        /* c. */
        let back = change(&edited, i, was, FRAMED_EXTENT)?;
        expect("step 265c", &archive, &back, &source)?;
    }
    println!(
        "[roundtrip] step 265 OK — crop, turn and mirror change srcRect, xfrm, extents and effectExtent only; taken back, the source"
    );
    Ok(())
}

/// Step 267 - issue #896: alternative text and the decorative mark.
///
/// a. Each picture of the fixture described anew: only the value of `descr`
///    changes, line breaks as character references.
/// b. Marked as decorative: `<wp:docPr>` gains the extension, nothing else
///    moves, and the text stays for the day the mark goes.
/// c. The old text again is the source, byte for byte.
/// d. A picture made here, in the line and floating, says it in the drawing
///    the writer builds, and the next save repeats those bytes.
pub(crate) fn run_alt_text_roundtrip() -> Result<()> {
    let archive = read_docx(&framed_pictures_docx()).context("step 267: read")?;
    let source = framed_pictures_document_xml();
    let doc = &archive.document;
    let describe = |doc: &DocumentTree, i: usize, text: &str, decorative: bool| {
        let (at, _, _) = picture(doc, i)?;
        doc.try_set_alt_text_at(&BlockPath::top(i as u32), at, text, decorative)
            .with_context(|| format!("step 267: picture {i} says that already"))
    };
    let told = |doc: &DocumentTree, i: usize| -> Result<engine::AltText> {
        doc.blocks[i]
            .as_paragraph()
            .and_then(|p| p.inline_objects.first())
            .and_then(engine::InlineObject::alt_text)
            .with_context(|| format!("step 267: picture {i} cannot be described"))
    };
    let mark = r#"<a:extLst xmlns:a="http://schemas.openxmlformats.org/drawingml/2006/main"><a:ext uri="{C183D7F6-B498-43B3-948B-1728B52AA6E4}"><adec:decorative xmlns:adec="http://schemas.microsoft.com/office/drawing/2017/decorative" val="1"/></a:ext></a:extLst>"#;
    for i in 0..5 {
        let was = told(doc, i)?;
        let old = format!(r#"descr="{}""#, was.text);
        /* a. */
        let text = "Two \"halves\"\nred & blue";
        let new = r#"descr="Two &quot;halves&quot;&#xA;red &amp; blue""#;
        let described = describe(doc, i, text, false)?;
        let want = with_paragraph(&source, i, |p| p.replace(&old, new));
        for reread in expect("step 267a", &archive, &described, &want)? {
            if told(&reread, i)?.text != text {
                bail!("step 267a: picture {i} re-read as {:?}", told(&reread, i)?);
            }
        }
        /* b. */
        let decorative = describe(&described, i, text, true)?;
        let want = with_paragraph(&source, i, |p| {
            p.replace(&format!("{old}/>"), &format!("{new}>{mark}</wp:docPr>"))
        });
        for reread in expect("step 267b", &archive, &decorative, &want)? {
            let back = told(&reread, i)?;
            if back.decorative != Some(true) || back.text != text {
                bail!("step 267b: picture {i} re-read as {back:?}");
            }
        }
        /* c. */
        let back = describe(&described, i, &was.text, false)?;
        expect("step 267c", &archive, &back, &source)?;
    }
    /* d. */
    let blob = engine::ImageBlob {
        content_type: "image/png".into(),
        data: format_docx::test_fixtures::flag_png().into(),
    };
    for floating in [false, true] {
        let mut made = DocumentTree::from_paragraphs(["made here".to_string()])
            .insert_inline_image_at(
                engine::LogicalPos::new(BlockPath::top(0), 0),
                blob.clone(),
                914_400,
                457_200,
            );
        if floating {
            let p = made.blocks[0].as_paragraph_mut().context("a paragraph")?;
            p.inline_objects[0].anchor = Some(Box::default());
        }
        let made = describe(&made, 0, "Made <here>", true)?;
        let bytes = format_docx::save_docx(&made).context("step 267d: save")?;
        let first = String::from_utf8(super::extract_doc_xml(&bytes)?)?;
        let props = format!(
            r#"<wp:docPr id="1" name="Picture" descr="Made &lt;here&gt;">{mark}</wp:docPr>"#
        );
        if !first.contains(&props) {
            bail!("step 267d: the drawing does not say it: {first}");
        }
        let reread = read_docx(&bytes).context("step 267d: re-read")?.document;
        if told(&reread, 0)? != told(&made, 0)? {
            bail!("step 267d: re-read as {:?}", told(&reread, 0)?);
        }
        let again = format_docx::save_docx(&reread).context("step 267d: save again")?;
        if super::extract_doc_xml(&again)? != first.as_bytes() {
            bail!("step 267d: the next save writes other bytes");
        }
    }
    println!(
        "[roundtrip] step 267 OK — a description changes `descr` only, the decorative mark adds its extension only; a picture made here says both"
    );
    Ok(())
}

/// Step 268 - issue #137: Wrap Text from both sides.
///
/// a. Each picture in the line of text made floating: the drawing keeps its
///    extent, its description and its graphic byte for byte, and reads back
///    with the place and the wrap it was given.
/// b. Put back into the line it is the source again, byte for byte; so is a
///    floating one of the file that only went through another wrap.
/// c. A shape and a chart, which have no other drawing than the one they came
///    with, do the same.
/// d. Issue #869 - another wrap of a picture with a border and a shadow changes
///    the wrap and the layer in the file, nothing else.
pub(crate) fn run_picture_wrap_roundtrip() -> Result<()> {
    const PLACE: (i64, i64) = (127_000, -63_500);
    let square = PictureWrap::Floating {
        wrap: WrapKind::Square,
        behind_doc: false,
    };
    /* The wrap element's own bytes are there only once it is read. */
    let object = |doc: &DocumentTree, block: usize, at: u32| -> Result<_> {
        let p = doc.blocks.get(block).and_then(|b| b.as_paragraph());
        let mut objects = p.context("step 268: a paragraph")?.inline_objects.iter();
        let io = objects.find(|io| io.at == at);
        let io = io.with_context(|| format!("step 268: block {block} lost its object"))?;
        let mut anchor = io.anchor.clone();
        if let Some(a) = &mut anchor {
            a.wrap_xml = None;
        }
        Ok((io.kind.clone(), anchor))
    };
    for (what, bytes) in [
        ("pictures", framed_pictures_docx()),
        ("shapes", shapes_docx()),
        ("charts", charts_docx()),
    ] {
        let archive = read_docx(&bytes).context("step 268: read")?;
        let source = String::from_utf8(super::extract_doc_xml(&bytes)?)?;
        let doc = &archive.document;
        let mut lifted = 0;
        for block in 0..doc.blocks.len() {
            let Some(p) = doc.blocks[block].as_paragraph() else {
                continue;
            };
            let first = p.inline_objects.iter().find(|io| {
                io.anchor.is_none() && matches!(io.kind, engine::InlineKind::Image { .. })
            });
            let Some(at) = first.map(|io| io.at) else {
                continue;
            };
            /* Issue #941 - VML says it in its style and its `<w10:wrap>`. */
            let vml = first
                .and_then(|io| io.source_xml.as_deref())
                .is_some_and(|s| s.starts_with(b"<w:pict"));
            let path = BlockPath::top(block as u32);
            let set = |doc: &DocumentTree, wrap| {
                doc.try_set_picture_wrap_at(&path, at, wrap, PLACE)
                    .with_context(|| format!("step 268: {what}, block {block} did not change"))
            };
            /* a. */
            let floating = set(doc, square)?;
            let want = object(&floating, block, at)?;
            for (xml, reread) in save("step 268a", &archive, &floating)? {
                let got = object(&reread, block, at)?;
                if got != want {
                    bail!("step 268a: {what}, block {block} re-read as {got:?}");
                }
                let graphic = |xml: &str| xml.matches("<a:graphic ").count();
                let wrap = match vml {
                    true => "type=\"square\"",
                    false => "<wp:wrapSquare ",
                };
                if graphic(&xml) != graphic(&source) || !xml.contains(wrap) {
                    bail!("step 268a: {what}, block {block}: the drawing is not the same");
                }
            }
            /* b. */
            let back = set(&floating, PictureWrap::InLine)?;
            expect(
                &format!("step 268b, {what} {block}"),
                &archive,
                &back,
                &source,
            )?;
            lifted += 1;
        }
        if lifted == 0 {
            bail!("step 268: no {what} in the line of text");
        }
    }
    /* d. */
    let bytes = bordered_picture_docx();
    let archive = read_docx(&bytes).context("step 268d: read")?;
    let source = String::from_utf8(super::extract_doc_xml(&bytes)?)?;
    for (wrap, element) in [
        (WrapKind::TopAndBottom, "<wp:wrapTopAndBottom/>"),
        (WrapKind::None, "<wp:wrapNone/>"),
    ] {
        let behind_doc = wrap == WrapKind::None;
        let other = PictureWrap::Floating { wrap, behind_doc };
        let doc = &archive.document;
        let doc = doc.try_set_picture_wrap_at(&BlockPath::top(0), 0, other, (0, 0));
        let layer = format!("behindDoc=\"{}\"", u8::from(behind_doc));
        let want = source
            .replace("<wp:wrapSquare wrapText=\"bothSides\"/>", element)
            .replace("behindDoc=\"0\"", &layer);
        let doc = doc.context("step 268d: the wrap did not change")?;
        expect("step 268d", &archive, &doc, &want)?;
    }
    println!(
        "[roundtrip] step 268 OK — a picture, a shape and a chart leave the line of text and go back; back, the source; another wrap keeps border, shadow and name"
    );
    Ok(())
}
