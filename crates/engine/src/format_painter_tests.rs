//! Issue #847 — the Format Painter: what is copied, and that the target
//! ends up looking like the source whatever style either is in.

use super::*;

fn pos(block: u32, offset: u32) -> LogicalPos {
    LogicalPos::new(BlockPath::top(block), offset)
}

fn target(block: u32, lo: u32, hi: u32, mark: bool) -> RangeTarget {
    RangeTarget {
        path: BlockPath::top(block),
        lo,
        hi,
        mark,
    }
}

/// What layout falls back to (the shell's text size and font).
fn defaults() -> SpanStyle {
    SpanStyle {
        font_size: Some(24.0),
        font_size_cs: Some(24.0),
        font_family: Some(FontFamily::LiberationSans),
        font_family_cs: Some(FontFamily::LiberationSans),
        ..Default::default()
    }
}

fn bag(fragments: &[&[u8]]) -> Option<Box<GrabBag>> {
    Some(Box::new(GrabBag {
        fragments: fragments.iter().map(|f| f.to_vec()).collect(),
    }))
}

/// `Normal` (default) and `Heading1` (20 pt bold blue Cairo, centred, kept
/// with the next, right after 240) over `texts`.
fn doc(texts: &[&str]) -> DocumentTree {
    let mut d = DocumentTree::from_paragraphs(texts.iter().map(|t| t.to_string()));
    d.styles.insert(
        "Normal".into(),
        ParagraphStyle {
            id: "Normal".into(),
            name: "Normal".into(),
            is_default: true,
            ..Default::default()
        },
    );
    d.styles.insert(
        "Heading1".into(),
        ParagraphStyle {
            id: "Heading1".into(),
            name: "heading 1".into(),
            based_on: Some("Normal".into()),
            para: ParaProperties {
                alignment: Some(Alignment::Center),
                keep_next: Some(true),
                ..Default::default()
            },
            run: SpanStyle {
                font_size: Some(20.0),
                font_size_cs: Some(20.0),
                bold: Some(true),
                bold_cs: Some(true),
                color: Some([0, 0, 255, 255]),
                font_family: FontFamily::from_id("cairo"),
                ..Default::default()
            },
            ..Default::default()
        },
    );
    d
}

fn edit(d: &DocumentTree, at: usize, f: impl FnOnce(&mut Paragraph)) -> DocumentTree {
    let mut blocks = d.blocks.clone();
    if let Some(Block::Paragraph(p)) = blocks.get_mut(at) {
        f(p);
        d.style_cascade().recompute(p, &d.style_defaults);
    }
    d.with_blocks(blocks)
}

fn heading(d: &DocumentTree, at: usize) -> DocumentTree {
    edit(d, at, |p| p.style_id = Some("Heading1".into()))
}

fn para(d: &DocumentTree, at: u32) -> &Paragraph {
    d.paragraph_at_path(&BlockPath::top(at)).expect("paragraph")
}

fn copy(d: &DocumentTree, from: RangeTarget) -> CopiedFormat {
    d.copy_formatting(&[from], &defaults()).expect("copied")
}

fn paint(d: &DocumentTree, copied: &CopiedFormat, to: RangeTarget) -> DocumentTree {
    d.try_paste_formatting(&[to], copied, &defaults(), None)
        .expect("painted")
}

/// How the text at `offset` of paragraph `block` looks, the unset
/// properties read as layout reads them.
fn look(d: &DocumentTree, block: u32, offset: u32) -> SpanStyle {
    let p = para(d, block);
    let own = p.style_at(offset);
    let mut s = defaults().merged_with(d.resolve_text_style(p.style_id.as_deref(), Some(&own)));
    for flag in [
        &mut s.bold,
        &mut s.bold_cs,
        &mut s.italic,
        &mut s.italic_cs,
        &mut s.strike,
        &mut s.caps,
        &mut s.small_caps,
    ] {
        flag.get_or_insert(false);
    }
    s.underline.get_or_insert(UnderlineStyle::None);
    s.vert_align.get_or_insert(VertAlign::Baseline);
    s.color.get_or_insert(crate::text_ground::AUTOMATIC);
    SpanStyle {
        char_style: None,
        lang: None,
        ..s
    }
}

