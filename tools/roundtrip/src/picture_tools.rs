//! Steps 265 to 269 - what the picture tools change in the file.
//!
//! A picture's `<w:drawing>` is edited in its source bytes: every step here
//! compares the whole `word/document.xml` with the source in which only the
//! named elements were replaced.

use super::picture_framing::{first_difference, picture, save, with_paragraph};
use super::read_docx;
use anyhow::{Context, Result, bail};
use engine::{BlockPath, DocumentTree, ImageCrop, ImageFraming, PictureFrameChange};
use format_docx::test_fixtures::{
    FRAMED_EXTENT, framed_pictures_document_xml, framed_pictures_docx,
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
