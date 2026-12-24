//! Issue #658 — the paragraph-style gallery ([`DocumentTree::style_gallery`]):
//! which styles a style menu lists, under which name, in which order.

use super::*;

fn style(id: &str, name: &str, gallery: StyleGallery) -> ParagraphStyle {
    ParagraphStyle {
        id: id.into(),
        name: name.into(),
        gallery,
        ..Default::default()
    }
}

fn quick(priority: Option<i32>) -> StyleGallery {
    StyleGallery {
        ui_priority: priority,
        q_format: true,
        ..Default::default()
    }
}

fn insert(d: &mut DocumentTree, s: ParagraphStyle) {
    d.styles.insert(s.id.clone(), s);
}

fn ids(gallery: &[GalleryEntry]) -> Vec<&str> {
    gallery.iter().map(|e| e.id.as_str()).collect()
}

/// The latent `Heading 4`–`9` an untouched document lists under "More
/// styles" (rule 5: no level above them is in use).
const DEEP_HEADINGS: [&str; 6] = [
    "Heading4", "Heading5", "Heading6", "Heading7", "Heading8", "Heading9",
];

/// The Quick Styles a document without a style of its own offers, in Word's
/// order (issue #1016: No Spacing, the quotes and List Paragraph).
const QUICK: [&str; 10] = [
    "Normal",
    "NoSpacing",
    "Heading1",
    "Heading2",
    "Heading3",
    "Title",
    "Subtitle",
    "Quote",
    "IntenseQuote",
    "ListParagraph",
];