/// Every source painted onto every target: the target looks like the
/// source, in its own paragraph's style, and a second pass changes nothing.
#[test]
fn a_painted_word_looks_like_its_source() {
    let looks = [
        SpanStyle::default(),
        SpanStyle {
            bold: Some(true),
            bold_cs: Some(true),
            ..Default::default()
        },
        SpanStyle {
            bold: Some(false),
            bold_cs: Some(false),
            font_size: Some(9.0),
            font_size_cs: Some(11.0),
            color: Some([200, 0, 0, 255]),
            underline: Some(UnderlineStyle::Double),
            ..Default::default()
        },
        SpanStyle {
            italic: Some(true),
            strike: Some(true),
            small_caps: Some(true),
            vert_align: Some(VertAlign::Superscript),
            bg_color: Some([255, 255, 0, 255]),
            font_family: FontFamily::from_id("amiri"),
            font_family_cs: FontFamily::from_id("noto-naskh"),
            ..Default::default()
        },
        SpanStyle {
            char_style: Some("Emphasis".into()),
            italic: Some(true),
            bold: Some(true),
            ..Default::default()
        },
    ];
    for source in &looks {
        for target_look in &looks {
            for (source_heading, target_heading) in
                [(false, false), (true, false), (false, true), (true, true)]
            {
                let mut d = doc(&["source", "a target here"]);
                if source_heading {
                    d = heading(&d, 0);
                }
                if target_heading {
                    d = heading(&d, 1);
                }
                d = edit(&d, 0, |p| *p = p.set_style(0, 6, source.clone()));
                d = edit(&d, 1, |p| *p = p.set_style(0, 13, target_look.clone()));
                let copied = copy(&d, target(0, 0, 3, false));
                assert!(!copied.has_paragraph());
                let word = target(1, 2, 8, false);
                let painted = d
                    .try_paste_formatting(std::slice::from_ref(&word), &copied, &defaults(), None)
                    .unwrap_or_else(|| d.clone());
                let case = format!("{source:?} onto {target_look:?}");
                assert_eq!(look(&painted, 1, 2), look(&d, 0, 0), "{case}");
                assert_eq!(
                    para(&painted, 1).style_at(2).char_style,
                    source.char_style,
                    "{case}"
                );
                /* The rest of the target is as it was. */
                assert_eq!(para(&painted, 1).style_at(0), *target_look, "{case}");
                assert_eq!(para(&painted, 1).style_at(8), *target_look, "{case}");
                assert_eq!(para(&painted, 1).style_id, para(&d, 1).style_id);
                assert!(
                    painted
                        .try_paste_formatting(&[word], &copied, &defaults(), None)
                        .is_none(),
                    "painting again changes nothing: {case}"
                );
            }
        }
    }
}

