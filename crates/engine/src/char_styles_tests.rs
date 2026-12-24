//! Issue #801 — character styles ([`crate::char_styles`]): the fold and its
//! toggle rule, the built-in ones, linked halves, editing a definition.

use super::*;
use crate::char_styles::{
    DEFAULT_CHARACTER_STYLE, OFFERED_CHARACTER_STYLES, builtin_character_style,
    fold_character_style,
};

fn character(id: &str, based_on: Option<&str>, run: SpanStyle) -> CharacterStyle {
    CharacterStyle {
        id: id.into(),
        name: id.into(),
        based_on: based_on.map(Into::into),
        run,
        ..Default::default()
    }
}

fn bold() -> SpanStyle {
    SpanStyle {
        bold: Some(true),
        ..Default::default()
    }
    .with_cs_twins()
}

fn italic() -> SpanStyle {
    SpanStyle {
        italic: Some(true),
        ..Default::default()
    }
    .with_cs_twins()
}

fn named(id: &str) -> SpanStyle {
    SpanStyle {
        char_style: Some(id.into()),
        ..Default::default()
    }
}

/// `text` with the character styles `Strong` (bold) and `Emphasis` (italic,
/// based on a default style that formats nothing), a bold `Heading1` and an
/// italic `Quote`.
fn doc(text: &str) -> DocumentTree {
    let mut d = DocumentTree::from_text(text);
    for (id, run) in [("Heading1", bold()), ("Quote", italic())] {
        d.styles.insert(
            id.into(),
            ParagraphStyle {
                id: id.into(),
                name: id.into(),
                run,
                ..Default::default()
            },
        );
    }
    let mut default = character(DEFAULT_CHARACTER_STYLE, None, SpanStyle::default());
    default.is_default = true;
    for style in [
        default,
        character("Strong", Some(DEFAULT_CHARACTER_STYLE), bold()),
        character("Emphasis", Some(DEFAULT_CHARACTER_STYLE), italic()),
    ] {
        d.char_styles.insert(style.id.clone(), style);
    }
    d
}

fn pos(offset: u32) -> LogicalPos {
    LogicalPos::new(BlockPath::top(0), offset)
}

#[test]
fn a_run_takes_its_character_style_from_the_table() {
    let d = doc("text");
    let s = d.resolve_text_style(None, Some(&named("Emphasis")));
    assert_eq!((s.italic, s.italic_cs), (Some(true), Some(true)));
    assert_eq!(s.char_style.as_deref(), Some("Emphasis"), "the id stays");
    /* Direct formatting wins as written. */
    let upright = SpanStyle {
        italic: Some(false),
        ..named("Emphasis")
    };
    assert_eq!(
        d.resolve_text_style(None, Some(&upright)).italic,
        Some(false)
    );
    /* A style nobody defines gives nothing: an older snapshot's run, which
    still holds the style's properties, keeps its look. */
    let baked = SpanStyle {
        italic: Some(true),
        ..named("Gone")
    };
    assert_eq!(d.resolve_text_style(None, Some(&baked)), baked);
}

/// ECMA-376 §17.7.3: a character style TOGGLES what the paragraph style
/// turns on.
#[test]
fn a_toggle_property_toggles_the_paragraph_level() {
    let d = doc("text");
    let look = |style: &str, own: &SpanStyle| {
        let s = d.resolve_text_style(Some(style), Some(own));
        (s.bold == Some(true), s.italic == Some(true))
    };
    assert_eq!(look("Heading1", &named("Strong")), (false, false));
    assert_eq!(look("Heading1", &named("Emphasis")), (true, true));
    assert_eq!(look("Quote", &named("Emphasis")), (false, false));
    assert_eq!(look("Quote", &named("Strong")), (true, true));
    /* Direct formatting is absolute, never a toggle. */
    let direct = SpanStyle {
        bold: Some(true),
        ..named("Strong")
    };
    assert_eq!(look("Heading1", &direct), (true, false));

    /* The complex-script twins toggle on their own. */
    let s = d.resolve_text_style(Some("Heading1"), Some(&named("Strong")));
    assert_eq!(s.bold_cs, Some(false));

    /* An explicit OFF in the style leaves the paragraph's value. */
    let mut off = doc("text");
    off.char_styles.get_mut("Strong").unwrap().run.bold = Some(false);
    let s = off.resolve_text_style(Some("Heading1"), Some(&named("Strong")));
    assert_eq!(s.bold, Some(true));

    /* What the document defaults turn on stays on. */
    let mut defaults = doc("text");
    defaults.style_run_defaults = bold();
    let s = defaults.resolve_text_style(None, Some(&named("Strong")));
    assert_eq!(s.bold, Some(true));
}