/// `head`, then [`DEEP_HEADINGS`], then `tail`.
fn with_deep<'a>(head: &[&'a str], tail: &[&'a str]) -> Vec<&'a str> {
    head.iter()
        .copied()
        .chain(DEEP_HEADINGS)
        .chain(tail.iter().copied())
        .collect()
}

/// A Word-shaped table: `Normal` (default, qFormat, no uiPriority),
/// `Heading1` / `Heading2` (9), `Title` (10), `Subtitle` (11), `Quote`
/// (29), a custom quick style with no priority, `ListBullet` (99, not
/// quick), `BalloonText` (semiHidden + unhideWhenUsed, unused),
/// `Secret` (`w:hidden`), `Header` (semiHidden, used by a paragraph).
fn word_doc() -> DocumentTree {
    let mut d = DocumentTree::from_text("one");
    let mut normal = style("Normal", "Normal", quick(None));
    normal.is_default = true;
    insert(&mut d, normal);
    insert(&mut d, style("Heading2", "heading 2", quick(Some(9))));
    insert(&mut d, style("Heading1", "heading 1", quick(Some(9))));
    insert(&mut d, style("Title", "Title", quick(Some(10))));
    insert(&mut d, style("Subtitle", "Subtitle", quick(Some(11))));
    insert(&mut d, style("Quote", "Quote", quick(Some(29))));
    insert(&mut d, style("MyStyle", "My Style", quick(None)));
    insert(
        &mut d,
        style(
            "ListBullet",
            "List Bullet",
            StyleGallery {
                ui_priority: Some(99),
                unhide_when_used: true,
                ..Default::default()
            },
        ),
    );
    insert(
        &mut d,
        style(
            "BalloonText",
            "Balloon Text",
            StyleGallery {
                ui_priority: Some(99),
                semi_hidden: true,
                unhide_when_used: true,
                ..Default::default()
            },
        ),
    );
    insert(
        &mut d,
        style(
            "Secret",
            "Secret",
            StyleGallery {
                hidden: true,
                q_format: true,
                ..Default::default()
            },
        ),
    );
    insert(
        &mut d,
        style(
            "Header",
            "header",
            StyleGallery {
                ui_priority: Some(99),
                semi_hidden: true,
                unhide_when_used: true,
                ..Default::default()
            },
        ),
    );
    /* A header part whose paragraph uses `Header`. */
    let header_para = Paragraph {
        style_id: Some("Header".into()),
        ..Default::default()
    };
    d.headers
        .insert("rIdH".into(), vec![Block::Paragraph(header_para)]);
    d
}

#[test]
fn quick_styles_lead_in_priority_order_and_hidden_ones_are_not_listed() {
    let gallery = word_doc().style_gallery();
    assert_eq!(
        ids(&gallery),
        with_deep(
            &[
                /* Quick: the default first, then priority (ties by name),
                a style with no priority and no built-in name at 99. */
                "Normal",
                /* Not defined by the file: offered latent (rule 5). */
                "NoSpacing",
                "Heading1",
                "Heading2",
                /* Latent. */
                "Heading3",
                "Title",
                "Subtitle",
                "Quote",
                /* Latent. */
                "IntenseQuote",
                "ListParagraph",
                "MyStyle",
                /* More: the latent Heading 4–9 (priority 9) first. */
            ],
            &[
                /* `Header` is semi-hidden but USED (by the header part);
                `BalloonText` is semi-hidden and unused, `Secret` w:hidden. */
                "Header",
                "ListBullet",
            ],
        )
    );
    let quick: Vec<bool> = gallery.iter().map(|e| e.quick).collect();
    assert_eq!(quick.iter().filter(|q| **q).count(), 11);
    assert!(quick[..11].iter().all(|q| *q) && quick[11..].iter().all(|q| !q));
    let latent: Vec<&str> = gallery
        .iter()
        .filter(|e| e.latent)
        .map(|e| e.id.as_str())
        .collect();
    assert_eq!(
        latent,
        with_deep(
            &["NoSpacing", "Heading3", "IntenseQuote", "ListParagraph"],
            &[]
        ),
        "every other built-in is defined"
    );
    assert_eq!(
        gallery
            .iter()
            .filter(|e| e.is_default)
            .map(|e| e.id.as_str())
            .collect::<Vec<_>>(),
        ["Normal"]
    );
}

#[test]
fn built_in_names_show_in_words_spelling_others_as_written() {
    let gallery = word_doc().style_gallery();
    let name = |id: &str| {
        gallery
            .iter()
            .find(|e| e.id == id)
            .map(|e| e.name.clone())
            .unwrap()
    };
    assert_eq!(name("Heading1"), "Heading 1");
    assert_eq!(name("Header"), "Header");
    assert_eq!(name("MyStyle"), "My Style");
    assert_eq!(name("ListBullet"), "List Bullet");
    assert_eq!(style_display_name("Caption1", "caption"), "Caption");
    assert_eq!(style_display_name("TOC2", "toc 2"), "TOC 2");
    assert_eq!(
        style_display_name("CommentText", "annotation text"),
        "Comment Text"
    );
    assert_eq!(style_display_name("Unnamed", ""), "Unnamed");
    assert_eq!(style_display_name("x", "Überschrift 1"), "Überschrift 1");
}

#[test]
fn a_style_without_priority_takes_its_built_in_names_priority() {
    /* `Quote` with no `w:uiPriority` sorts at Word's 29, before a custom
    quick style at 20 only by priority: 20 < 29. A `heading 1` style with
    none sorts at 9. */
    let mut d = DocumentTree::from_text("x");
    insert(&mut d, style("Quote", "Quote", quick(None)));
    insert(&mut d, style("Custom", "Custom", quick(Some(20))));
    insert(&mut d, style("H1", "heading 1", quick(None)));
    let gallery = d.style_gallery();
    let defined: Vec<&str> = gallery
        .iter()
        .filter(|e| !e.latent)
        .map(|e| e.id.as_str())
        .collect();
    assert_eq!(defined, ["H1", "Custom", "Quote"]);
}

#[test]
fn a_document_marking_no_quick_style_gets_words_usual_gallery() {
    /* LibreOffice writes no `w:qFormat`: the built-in names are quick. */
    let mut d = DocumentTree::from_text("x");
    let mut normal = style("Standard", "Normal", StyleGallery::default());
    normal.is_default = true;
    insert(&mut d, normal);
    insert(
        &mut d,
        style("Heading1", "heading 1", StyleGallery::default()),
    );
    insert(
        &mut d,
        style("TextBody", "Text Body", StyleGallery::default()),
    );
    let gallery = d.style_gallery();
    let entry = |id: &str| gallery.iter().find(|e| e.id == id).unwrap();
    assert!(entry("Standard").quick && entry("Standard").is_default);
    assert!(entry("Heading1").quick);
    assert!(!entry("TextBody").quick, "a custom style goes under More");
    assert_eq!(gallery.last().map(|e| e.id.as_str()), Some("TextBody"));
}

#[test]
fn an_engine_authored_document_offers_the_latent_built_ins() {
    /* No style table at all (the seeded page): every built-in #785 can
    materialize is offered latent, Normal standing in as the default;
    Heading 4–9 under "More styles". */
    let gallery = DocumentTree::from_text("seed").style_gallery();
    assert_eq!(ids(&gallery), with_deep(&QUICK, &[]));
    assert!(gallery.iter().all(|e| e.latent));
    assert!(gallery[..10].iter().all(|e| e.quick));
    assert!(gallery[10..].iter().all(|e| !e.quick));
    assert_eq!(gallery[10].name, "Heading 4");
    assert!(gallery[0].is_default);
    assert_eq!(gallery[1].name, "No Spacing");
    assert_eq!(gallery[2].name, "Heading 1");
    /* #785 — a latent entry previews the definition applying it
    materializes: Heading 1 at 20 pt in the accent colour. */
    let h1 = gallery[2]
        .preview
        .as_ref()
        .expect("a latent built-in previews");
    assert_eq!(h1.font_size, Some(20.0));
    assert_eq!(h1.color, Some([0x0F, 0x47, 0x61, 0xFF]));
}

#[test]
fn a_materialized_built_in_stays_in_the_quick_section() {
    /* A Word document (its styles say qFormat) without `Heading2`:
    applying it materializes Word's definition (#785), which carries Word's
    gallery metadata, so the entry stays quick (and is no longer latent)
    instead of dropping under More. */
    let mut d = DocumentTree::from_text("x");
    let mut normal = style("Normal", "Normal", quick(None));
    normal.is_default = true;
    insert(&mut d, normal);
    insert(&mut d, style("Heading1", "heading 1", quick(Some(9))));
    let (d, id) = d.with_style_for("Heading2");
    assert_eq!(id, "Heading2");
    assert_eq!(
        d.styles["Heading2"].gallery,
        StyleGallery {
            ui_priority: Some(9),
            q_format: true,
            unhide_when_used: true,
            ..Default::default()
        }
    );
    let gallery = d.style_gallery();
    let h2 = gallery.iter().find(|e| e.id == "Heading2").unwrap();
    assert!(h2.quick && !h2.latent);
    assert_eq!(ids(&gallery), with_deep(&QUICK, &[]));
}

#[test]
fn a_heading_level_joins_the_quick_styles_once_the_level_above_is_used() {
    /* Word's unhide-when-used chain: Heading 4 is listed under More until
    a paragraph is in Heading 3 — here a localized `heading 3`
    (`berschrift3`) — then it joins the Quick Styles; Heading 5 stays. */
    let mut d = DocumentTree::from_text("x");
    insert(&mut d, style("berschrift3", "heading 3", quick(Some(9))));
    let quick_of = |d: &DocumentTree, id: &str| {
        d.style_gallery()
            .iter()
            .find(|e| e.id == id)
            .map(|e| e.quick)
            .unwrap()
    };
    assert!(!quick_of(&d, "Heading4"));
    let p0 = LogicalPos::at_top_paragraph(&d, 0, 0).unwrap();
    let d = d.set_paragraph_style(p0.clone(), p0, Some("berschrift3".into()));
    assert!(quick_of(&d, "Heading4"), "Heading 3 is in use");
    assert!(!quick_of(&d, "Heading5"), "Heading 4 is not");
    assert!(
        !d.style_gallery().iter().any(|e| e.id == "Heading3"),
        "the localized heading 3 stands for the built-in"
    );
}

#[test]
fn a_built_in_the_document_defines_under_a_localized_id_is_not_offered_twice() {
    /* Word stores `heading 1` under a localized id: that style is listed,
    the latent `Heading1` is not; `Heading2` (undefined) still is. */
    let mut d = DocumentTree::from_text("x");
    let mut normal = style("a", "Normal", quick(None));
    normal.is_default = true;
    insert(&mut d, normal);
    insert(&mut d, style("berschrift1", "heading 1", quick(Some(9))));
    let gallery = d.style_gallery();
    let listed = ids(&gallery);
    assert!(listed.contains(&"berschrift1"));
    assert!(!listed.contains(&"Heading1"));
    assert!(!listed.contains(&"Normal"), "the default answers to Normal");
    assert!(listed.contains(&"Heading2"));
    assert_eq!(listed[0], "a");
    assert!(gallery[0].is_default && !gallery[0].latent);
    let latent_normal = gallery.iter().any(|e| e.latent && e.is_default);
    assert!(!latent_normal, "a defined default is the only default");
}

/// Issue #844 — a row says which built-in a command names it by, and that is
/// the style the command finds.
#[test]
fn a_row_says_which_built_in_it_is() {
    let mut d = DocumentTree::from_text("x");
    let mut normal = style("a", "Standard", quick(None));
    normal.is_default = true;
    insert(&mut d, normal);
    insert(&mut d, style("berschrift1", "heading 1", quick(Some(9))));
    insert(&mut d, style("b2", "Heading 2", quick(None)));
    insert(&mut d, style("a2", "heading 2", quick(None)));
    insert(&mut d, style("Kapitel", "Kapitel", quick(None)));
    let gallery = d.style_gallery();
    let builtin = |id: &str| {
        let row = gallery.iter().find(|e| e.id == id).expect(id);
        row.builtin_id
    };
    assert_eq!(builtin("a"), Some("Normal"));
    assert_eq!(builtin("berschrift1"), Some("Heading1"));
    assert_eq!((builtin("a2"), builtin("b2")), (Some("Heading2"), None));
    assert_eq!(builtin("Heading3"), Some("Heading3"), "not there yet");
    assert_eq!(builtin("Kapitel"), None);
    for row in gallery.iter().filter(|e| !e.latent) {
        if let Some(id) = row.builtin_id {
            assert_eq!(d.with_style_for(id).1, row.id);
        }
    }
}

#[test]
fn the_preview_is_the_styles_resolved_text_formatting() {
    /* docDefaults 11 pt → Normal 12 pt → Quote italic + its own colour. */
    let mut d = DocumentTree::from_text("x");
    d.style_run_defaults.font_size = Some(11.0);
    let mut normal = style("Normal", "Normal", quick(None));
    normal.is_default = true;
    normal.run.font_size = Some(12.0);
    insert(&mut d, normal);
    let mut quote = style("Quote", "Quote", quick(Some(29)));
    quote.based_on = Some("Normal".into());
    quote.run.italic = Some(true);
    quote.run.color = Some([0x40, 0x40, 0x40, 0xFF]);
    insert(&mut d, quote);
    let gallery = d.style_gallery();
    let preview = gallery
        .iter()
        .find(|e| e.id == "Quote")
        .and_then(|e| e.preview.clone())
        .unwrap();
    assert_eq!(preview.font_size, Some(12.0));
    assert_eq!(preview.italic, Some(true));
    assert_eq!(preview.color, Some([0x40, 0x40, 0x40, 0xFF]));
}

#[test]
fn gallery_metadata_survives_a_snapshot_and_an_unset_one_is_not_encoded() {
    let d = word_doc();
    let bytes = crate::snapshot::encode(&d).expect("encode");
    let back: DocumentTree = crate::snapshot::decode(&bytes).expect("decode").payload;
    assert_eq!(back.styles["Secret"].gallery, d.styles["Secret"].gallery);
    assert_eq!(back.styles["Quote"].gallery.ui_priority, Some(29));
    /* An unset gallery is skipped: the style encodes as before #658. */
    let plain = ParagraphStyle {
        id: "P".into(),
        ..Default::default()
    };
    let encoded = rmp_serde::to_vec_named(&plain).expect("encode style");
    assert!(
        !encoded.windows(7).any(|w| w == b"gallery"),
        "no gallery key for an unset gallery"
    );
}

#[test]
fn a_default_style_under_another_name_stands_for_normal() {
    /* A default paragraph style called `Default Paragraph Style` (id
    `Standard`): no latent `Normal` is offered beside it. */
    let mut d = DocumentTree::from_text("x");
    let mut standard = style("Standard", "Default Paragraph Style", quick(Some(0)));
    standard.is_default = true;
    insert(&mut d, standard);
    let gallery = d.style_gallery();
    let mut standard_first = QUICK;
    standard_first[0] = "Standard";
    assert_eq!(ids(&gallery), with_deep(&standard_first, &[]));
    assert_eq!(gallery.iter().filter(|e| e.is_default).count(), 1);
}