/// Issue #801 — a character style is carried by NAME: the painted text names
/// it, has as direct formatting only what the style does not give, and follows
/// a later change of the style.
#[test]
fn a_character_style_is_painted_by_name() {
    let red = Some([192, 0, 0, 255]);
    let (mut d, id) =
        doc(&["source", "a target here", "a target here"]).with_char_style_for("Strong");
    d = heading(&d, 2);
    d = edit(&d, 0, |p| {
        *p = p.set_style(
            0,
            6,
            SpanStyle {
                char_style: Some(id.clone()),
                color: red,
                ..Default::default()
            },
        );
    });
    let copied = copy(&d, target(0, 0, 3, false));
    let body = paint(&d, &copied, target(1, 2, 8, false));
    assert_eq!(para(&body, 1).style_at(2), para(&d, 0).style_at(0));
    /* `Strong` toggles the heading's bold off; the source is bold. */
    let on_heading = paint(&d, &copied, target(2, 2, 8, false));
    let own = para(&on_heading, 2).style_at(2);
    assert_eq!(
        (own.char_style.as_deref(), own.bold),
        (Some("Strong"), Some(true))
    );
    assert_eq!(look(&on_heading, 2, 2), look(&d, 0, 0));
    /* Plain text painted over it takes the style away again. */
    let plain = copy(&body, target(1, 0, 1, false));
    let back = paint(&body, &plain, target(1, 2, 8, false));
    assert_eq!(para(&back, 1).style_at(2), SpanStyle::default());
    let mut restyled = body.clone();
    restyled
        .char_styles
        .get_mut(&id)
        .expect("Strong")
        .run
        .italic = Some(true);
    assert_eq!(look(&restyled, 1, 2).italic, Some(true));
}

/// A copied character style the document does not define any more (the edit
/// that brought it was undone) is defined again when it is Word's; a name that
/// stands for nothing is not written.
#[test]
fn a_painted_character_style_is_defined() {
    let empty = doc(&["source", "a target here"]);
    let (with, id) = empty.with_char_style_for("Strong");
    let with = edit(&with, 0, |p| {
        *p = p.set_style(0, 6, SpanStyle::char_style_patch(Some(&id)));
    });
    let copied = copy(&with, target(0, 0, 3, false));
    assert!(empty.char_styles.is_empty());
    let painted = paint(&empty, &copied, target(1, 2, 8, false));
    assert_eq!(
        para(&painted, 1).style_at(2),
        SpanStyle::char_style_patch(Some("Strong"))
    );
    assert_eq!(
        painted.char_styles["Strong"].run,
        with.char_styles["Strong"].run
    );
    assert!(painted.styles_dirty);

    let unknown = edit(&empty, 0, |p| {
        let mut own = SpanStyle::char_style_patch(Some("Nowhere"));
        own.italic = Some(true);
        *p = p.set_style(0, 6, own);
    });
    let copied = copy(&unknown, target(0, 0, 3, false));
    let painted = paint(&unknown, &copied, target(1, 2, 8, false));
    assert_eq!(
        para(&painted, 1).style_at(2),
        SpanStyle {
            italic: Some(true),
            ..Default::default()
        }
    );
}

/// The least direct formatting: what the style already gives is not
/// spelled again.
#[test]
fn painting_writes_no_redundant_formatting() {
    let d = edit(&doc(&["plain", "bold"]), 1, |p| {
        *p = p.set_style(
            0,
            4,
            SpanStyle {
                bold: Some(true),
                ..Default::default()
            },
        );
    });
    let painted = paint(
        &d,
        &copy(&d, target(0, 0, 5, false)),
        target(1, 0, 4, false),
    );
    assert!(para(&painted, 1).spans.is_empty());
    /* A heading's look over body text: exactly the heading's properties. */
    let d = heading(&doc(&["Title", "body"]), 0);
    let painted = paint(
        &d,
        &copy(&d, target(0, 1, 3, false)),
        target(1, 0, 4, false),
    );
    assert_eq!(
        para(&painted, 1).style_at(0),
        d.styles["Heading1"].run,
        "the look, as direct formatting"
    );
    assert_eq!(para(&painted, 1).props.alignment, None, "characters only");
    /* And body text over a heading's word: the style's own, switched off. */
    let painted = paint(
        &d,
        &copy(&d, target(1, 0, 2, false)),
        target(0, 0, 5, false),
    );
    let s = para(&painted, 0).style_at(0);
    assert_eq!((s.bold, s.font_size), (Some(false), Some(24.0)));
    assert_eq!(s.color, Some(crate::text_ground::AUTOMATIC));
}