#[test]
fn a_chain_folds_root_first_and_ends_at_a_cycle() {
    let sized = |pt: f32| SpanStyle {
        font_size: Some(pt),
        ..Default::default()
    };
    let mut styles = char_styles::CharacterStyles::new();
    let mut root = character("Root", None, sized(10.0).merged_with(bold()));
    for (id, parent, run) in [
        ("Mid", Some("Root"), sized(12.0)),
        ("Leaf", Some("Mid"), italic()),
    ] {
        styles.insert(id.into(), character(id, parent, run));
    }
    styles.insert("Root".into(), root.clone());
    let run = fold_character_style(&styles, "Leaf").expect("defined");
    assert_eq!(
        (run.font_size, run.bold, run.italic),
        (Some(12.0), Some(true), Some(true))
    );
    /* Root → Leaf → Mid → Root … ends where it started. */
    root.based_on = Some("Leaf".into());
    styles.insert("Root".into(), root);
    let run = fold_character_style(&styles, "Leaf").expect("defined");
    assert_eq!((run.font_size, run.bold), (Some(12.0), Some(true)));
    assert!(fold_character_style(&styles, "Nobody").is_none());
}

/// The formatting patch behind every way of applying one: the id goes on,
/// the direct formatting stays, an empty id takes it off.
#[test]
fn applying_and_clearing_keep_the_direct_formatting() {
    let red = SpanStyle {
        color: Some([255, 0, 0, 255]),
        ..Default::default()
    };
    let d = doc("some text").apply_style(pos(0), pos(4), red.clone());
    let on = d.apply_style(pos(0), pos(4), SpanStyle::char_style_patch(Some("Strong")));
    let run = on.nth_paragraph(0).unwrap().style_at(0);
    assert_eq!(
        run,
        SpanStyle {
            char_style: Some("Strong".into()),
            ..red.clone()
        }
    );
    let off = on.apply_style(pos(0), pos(4), SpanStyle::char_style_patch(None));
    assert_eq!(off.nth_paragraph(0).unwrap().style_at(0), red);
    /* Taking a style off plain text leaves plain text. */
    let plain = d.apply_style(pos(5), pos(9), SpanStyle::char_style_patch(None));
    assert_eq!(
        plain.nth_paragraph(0).unwrap().spans,
        d.nth_paragraph(0).unwrap().spans
    );
}