/// The first character's formatting is what is copied, never an object's.
#[test]
fn the_first_character_is_the_source() {
    let text = "\u{fffc}ab";
    let d = edit(&doc(&[text, "x"]), 0, |p| {
        *p = p.set_style(
            0,
            3,
            SpanStyle {
                vert_align: Some(VertAlign::Superscript),
                ..Default::default()
            },
        );
        *p = p.set_style(
            3,
            4,
            SpanStyle {
                italic: Some(true),
                ..Default::default()
            },
        );
        p.inline_objects = vec![InlineObject {
            at: 0,
            kind: InlineKind::FootnoteRef {
                id: 1,
                custom_mark_follows: false,
            },
            anchor: None,
            source_xml: None,
            drawing: None,
            look: None,
        }];
    });
    let copied = copy(&d, target(0, 0, 5, false));
    let painted = paint(&d, &copied, target(1, 0, 1, false));
    assert_eq!(
        para(&painted, 1).style_at(0),
        SpanStyle {
            italic: Some(true),
            ..Default::default()
        }
    );
    /* Painting over the note number leaves it superscript. */
    let bold = edit(&d, 1, |p| {
        *p = p.set_style(
            0,
            1,
            SpanStyle {
                bold: Some(true),
                ..Default::default()
            },
        );
    });
    let painted = paint(
        &bold,
        &copy(&bold, target(1, 0, 1, false)),
        target(0, 0, 5, true),
    );
    let p = para(&painted, 0);
    assert_eq!(p.style_at(0).vert_align, Some(VertAlign::Superscript));
    assert_eq!(p.style_at(0).bold, None);
    assert_eq!(p.style_at(3).bold, Some(true));
}

#[test]
fn language_and_script_stay_and_the_unmodeled_look_is_carried() {
    let d = edit(&doc(&["wide", "text"]), 0, |p| {
        *p = p.set_style(
            0,
            4,
            SpanStyle {
                lang: Some(Box::new(Lang {
                    val: Some("fr-FR".into()),
                    ..Default::default()
                })),
                grab_bag: bag(&[
                    b"<w:spacing w:val=\"40\"/>",
                    b"<w:lang w:val=\"fr-FR\"/>",
                    b"<w:rPrChange w:id=\"1\"/>",
                ]),
                ..Default::default()
            },
        );
    });
    let d = edit(&d, 1, |p| {
        *p = p.set_style(
            0,
            4,
            SpanStyle {
                lang: Some(Box::new(Lang {
                    bidi: Some("ar-SA".into()),
                    ..Default::default()
                })),
                rtl: Some(true),
                grab_bag: bag(&[
                    b"<w:kern w:val=\"2\"/>",
                    b"<w:cs/>",
                    b"<w:lang w:bidi=\"ar-SA\"/>",
                ]),
                ..Default::default()
            },
        );
    });
    let painted = paint(
        &d,
        &copy(&d, target(0, 0, 4, false)),
        target(1, 0, 4, false),
    );
    let s = para(&painted, 1).style_at(0);
    assert_eq!(
        s.grab_bag,
        bag(&[
            b"<w:cs/>",
            b"<w:lang w:bidi=\"ar-SA\"/>",
            b"<w:spacing w:val=\"40\"/>",
        ])
    );
    assert_eq!(s.rtl, Some(true));
    assert_eq!(s.lang, para(&d, 1).style_at(0).lang);
}

/// A whole paragraph (or its mark) carries the paragraph too: style,
/// direct properties, list, mark — everything but the direction.
#[test]
fn a_whole_paragraph_carries_its_paragraph_formatting() {
    let d = heading(&doc(&["Title", "one two", "عربي", "tail"]), 0);
    let (d, _) = d.toggle_list_on_range_joining(
        pos(0, 0),
        pos(0, 1),
        numbering::ListSynthesisKind::Number,
        None,
    );
    let d = edit(&d.expect("list"), 0, |p| {
        p.direct_overrides.indent.start_twips = 1440;
        p.mark_style = Some(Box::new(SpanStyle {
            italic: Some(true),
            ..Default::default()
        }));
        p.direct_overrides.grab_bag = bag(&[
            b"<w:framePr w:dropCap=\"drop\"/>",
            b"<w:contextualSpacing/>",
            b"<w:rPr><w:i/></w:rPr>",
        ]);
    });
    let d = edit(&d, 2, |p| {
        p.direct_overrides.direction = Some(TextDirection::Rtl);
    });
    for from in [target(0, 0, 5, false), target(0, 2, 5, true)] {
        let copied = copy(&d, from);
        assert!(copied.has_paragraph());
        /* One word of the target clicked: its whole paragraph takes the
        paragraph half; the mark (not covered) stays. */
        let painted = paint(&d, &copied, target(1, 0, 3, false));
        let p = para(&painted, 1);
        assert_eq!(p.style_id.as_deref(), Some("Heading1"));
        assert_eq!(p.props.alignment, Some(Alignment::Center));
        assert_eq!(p.props.indent.start_twips, 1440);
        assert_eq!(p.list_item, para(&d, 0).list_item);
        assert_eq!(p.resolved_marker.as_deref(), Some("2."));
        assert_eq!(
            p.direct_overrides.grab_bag,
            bag(&[b"<w:contextualSpacing/>"])
        );
        assert_eq!(p.mark_style, None);
        assert!(p.spans.is_empty(), "the style gives the look");
        /* The Arabic paragraph whole: the mark too, the direction stays. */
        let painted = paint(&d, &copied, target(2, 0, 8, true));
        let p = para(&painted, 2);
        assert_eq!(p.style_id.as_deref(), Some("Heading1"));
        assert_eq!(p.props.direction, Some(TextDirection::Rtl));
        assert_eq!(
            p.mark_style.as_deref(),
            Some(&SpanStyle {
                italic: Some(true),
                ..Default::default()
            })
        );
    }
    /* Part of the paragraph: characters only. */
    let copied = copy(&d, target(0, 0, 3, false));
    assert!(!copied.has_paragraph());
    let painted = paint(&d, &copied, target(1, 0, 7, true));
    assert_eq!(para(&painted, 1).style_id, None);
    assert_eq!(para(&painted, 1).list_item, None);
    /* A bare caret carries its letters and its paragraph. */
    let caret = d
        .copy_caret_formatting(&pos(0, 2), SpanStyle::default(), &defaults())
        .expect("copied");
    assert_eq!(caret, copy(&d, target(0, 0, 5, false)));
    let p = paint(&d, &caret, target(1, 0, 3, false));
    assert_eq!(para(&p, 1).style_id.as_deref(), Some("Heading1"));
}

/// Word for the web and Google Docs, 2026-12-24: a caret in a bold word of a
/// centred paragraph, one click on a word of a plain one: that word is bold
/// and its paragraph centred. The word itself selected: its letters only.
#[test]
fn a_bare_caret_copies_letters_and_paragraph_a_selected_word_its_letters() {
    let d = edit(&doc(&["one bold word", "left and plain"]), 0, |p| {
        *p = p.set_style(
            4,
            8,
            SpanStyle {
                bold: Some(true),
                ..Default::default()
            },
        );
        p.props.alignment = Some(Alignment::Center);
        p.direct_overrides.alignment = Some(Alignment::Center);
    });
    let caret = d
        .copy_caret_formatting(&pos(0, 6), para(&d, 0).typing_style_at(6), &defaults())
        .expect("copied");
    for (copied, align) in [
        (caret, Some(Alignment::Center)),
        (copy(&d, target(0, 4, 8, false)), None),
    ] {
        let painted = paint(&d, &copied, target(1, 5, 8, false));
        let p = para(&painted, 1);
        assert_eq!(p.props.alignment, align);
        let bold: Vec<bool> = [0, 5, 7, 9]
            .map(|at| p.style_at(at).bold == Some(true))
            .into();
        assert_eq!(bold, [false, true, true, false]);
    }
}