#[test]
fn a_built_in_style_is_materialized_on_first_use() {
    let bare = DocumentTree::from_text("text");
    for id in OFFERED_CHARACTER_STYLES {
        let def = builtin_character_style(id, "D").expect(id);
        assert!(def.gallery.q_format, "{id} is a quick style in Word");
        assert_eq!(def.based_on.as_deref(), Some("D"));
        assert_ne!(def.run, SpanStyle::default());
    }
    let (once, id) = bare.with_char_style_for("Emphasis");
    assert_eq!(id, "Emphasis");
    assert!(once.styles_dirty);
    let mut ids: Vec<&str> = once.char_styles.keys().map(String::as_str).collect();
    ids.sort_unstable();
    assert_eq!(ids, [DEFAULT_CHARACTER_STYLE, "Emphasis"]);
    assert!(once.char_styles[DEFAULT_CHARACTER_STYLE].is_default);
    assert_eq!(once.default_char_style, None, "it formats nothing");
    let (twice, _) = once.with_char_style_for("Emphasis");
    assert_eq!(twice.char_styles, once.char_styles);

    /* Word stores the English name under a localized id. */
    let mut german = DocumentTree::from_text("text");
    let mut style = character("Hervorhebung", None, italic());
    style.name = "Emphasis".into();
    german.char_styles.insert("Hervorhebung".into(), style);
    let (same, id) = german.with_char_style_for("Emphasis");
    assert_eq!(id, "Hervorhebung");
    assert!(!same.styles_dirty);

    /* `w:styleId` is one namespace: a paragraph style of that id stays. */
    let mut taken = DocumentTree::from_text("text");
    taken.styles.insert(
        "Strong".into(),
        ParagraphStyle {
            id: "Strong".into(),
            name: "My strong paragraph".into(),
            ..Default::default()
        },
    );
    let (out, id) = taken.with_char_style_for("Strong");
    assert_eq!(id, "Strong1");
    assert_eq!(out.char_styles["Strong1"].name, "Strong");

    /* An id nothing knows stays unknown. */
    let (out, id) = bare.with_char_style_for("Whatever");
    assert_eq!(id, "Whatever");
    assert!(out.char_styles.is_empty() && !out.styles_dirty);
}

/// `Heading 1` and `Heading 1 Char` are two halves of one style.
#[test]
fn a_linked_style_has_a_character_half() {
    let bare = DocumentTree::from_text("text");
    let (d, half) = bare.with_character_half("Heading1").expect("linked");
    assert_eq!(half, "Heading1Char");
    assert_eq!(d.styles["Heading1"].link.as_deref(), Some("Heading1Char"));
    let style = &d.char_styles["Heading1Char"];
    assert_eq!(style.name, "Heading 1 Char");
    assert_eq!(style.link.as_deref(), Some("Heading1"));
    assert_eq!(style.run, d.styles["Heading1"].run);
    /* A paragraph style without a half formats whole paragraphs. */
    assert!(bare.with_character_half("Normal").is_none());
    assert!(doc("text").with_character_half("Heading1").is_none());

    /* Editing one half edits the other's run formatting. */
    let size = SpanStyle {
        font_size: Some(30.0),
        ..Default::default()
    };
    let edited = d
        .try_modify_style("Heading1", None, Some(size.clone()), None, None)
        .expect("changed");
    assert_eq!(edited.char_styles["Heading1Char"].run.font_size, Some(30.0));
    let edited = d
        .try_modify_char_style("Heading1Char", Some(size), None, None)
        .expect("changed");
    assert_eq!(edited.styles["Heading1"].run.font_size, Some(30.0));
}

/// The runs hold nothing of their style: a changed definition shows at once.
#[test]
fn editing_a_definition_restyles_its_runs() {
    let d = doc("some text").apply_style(
        pos(0),
        pos(4),
        SpanStyle::char_style_patch(Some("Emphasis")),
    );
    let red = SpanStyle {
        color: Some([255, 0, 0, 255]),
        ..Default::default()
    };
    let edited = d
        .try_modify_char_style("Emphasis", Some(red.clone()), None, None)
        .expect("changed");
    assert!(edited.styles_dirty);
    let p = edited.nth_paragraph(0).unwrap();
    let look = edited.resolve_text_style(None, Some(&p.style_at(0)));
    assert_eq!((look.italic, look.color), (Some(true), red.color));
    assert_eq!(p.style_at(0), named("Emphasis"));
    /* The same edit again changes nothing; an unknown id neither. */
    assert!(
        edited
            .try_modify_char_style("Emphasis", Some(red.clone()), None, None)
            .is_none()
    );
    assert!(
        d.try_modify_char_style("Nobody", Some(red.clone()), None, None)
            .is_none()
    );

    /* The default character style is folded apart: it follows its edit. */
    let edited = d
        .try_modify_char_style(DEFAULT_CHARACTER_STYLE, Some(red.clone()), None, None)
        .expect("changed");
    assert_eq!(edited.default_char_style, Some(red.clone()));
    assert_eq!(edited.resolve_text_style(None, None).color, red.color);
}

/// Encoded only when there are any, sorted (equal states are equal bytes).
#[test]
fn character_styles_ride_snapshots_only_when_there_are_any() {
    let has_key = |bytes: &[u8], key: &[u8]| bytes.windows(key.len()).any(|w| w == key);
    let bytes = rmp_serde::to_vec_named(&DocumentTree::from_text("x")).expect("encode");
    assert!(!has_key(&bytes, b"char_styles"));
    let d = doc("x");
    let bytes = rmp_serde::to_vec_named(&d).expect("encode");
    let back: DocumentTree = rmp_serde::from_slice(&bytes).expect("decode");
    assert_eq!(back.char_styles, d.char_styles);
    assert_eq!(rmp_serde::to_vec_named(&back).expect("encode"), bytes);
    let one = rmp_serde::to_vec_named(&d.char_styles["Strong"]).expect("encode");
    assert!(!has_key(&one, b"link"), "unset optional fields stay out");
}

/// The menu's second list: Word's character styles, in Word's order and
/// spelling, offered by a document that defines none.
#[test]
fn the_gallery_offers_words_character_styles() {
    let mut d = DocumentTree::from_text("text");
    d.style_run_defaults.font_size = Some(11.0);
    let rows = d.character_gallery();
    let names: Vec<&str> = rows.iter().map(|r| r.name.as_str()).collect();
    assert_eq!(
        names,
        [
            "Default Paragraph Font",
            "Subtle Emphasis",
            "Emphasis",
            "Intense Emphasis",
            "Strong",
            "Subtle Reference",
            "Intense Reference",
            "Book Title",
        ]
    );
    assert!(rows.iter().all(|r| r.latent));
    assert!(rows[0].is_default && !rows[0].quick);
    assert!(rows[1..].iter().all(|r| r.quick && !r.is_default));
    let look = |i: usize| rows[i].preview.clone().expect("a preview");
    let plain = look(0);
    assert_eq!(
        (plain.font_size, plain.bold, plain.italic),
        (Some(11.0), None, None)
    );
    assert_eq!(
        (look(2).italic, look(2).font_size),
        (Some(true), Some(11.0))
    );
    assert_eq!((look(4).bold, look(4).italic), (Some(true), None));
    assert_eq!(look(5).small_caps, Some(true));
}