/// A right-to-left STYLE painted onto a left-to-right paragraph gives its
/// look, never its direction (and clearing one keeps the text's).
#[test]
fn painting_never_turns_a_paragraph_around() {
    let mut d = doc(&["عنوان", "text"]);
    if let Some(s) = d.styles.get_mut("Heading1") {
        s.para.direction = Some(TextDirection::Rtl);
    }
    let d = heading(&d, 0);
    let painted = paint(&d, &copy(&d, target(0, 0, 10, true)), target(1, 0, 4, true));
    assert_eq!(para(&painted, 1).style_id.as_deref(), Some("Heading1"));
    assert_eq!(para(&painted, 1).props.direction, Some(TextDirection::Ltr));
    let cleared = d
        .try_clear_formatting(&[target(0, 0, 10, true)], ClearScope::All, None)
        .expect("cleared");
    assert_eq!(para(&cleared, 0).style_id, None);
    assert_eq!(para(&cleared, 0).props.direction, Some(TextDirection::Rtl));
}

/// An empty paragraph's formatting is its mark's.
#[test]
fn an_empty_paragraph_paints_and_is_painted_through_its_mark() {
    let italic = SpanStyle {
        italic: Some(true),
        ..Default::default()
    };
    let d = edit(&doc(&["", "text", ""]), 0, |p| {
        p.mark_style = Some(Box::new(italic.clone()));
    });
    let copied = copy(&d, target(0, 0, 0, true));
    let painted = paint(&d, &copied, target(1, 0, 4, false));
    assert_eq!(para(&painted, 1).style_at(0), italic);
    let painted = paint(&d, &copied, target(2, 0, 0, true));
    assert_eq!(para(&painted, 2).mark_style.as_deref(), Some(&italic));
}

#[test]
fn cells_are_sources_and_targets() {
    let d = heading(&doc(&["Title", "after"]), 0);
    let table = BlockPath::top(1);
    let d = d.insert_table(table.clone(), 1, 2);
    let cell = |col: u32| {
        let mut path = table.clone();
        path.steps.push(PathStep::Cell { row: 0, col });
        path.steps.push(PathStep::Block(0));
        path
    };
    let mut blocks = d.blocks.clone();
    if let Some(Block::Table(t)) = blocks.get_mut(1) {
        for c in &mut t.rows[0].cells {
            if let Block::Paragraph(p) = &mut c.blocks[0] {
                p.text = "cell".into();
            }
        }
    }
    let d = d.with_blocks(blocks);
    let copied = copy(&d, target(0, 0, 5, true));
    let targets = d.cell_rect_targets(&table, (0, 0), (0, 1));
    let painted = d
        .try_paste_formatting(&targets, &copied, &defaults(), None)
        .expect("painted");
    for col in 0..2 {
        let p = painted.paragraph_at_path(&cell(col)).expect("cell");
        assert_eq!(p.style_id.as_deref(), Some("Heading1"));
    }
    /* And out of a cell. */
    let from = RangeTarget {
        path: cell(0),
        ..target(0, 0, 4, true)
    };
    let back = paint(&painted, &copy(&painted, from), target(2, 0, 5, true));
    assert_eq!(para(&back, 2).style_id.as_deref(), Some("Heading1"));
}

/// Review mode records the runs the style reset too, not only the painted
/// word, and rejecting gives everything back.
#[test]
fn review_mode_records_the_painted_paragraph() {
    let big = SpanStyle {
        font_size: Some(30.0),
        font_size_cs: Some(30.0),
        ..Default::default()
    };
    let d = heading(&doc(&["Title", "one two"]), 0);
    let d = edit(&d, 1, |p| *p = p.set_style(0, 7, big.clone()));
    let stamp = ReviewStamp {
        author: "Ann",
        date: "2026-12-24T00:00:00Z",
    };
    let painted = d
        .try_paste_formatting(
            &[target(1, 0, 3, false)],
            &copy(&d, target(0, 0, 5, true)),
            &defaults(),
            Some(stamp),
        )
        .expect("painted");
    let p = para(&painted, 1);
    assert!(p.spans.is_empty(), "the heading's size shows");
    assert_eq!(p.revisions.len(), 1);
    assert_eq!((p.revisions[0].start, p.revisions[0].end), (0, 7));
    assert!(p.props_change().is_some());
    let rejected = painted.resolve_all_revisions(false);
    assert_eq!(para(&rejected, 1).style_id, None);
    assert_eq!(para(&rejected, 1).style_at(5), big);
    assert!(!rejected.has_revisions());
}

/// The copy outlives an undo of what it names: a built-in style is defined
/// again, a list that is gone is no list.
#[test]
fn a_copy_survives_the_undo_of_its_style_and_list() {
    let base = DocumentTree::from_paragraphs(["Title".to_string(), "text".to_string()]);
    let styled = base.set_paragraph_style(pos(0, 0), pos(0, 5), Some("Heading1".into()));
    let (listed, _) = styled.toggle_list_on_range_joining(
        pos(0, 0),
        pos(0, 5),
        numbering::ListSynthesisKind::Bullet,
        None,
    );
    let copied = copy(&listed.expect("list"), target(0, 0, 5, true));
    assert!(!base.styles.contains_key("Heading1"));
    let painted = paint(&base, &copied, target(1, 0, 4, true));
    assert!(painted.styles.contains_key("Heading1"));
    let p = para(&painted, 1);
    assert_eq!(p.style_id.as_deref(), Some("Heading1"));
    assert_eq!(p.list_item, None);
}

#[test]
fn a_caret_names_the_word_it_touches() {
    use words::bare_word_at;
    let text = "one two,  سلام don't";
    assert_eq!(bare_word_at(text, 0), Some((0, 3)));
    assert_eq!(bare_word_at(text, 3), Some((0, 3)), "at the word's end");
    assert_eq!(bare_word_at(text, 4), Some((4, 7)));
    assert_eq!(bare_word_at(text, 7), Some((4, 7)));
    assert_eq!(bare_word_at(text, 8), None, "between a comma and a space");
    assert_eq!(bare_word_at(text, 12), Some((10, 18)));
    assert_eq!(bare_word_at(text, text.len()), Some((19, 24)));
    assert_eq!(bare_word_at("", 0), None);
}

fn secret() -> SpanStyle {
    SpanStyle {
        vanish: Some(true),
        ..Default::default()
    }
}

fn italic() -> SpanStyle {
    SpanStyle {
        italic: Some(true),
        ..Default::default()
    }
}

/// Issue #857 — hidden text is no source: what is painted has the look of
/// the text a reader sees, and shows.
#[test]
fn the_brush_takes_what_shows_and_never_hides() {
    let shows = |d: &DocumentTree| {
        let hidden = d.hidden_text();
        hidden.ranges(para(d, 2)).is_empty() && !hidden.mark(para(d, 2))
    };
    let word = || target(2, 0, 4, true);
    let d = heading(&doc(&["gone", "note Title", "word"]), 0);
    let d = edit(&d, 0, |p| {
        *p = p.set_style(0, 4, secret());
        p.mark_style = Some(Box::new(secret()));
    });
    let d = edit(&d, 1, |p| {
        *p = p.set_style(0, 5, secret()).set_style(5, 10, italic());
        p.mark_style = Some(Box::new(secret()));
    });
    /* A hidden run in front of the text, a hidden paragraph in front of it. */
    for from in [
        vec![target(1, 0, 10, true)],
        vec![target(0, 0, 4, true), target(1, 0, 10, true)],
    ] {
        let copied = d.copy_formatting(&from, &defaults()).expect("copied");
        let painted = paint(&d, &copied, word());
        assert_eq!(para(&painted, 2).style_at(0), italic());
        assert_eq!(para(&painted, 2).style_id, None);
        assert!(shows(&painted));
    }
    /* Nothing but hidden text: its style is painted, not its hiding. */
    let painted = paint(&d, &copy(&d, target(0, 0, 4, true)), word());
    assert_eq!(para(&painted, 2).style_id.as_deref(), Some("Heading1"));
    assert!(shows(&painted));
}