#[test]
fn the_gallery_lists_a_documents_own_character_styles() {
    let mut d = doc("some text");
    let quick = StyleGallery {
        q_format: true,
        ..Default::default()
    };
    d.char_styles.get_mut("Strong").unwrap().gallery = quick;
    let unused = StyleGallery {
        semi_hidden: true,
        unhide_when_used: true,
        ..Default::default()
    };
    let hidden = StyleGallery {
        hidden: true,
        ..Default::default()
    };
    for (id, name, gallery) in [
        ("Code", "Code", StyleGallery::default()),
        ("Betont", "Subtle Emphasis", quick),
        ("FootnoteReference", "footnote reference", unused),
        ("Secret", "Secret", hidden),
    ] {
        let style = CharacterStyle {
            name: name.into(),
            gallery,
            ..character(id, None, bold())
        };
        d.char_styles.insert(id.into(), style);
    }
    d.add_character_half("Heading1");
    let listed = |d: &DocumentTree| -> Vec<(String, bool, bool)> {
        d.character_gallery()
            .into_iter()
            .map(|r| (r.id, r.quick, r.latent))
            .collect()
    };
    let row = |id: &str, quick: bool, latent: bool| (id.to_owned(), quick, latent);
    let mut expected = vec![
        row(DEFAULT_CHARACTER_STYLE, false, false),
        /* Word's name under the document's id: offered once. */
        row("Betont", true, false),
        row("IntenseEmphasis", true, true),
        row("Strong", true, false),
        row("SubtleReference", true, true),
        row("IntenseReference", true, true),
        row("BookTitle", true, true),
        /* The document says which of its styles are quick ones. */
        row("Emphasis", false, false),
        row("Code", false, false),
    ];
    assert_eq!(listed(&d), expected);

    /* Text in a semi-hidden style brings the style up. */
    let used = d.apply_style(
        pos(0),
        pos(4),
        SpanStyle::char_style_patch(Some("FootnoteReference")),
    );
    expected.push(row("FootnoteReference", false, false));
    assert_eq!(listed(&used), expected);
    let name = used.character_gallery().pop().unwrap().name;
    assert_eq!(name, "Footnote Reference");

    /* The half of a linked style is listed as that style. */
    let paragraphs = d.style_gallery();
    let of = |id: &str| paragraphs.iter().find(|r| r.id == id).unwrap();
    let half = of("Heading1").character_half.as_deref();
    assert_eq!(half, Some("Heading1Char"));
    assert_eq!(of("Quote").character_half, None);
}

/// `d`'s first paragraph copied and pasted into `target`: what arrives, and
/// the styles the target takes on for it.
fn pasted(d: &DocumentTree, target: &DocumentTree) -> (Paragraph, Option<DocumentTree>) {
    let html = crate::html::to_clipboard_html(&[d.blocks[0].clone()], d).html;
    let mut into = crate::html::HtmlTarget::new(target);
    let blocks = crate::html::from_html_blocks_into(&html, &mut into);
    let p = blocks[0].as_paragraph().expect("a paragraph").clone();
    (p, into.finish().styled)
}

/// `d` with its first paragraph's text in `runs`, two characters each.
fn in_pairs(mut d: DocumentTree, runs: &[SpanStyle]) -> DocumentTree {
    let Some(Block::Paragraph(p)) = d.blocks.get_mut(0) else {
        panic!("a paragraph");
    };
    p.spans = (0u32..)
        .step_by(2)
        .zip(runs)
        .map(|(start, style)| StyleRun {
            start,
            end: start + 2,
            style: style.clone(),
        })
        .collect();
    d
}

/// The clipboard names the style of copied text and says which formatting is
/// the text's own: a target that knows the style, and every target for a Word
/// built-in, takes just that.
#[test]
fn a_copy_is_in_its_character_style_where_the_target_knows_it() {
    let own = [
        SpanStyle {
            color: Some([0xC0, 0, 0, 0xFF]),
            bold: Some(false),
            ..named("Strong")
        }
        .with_cs_twins(),
        named("Emphasis"),
        bold(),
    ];
    let d = in_pairs(doc("abcdef"), &own);
    let runs = |p: &Paragraph| [0, 2, 4].map(|at| p.style_at(at));

    let (p, styled) = pasted(&d, &d);
    assert_eq!(runs(&p), own);
    assert!(styled.is_none(), "it has both styles");

    let (p, styled) = pasted(&d, &DocumentTree::from_text(""));
    assert_eq!(runs(&p), own);
    let styled = styled.expect("it takes both on");
    assert!(styled.styles_dirty);
    for id in ["Strong", "Emphasis"] {
        assert_eq!(
            styled.char_styles.get(id),
            builtin_character_style(id, DEFAULT_CHARACTER_STYLE).as_ref()
        );
    }

    /* A Word in another language has the style under an id of its own. */
    let mut german = DocumentTree::from_text("");
    let mut emphasis = character("Hervorhebung", None, italic());
    emphasis.name = "Emphasis".into();
    german.char_styles.insert(emphasis.id.clone(), emphasis);
    let (p, _) = pasted(&d, &german);
    assert_eq!(p.style_at(2), named("Hervorhebung"));
}