/// Both halves come from one paragraph: an empty one in front is the whole
/// source, one whose end the selection only touches is none.
#[test]
fn the_brush_never_mixes_two_paragraphs() {
    let red = SpanStyle {
        color: Some([200, 0, 0, 255]),
        ..Default::default()
    };
    let source = |first: &str| {
        let d = heading(&doc(&[first, "note", "word"]), 0);
        let d = edit(&d, 0, |p| p.mark_style = Some(Box::new(italic())));
        edit(&d, 1, |p| *p = p.set_style(0, 4, red.clone()))
    };
    let painted = |d: &DocumentTree, end: u32| {
        let from = [target(0, end, end, true), target(1, 0, 4, false)];
        let copied = d.copy_formatting(&from, &defaults()).expect("copied");
        para(&paint(d, &copied, target(2, 0, 4, true)), 2).clone()
    };
    let p = painted(&source(""), 0);
    assert_eq!(p.style_id.as_deref(), Some("Heading1"));
    assert_eq!(p.style_at(0), italic());
    let p = painted(&source("Title"), 5);
    assert_eq!(p.style_id, None);
    assert_eq!(p.style_at(0), red);
}

/// Issue #999: a format out of a damaged snapshot: painting it names no
/// size, so no guard of a command sees one.
#[test]
fn a_copied_format_is_held_to_words_bounds() {
    let mut hostile = doc(&["huge"]);
    let p = hostile.blocks[0].as_paragraph_mut().expect("a paragraph");
    let huge = SpanStyle {
        font_size: Some(1e9),
        ..Default::default()
    };
    p.spans = vec![StyleRun {
        start: 0,
        end: 4,
        style: huge.clone(),
    }];
    p.mark_style = Some(Box::new(huge));
    p.props.indent.start_twips = i32::MAX;
    let mut copied = hostile
        .copy_formatting(&[target(0, 0, 4, true)], &defaults())
        .expect("copied");
    assert_ne!(copied.repair_bounds(), 0);
    assert_eq!(copied.repair_bounds(), 0, "all of it at once");
    let painted = paint(&doc(&["plain"]), &copied, target(0, 0, 5, true));
    assert_eq!(crate::first_font_size_beyond_bound(&painted), None);
    assert_eq!(crate::first_point_field_beyond_bound(&painted), None);
}

/// Unshaded text painted over a word its style shades is unshaded; over a
/// plain one nothing is written.
#[test]
fn the_brush_takes_a_styles_shading_off() {
    let mut d = heading(&doc(&["plain", "word", "text"]), 1);
    if let Some(s) = d.styles.get_mut("Heading1") {
        s.run.bg_color = Some([255, 255, 0, 255]);
    }
    let shading = |d: &DocumentTree| {
        let p = para(d, 1);
        d.resolve_text_style(p.style_id.as_deref(), Some(&p.style_at(0)))
            .shading(d.theme.as_deref())
    };
    assert_eq!(shading(&d), Some([255, 255, 0, 255]));
    let copied = copy(&d, target(0, 0, 3, false));
    let painted = paint(&d, &copied, target(1, 0, 4, false));
    assert_eq!(shading(&painted), None);
    let to = [target(2, 0, 4, false)];
    let again = d.try_paste_formatting(&to, &copied, &defaults(), None);
    assert!(again.is_none(), "nothing to change");
}