#[test]
fn a_copy_keeps_the_look_of_a_character_style_the_target_does_not_know() {
    let mut d = doc("abcd");
    let red = SpanStyle {
        color: Some([0xC0, 0, 0, 0xFF]),
        ..bold()
    };
    let code = character("Code", None, red.clone());
    d.char_styles.insert(code.id.clone(), code);
    let d = in_pairs(
        d,
        &[
            named("Code"),
            SpanStyle {
                underline: Some(UnderlineStyle::Single),
                ..named("Code")
            },
        ],
    );
    let (p, styled) = pasted(&d, &DocumentTree::from_text(""));
    assert_eq!(p.style_at(0), red);
    assert_eq!(p.style_at(2).underline, Some(UnderlineStyle::Single));
    assert_eq!(p.style_at(2).char_style, None);
    assert!(styled.is_none());
}

/// Text in the character half of a linked style is in that paragraph style:
/// another one applied to it takes its place, with the paragraph around it. A
/// character style of its own stays, and so does a half the selection does not
/// reach (a caret reaches no text).
#[test]
fn a_paragraph_style_replaces_the_half_of_another() {
    let (doc, half) = DocumentTree::from_text("one two three four")
        .with_character_half("Heading1")
        .expect("a heading has a half");
    let (doc, emphasis) = doc.with_char_style_for("Emphasis");
    let named = |d: &DocumentTree, lo: u32, hi: u32, id: &str| {
        d.apply_style(pos(lo), pos(hi), SpanStyle::char_style_patch(Some(id)))
    };
    let doc = named(&doc, 4, 7, &half);
    let doc = named(&doc, 8, 13, &emphasis);
    let doc = named(&doc, 14, 18, &half);
    let styles = |d: &DocumentTree| -> Vec<Option<String>> {
        let p = d.nth_paragraph(0).expect("a paragraph");
        [5, 9, 15].map(|i| p.style_at(i).char_style).into()
    };
    let (h, e) = (Some(half), Some(emphasis));
    assert_eq!(styles(&doc), [h.clone(), e.clone(), h.clone()]);
    for (lo, hi, style, expected) in [
        (4, 7, "Normal", [None, e.clone(), h.clone()]),
        (0, 18, "Heading2", [None, e.clone(), None]),
        (0, 18, "Heading1", [None, e.clone(), None]),
        (5, 5, "Normal", [h.clone(), e.clone(), h.clone()]),
    ] {
        let styled = doc.set_paragraph_style(pos(lo), pos(hi), Some(style.into()));
        assert_eq!(styles(&styled), expected, "{style} on {lo}..{hi}");
        let p = styled.nth_paragraph(0).expect("a paragraph");
        let named = Some(style).filter(|style| *style != "Normal");
        assert_eq!(p.style_id.as_deref(), named);
    }

    /* Over two paragraphs: of each, what the range covers. */
    let at = |block: u32, offset: u32| LogicalPos::new(BlockPath::top(block), offset);
    let (doc, half) = DocumentTree::from_paragraphs(["one two", "three four"].map(String::from))
        .with_character_half("Heading1")
        .expect("a heading has a half");
    let heading = SpanStyle::char_style_patch(Some(&half));
    let doc = doc
        .apply_style(at(0, 0), at(0, 7), heading.clone())
        .apply_style(at(1, 0), at(1, 10), heading);
    let styled = doc.set_paragraph_style(at(0, 4), at(1, 5), Some("Normal".into()));
    let style = |i: u32, offset: u32| {
        let p = styled.nth_paragraph(i).expect("a paragraph");
        p.style_at(offset).char_style
    };
    assert_eq!(
        [style(0, 1), style(0, 5), style(1, 1), style(1, 7)],
        [h.clone(), None, None, h]
    );
}
