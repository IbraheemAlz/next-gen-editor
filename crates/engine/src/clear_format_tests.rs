//! Issue #847 — Clear All Formatting, Ctrl+Space and Ctrl+Q
//! (`DocumentTree::try_clear_formatting`): what goes, what stays, which
//! paragraph is included, and what review mode records.

use super::*;

const LANG: &[u8] = b"<w:lang w:val=\"en-GB\"/>";
const SPACING: &[u8] = b"<w:spacing w:val=\"40\"/>";

fn pos(block: u32, offset: u32) -> LogicalPos {
    LogicalPos::new(BlockPath::top(block), offset)
}

fn bag(fragments: &[&[u8]]) -> Option<Box<GrabBag>> {
    Some(Box::new(GrabBag {
        fragments: fragments.iter().map(|f| f.to_vec()).collect(),
    }))
}

fn fragments(bag: &Option<Box<GrabBag>>) -> Vec<String> {
    GrabBag::fragments_of(bag)
        .iter()
        .map(|f| String::from_utf8_lossy(f).into_owned())
        .collect()
}

fn bold_big() -> SpanStyle {
    SpanStyle {
        bold: Some(true),
        bold_cs: Some(true),
        font_size: Some(28.0),
        font_size_cs: Some(28.0),
        ..Default::default()
    }
}

/// `Normal` (the default, space-after 160) and `Heading1` (20 pt, centred)
/// over `texts`.
fn doc(texts: &[&str]) -> DocumentTree {
    let mut d = DocumentTree::from_paragraphs(texts.iter().map(|t| t.to_string()));
    for (id, is_default, para, run) in [
        (
            "Normal",
            true,
            ParaProperties {
                spacing: Spacing {
                    before_twips: 0,
                    after_twips: 160,
                },
                ..Default::default()
            },
            SpanStyle::default(),
        ),
        (
            "Heading1",
            false,
            ParaProperties {
                alignment: Some(Alignment::Center),
                keep_next: Some(true),
                ..Default::default()
            },
            SpanStyle {
                font_size: Some(20.0),
                font_size_cs: Some(20.0),
                ..Default::default()
            },
        ),
    ] {
        d.styles.insert(
            id.into(),
            ParagraphStyle {
                id: id.into(),
                name: id.into(),
                is_default,
                based_on: (id != "Normal").then(|| "Normal".into()),
                para,
                run,
                ..Default::default()
            },
        );
    }
    let mut blocks = d.blocks.clone();
    let cascade = d.style_cascade();
    for b in blocks.iter_mut() {
        if let Block::Paragraph(p) = b {
            cascade.recompute(p, &d.style_defaults);
            p.dirty = false;
            p.source_xml = Some(b"<w:p/>".to_vec());
        }
    }
    d.with_blocks(blocks)
}

/// `d` with `f` run on block `at` (its style cascade settled after).
fn edit(d: &DocumentTree, at: usize, f: impl FnOnce(&mut Paragraph)) -> DocumentTree {
    let mut blocks = d.blocks.clone();
    if let Some(Block::Paragraph(p)) = blocks.get_mut(at) {
        f(p);
        d.style_cascade().recompute(p, &d.style_defaults);
    }
    d.with_blocks(blocks)
}

fn para(d: &DocumentTree, at: u32) -> &Paragraph {
    d.nth_paragraph(at).expect("paragraph")
}

fn clear(d: &DocumentTree, a: LogicalPos, b: LogicalPos, scope: ClearScope) -> DocumentTree {
    let targets = d.range_targets(&a, &b);
    d.try_clear_formatting(&targets, scope, None)
        .expect("something to clear")
}

/// The whole paragraph with its mark.
fn whole(at: u32, len: u32) -> Vec<RangeTarget> {
    vec![RangeTarget {
        path: BlockPath::top(at),
        lo: 0,
        hi: len,
        mark: true,
    }]
}

/// A heading with everything on it: direct bold 28 pt, indents, spacing, a
/// shading, a list, a page break before, an outline level in the bag, the
/// mark formatted like the text.
fn dressed() -> DocumentTree {
    edit(&doc(&["Hello world", "plain"]), 0, |p| {
        *p = p.apply_style(0, 11, bold_big());
        p.mark_style = Some(Box::new(bold_big()));
        p.style_id = Some("Heading1".into());
        p.direct_overrides = ParaProperties {
            alignment: Some(Alignment::End),
            indent: Indent {
                start_twips: 720,
                ..Default::default()
            },
            line_height: Some(LineHeight::Auto { twips: 480 }),
            page_break_before: Some(true),
            shading: Some([1, 2, 3, 255]),
            outline_level: Some(2),
            grab_bag: bag(&[b"<w:outlineLvl w:val=\"2\"/>", b"<w:contextualSpacing/>"]),
            ..Default::default()
        };
    })
}

#[test]
fn clear_all_returns_a_paragraph_to_plain_normal_text() {
    let d = dressed();
    let c = d
        .try_clear_formatting(&whole(0, 11), ClearScope::All, None)
        .expect("cleared");
    let p = para(&c, 0);
    assert_eq!(p.text, "Hello world");
    assert_eq!(p.style_id, None, "back to Normal, spelled like Word's");
    assert!(p.spans.is_empty(), "{:?}", p.spans);
    assert_eq!(p.mark_style.as_deref(), Some(&SpanStyle::default()));
    assert_eq!(p.direct_overrides, ParaProperties::default());
    assert_eq!(
        p.props,
        para(&c, 1).props,
        "exactly what an untouched Normal paragraph has"
    );
    assert_eq!(p.props.spacing.after_twips, 160, "Normal's own");
    assert!(p.dirty);
}

/// Issue #905 — what a bare caret stands for: the paragraph is reset, and of
/// its characters the word at the caret alone.
#[test]
fn the_mark_with_one_word_resets_the_paragraph_and_that_word() {
    let d = dressed();
    let target = RangeTarget {
        lo: 6,
        ..whole(0, 11)[0].clone()
    };
    let c = d
        .try_clear_formatting(&[target], ClearScope::All, None)
        .expect("cleared");
    let p = para(&c, 0);
    assert_eq!(p.style_id, None);
    assert_eq!(p.direct_overrides, ParaProperties::default());
    assert_eq!(p.style_at(0), bold_big(), "the other word stays");
    assert_eq!(p.style_at(5), bold_big());
    assert_eq!(p.style_at(6), SpanStyle::default());
    assert_eq!(p.mark_style.as_deref(), Some(&SpanStyle::default()));
}

/// The style's paragraph formatting shows again after Ctrl+Q; the style and
/// the characters stay.
#[test]
fn ctrl_q_resets_the_paragraph_to_its_style_and_keeps_the_characters() {
    let d = dressed();
    let c = clear(&d, pos(0, 3), pos(0, 3), ClearScope::Paragraph);
    let p = para(&c, 0);
    assert_eq!(p.style_id.as_deref(), Some("Heading1"));
    assert_eq!(p.direct_overrides, ParaProperties::default());
    assert_eq!(p.props.alignment, Some(Alignment::Center), "Heading1's");
    assert_eq!(p.props.keep_next, Some(true));
    assert_eq!(p.style_at(0), bold_big());
    assert_eq!(p.mark_style.as_deref(), Some(&bold_big()));
}

/// Ctrl+Space over the text: the paragraph and the mark (not selected)
/// keep theirs.
#[test]
fn ctrl_space_clears_the_selected_characters_only() {
    let d = dressed();
    let c = clear(&d, pos(0, 0), pos(0, 5), ClearScope::Character);
    let p = para(&c, 0);
    assert_eq!(p.style_at(0), SpanStyle::default());
    assert_eq!(p.style_at(5), bold_big(), "not selected");
    assert_eq!(p.mark_style.as_deref(), Some(&bold_big()));
    assert_eq!(p.style_id.as_deref(), Some("Heading1"));
    assert_eq!(p.direct_overrides, para(&d, 0).direct_overrides);
    /* Past the paragraph's end the mark goes too. */
    let c = clear(&d, pos(0, 0), pos(1, 2), ClearScope::Character);
    assert_eq!(
        para(&c, 0).mark_style.as_deref(),
        Some(&SpanStyle::default())
    );
    assert_eq!(para(&c, 0).style_id.as_deref(), Some("Heading1"));
}

/// The rule of the task: a partly selected paragraph loses only its
/// characters' formatting; one whose whole text (or mark) is selected goes
/// back to Normal.
#[test]
fn clear_all_treats_a_partly_selected_paragraph_as_characters() {
    let d = dressed();
    let c = clear(&d, pos(0, 0), pos(0, 5), ClearScope::All);
    let p = para(&c, 0);
    assert_eq!(p.style_at(0), SpanStyle::default());
    assert_eq!(p.style_at(5), bold_big());
    assert_eq!(p.style_id.as_deref(), Some("Heading1"));
    assert_eq!(p.direct_overrides, para(&d, 0).direct_overrides);

    /* All of its text, without the mark: that is the paragraph. */
    let c = clear(&d, pos(0, 0), pos(0, 11), ClearScope::All);
    assert_eq!(para(&c, 0).style_id, None);
    assert_eq!(para(&c, 0).direct_overrides, ParaProperties::default());
    assert_eq!(
        para(&c, 0).mark_style.as_deref(),
        Some(&SpanStyle::default())
    );

    /* From its middle past its mark: the mark carries the paragraph's
    formatting; the characters before the selection keep theirs. */
    let c = clear(&d, pos(0, 6), pos(1, 2), ClearScope::All);
    let p = para(&c, 0);
    assert_eq!(p.style_id, None);
    assert_eq!(p.style_at(0), bold_big());
    assert_eq!(p.style_at(6), SpanStyle::default());
}

/// Struck text is no text: a page may not show it, and whoever selects all
/// the rest selects the paragraph.
#[test]
fn a_paragraph_is_selected_whole_without_its_struck_text() {
    let gone = |from, to| {
        let mut d = dressed();
        d.tracked_delete_text(&BlockPath::top(0), from, to, "Ann", "2026-12-24T00:00:00Z");
        d
    };
    let style = |d: &DocumentTree, from, to| {
        let cleared = clear(d, pos(0, from), pos(0, to), ClearScope::All);
        para(&cleared, 0).style_id.clone()
    };
    let heading = Some("Heading1".to_owned());
    let front = gone(0, 6);
    assert_eq!(style(&front, 6, 11), None);
    assert_eq!(style(&front, 7, 11), heading);
    let behind = gone(6, 11);
    assert_eq!(style(&behind, 0, 6), None);
    /* Nothing else is there: all of it, as ever. */
    let all = gone(0, 11);
    assert_eq!(style(&all, 0, 11), None);
    assert_eq!(style(&all, 0, 6), heading);
}

#[test]
fn highlight_language_script_and_direction_stay() {
    let kept: [&[u8]; 3] = [LANG, b"<w:noProof/>", b"<w:cs/>"];
    let d = edit(&doc(&["Hello"]), 0, |p| {
        let mut style = bold_big();
        style.bg_color = Some([255, 255, 0, 255]);
        style.lang = Some(Box::new(Lang {
            val: Some("en-GB".into()),
            ..Default::default()
        }));
        style.rtl = Some(true);
        style.grab_bag = bag(&[
            LANG,
            SPACING,
            b"<w:noProof/>",
            b"<w:cs/>",
            b"<w:vanish/>",
            b"<w14:glow w14:rad=\"1\"><w14:srgbClr w14:val=\"FF0000\"/></w14:glow>",
        ]);
        *p = p.apply_style(0, 5, style);
        p.direct_overrides.direction = Some(TextDirection::Rtl);
        p.direct_overrides.alignment = Some(Alignment::Center);
        p.direct_overrides.grab_bag = bag(&[b"<w:framePr w:dropCap=\"drop\"/>", b"<w:kinsoku/>"]);
    });
    let c = clear(&d, pos(0, 0), pos(0, 5), ClearScope::All);
    let p = para(&c, 0);
    let s = p.style_at(0);
    assert_eq!(
        s,
        SpanStyle {
            bg_color: Some([255, 255, 0, 255]),
            lang: s.lang.clone(),
            rtl: Some(true),
            grab_bag: bag(&kept),
            ..Default::default()
        }
    );
    assert_eq!(
        s.lang.as_deref().and_then(|l| l.val.as_deref()),
        Some("en-GB")
    );
    assert_eq!(p.props.direction, Some(TextDirection::Rtl));
    assert_eq!(p.props.alignment, None);
    assert_eq!(
        fragments(&p.direct_overrides.grab_bag),
        ["<w:framePr w:dropCap=\"drop\"/>"]
    );
}

/// Issue #801 — text in a character style only names it: clearing takes the
/// name, and with it everything the style gave, its shading included. The
/// text's own highlight stays, and so does the style in the document.
#[test]
fn a_character_style_goes_with_all_it_gave() {
    let yellow = Some([255, 255, 0, 255]);
    let mut d = doc(&["styledown"]);
    d.char_styles.insert(
        "Marked".into(),
        CharacterStyle {
            name: "Marked".into(),
            run: SpanStyle {
                bg_color: Some([200, 200, 200, 255]),
                italic: Some(true),
                ..Default::default()
            },
            ..Default::default()
        },
    );
    let named = SpanStyle::char_style_patch(Some("Marked"));
    let d = edit(&d, 0, |p| {
        *p = p.apply_style(0, 9, named.clone());
        *p = p.apply_style(
            6,
            9,
            SpanStyle {
                bg_color: yellow,
                ..Default::default()
            },
        );
        p.mark_style = Some(Box::new(named.clone()));
    });
    let look = |d: &DocumentTree, at: u32| {
        let s = d.resolve_text_style(None, Some(&para(d, 0).style_at(at)));
        (s.italic, s.bg_color)
    };
    assert_eq!(look(&d, 0), (Some(true), Some([200, 200, 200, 255])));
    assert_eq!(look(&d, 6), (Some(true), yellow));
    for scope in [ClearScope::Character, ClearScope::All] {
        let c = clear(&d, pos(0, 0), pos(0, 9), scope);
        assert_eq!(para(&c, 0).style_at(0), SpanStyle::default(), "{scope:?}");
        assert_eq!(look(&c, 0), (None, None), "{scope:?}");
        assert_eq!(look(&c, 6), (None, yellow), "{scope:?}");
        assert!(c.char_styles.contains_key("Marked"), "{scope:?}");
        /* The mark is the paragraph's: only Clear All takes the whole of it. */
        let mark = para(&c, 0).mark_style.clone().unwrap_or_default();
        let expected = (scope == ClearScope::Character).then(|| "Marked".to_owned());
        assert_eq!(mark.char_style, expected, "{scope:?}");
    }
    let kept = d.try_clear_formatting(
        &d.range_targets(&pos(0, 0), &pos(0, 9)),
        ClearScope::Paragraph,
        None,
    );
    assert!(kept.is_none(), "Ctrl+Q leaves the characters alone");
}

/// Pictures, note references and links stay what they are; a link's text
/// loses the `Hyperlink` character style, a symbol is a character.
#[test]
fn objects_links_and_fields_are_not_formatting() {
    let superscript = SpanStyle {
        char_style: Some("FootnoteReference".into()),
        vert_align: Some(VertAlign::Superscript),
        ..Default::default()
    };
    /* "ab" note "cd" symbol "ef": sentinels at 2 and 7. */
    let text = "ab\u{fffc}cd\u{fffc}ef";
    let d = edit(&doc(&[text]), 0, |p| {
        *p = p.apply_style(0, text.len() as u32, bold_big());
        *p = p.set_style(2, 5, superscript.clone());
        let object = |at: u32, kind: InlineKind| InlineObject {
            at,
            kind,
            anchor: None,
            source_xml: None,
            drawing: None,
            look: None,
        };
        p.inline_objects = vec![
            object(
                2,
                InlineKind::FootnoteRef {
                    id: 1,
                    custom_mark_follows: false,
                },
            ),
            object(
                7,
                InlineKind::Symbol {
                    font: "Wingdings".into(),
                    char: "F0FC".into(),
                },
            ),
        ];
        p.hyperlinks = vec![Hyperlink {
            start: 0,
            end: 2,
            target: "https://example.com".into(),
            ..Default::default()
        }];
    });
    let c = clear(&d, pos(0, 0), pos(0, text.len() as u32), ClearScope::All);
    let p = para(&c, 0);
    assert_eq!(p.style_at(0), SpanStyle::default());
    assert_eq!(p.style_at(2), superscript, "the note number");
    assert_eq!(p.style_at(5), SpanStyle::default());
    assert_eq!(p.style_at(7), SpanStyle::default(), "the symbol");
    assert_eq!(p.hyperlinks, para(&d, 0).hyperlinks);
    assert_eq!(p.inline_objects, para(&d, 0).inline_objects);
}

/// Nothing to clear is nothing changed: no new tree, so no undo step.
#[test]
fn clearing_plain_text_changes_nothing() {
    let d = doc(&["plain", "Heading"]);
    for scope in [
        ClearScope::All,
        ClearScope::Character,
        ClearScope::Paragraph,
    ] {
        assert!(
            d.try_clear_formatting(&whole(0, 5), scope, None).is_none(),
            "{scope:?}"
        );
    }
    /* Named Normal, whatever its id: already there. */
    let named = edit(&d, 0, |p| p.style_id = Some("Normal".into()));
    assert!(
        named
            .try_clear_formatting(&whole(0, 5), ClearScope::All, None)
            .is_none()
    );
    /* A heading with nothing direct on it: only the button changes it. */
    let heading = edit(&d, 1, |p| p.style_id = Some("Heading1".into()));
    for (scope, changes) in [
        (ClearScope::Character, false),
        (ClearScope::Paragraph, false),
        (ClearScope::All, true),
    ] {
        assert_eq!(
            heading
                .try_clear_formatting(&whole(1, 7), scope, None)
                .is_some(),
            changes,
            "{scope:?}"
        );
    }
}

/// A direct list goes with the paragraph formatting (its marker with it,
/// the rest of the list renumbered); a list the STYLE binds is the style's.
#[test]
fn a_list_item_leaves_its_list() {
    let d = doc(&["one", "two", "three"]);
    let (d, _) = d.toggle_list_on_range_joining(
        pos(0, 0),
        pos(2, 1),
        numbering::ListSynthesisKind::Number,
        None,
    );
    let d = d.expect("listed");
    let markers = |d: &DocumentTree| -> Vec<Option<String>> {
        (0..3).map(|i| para(d, i).resolved_marker.clone()).collect()
    };
    assert_eq!(markers(&d)[2].as_deref(), Some("3."));
    for scope in [ClearScope::All, ClearScope::Paragraph] {
        let c = d
            .try_clear_formatting(&whole(1, 3), scope, None)
            .expect("cleared");
        assert_eq!(para(&c, 1).list_item, None);
        assert_eq!(para(&c, 1).direct_overrides.list_item, None);
        assert_eq!(markers(&c)[1], None);
        assert_eq!(markers(&c)[2].as_deref(), Some("2."), "renumbered");
    }
    /* Ctrl+Space leaves it in the list. */
    assert!(
        d.try_clear_formatting(&whole(1, 3), ClearScope::Character, None)
            .is_none()
    );

    /* Heading1 now binds the list itself. */
    let item = para(&d, 0).list_item.expect("item");
    let mut styled = d.clone();
    styled
        .styles
        .get_mut("Heading1")
        .expect("style")
        .para
        .list_item = Some(item.into());
    let styled = edit(&styled, 1, |p| {
        p.style_id = Some("Heading1".into());
        p.direct_overrides.list_item = Some(NumPr::NO_LIST);
        p.list_item = None;
        p.props.list_item = Some(NumPr::NO_LIST);
    });
    let c = styled
        .try_clear_formatting(&whole(1, 3), ClearScope::Paragraph, None)
        .expect("cleared");
    assert_eq!(
        para(&c, 1).list_item,
        Some(item),
        "the style's list is back"
    );
    let c = c
        .try_clear_formatting(&whole(1, 3), ClearScope::All, None)
        .expect("cleared");
    assert_eq!(para(&c, 1).list_item, None, "and goes with the style");
}

/// The mark's unmodeled look goes; its language stays, and a mark with
/// nothing else spells no `<w:rPr>`.
#[test]
fn the_marks_recorded_formatting_goes_too() {
    let rpr: &[u8] =
        b"<w:rPr><w:rStyle w:val=\"Strong\"/><w:b/><w:spacing w:val=\"40\"/><w:lang w:val=\"en-GB\"/></w:rPr>";
    let with_mark = |rpr: &[u8]| {
        edit(&doc(&["Hello"]), 0, |p| {
            p.mark_style = Some(Box::new(SpanStyle {
                bold: Some(true),
                ..Default::default()
            }));
            p.direct_overrides.grab_bag = bag(&[rpr]);
        })
    };
    let d = with_mark(rpr);
    for scope in [ClearScope::All, ClearScope::Character] {
        let c = d
            .try_clear_formatting(&whole(0, 5), scope, None)
            .expect("cleared");
        let p = para(&c, 0);
        assert_eq!(p.mark_style.as_deref(), Some(&SpanStyle::default()));
        for b in [&p.direct_overrides.grab_bag, &p.props.grab_bag] {
            assert_eq!(
                fragments(b),
                ["<w:rPr><w:lang w:val=\"en-GB\"/></w:rPr>"],
                "{scope:?}"
            );
        }
    }
    let d = with_mark(b"<w:rPr><w:b/><w:kern w:val=\"2\"/></w:rPr>");
    let c = clear(&d, pos(0, 0), pos(0, 5), ClearScope::All);
    assert_eq!(para(&c, 0).direct_overrides.grab_bag, None);
}

/// A table cell's paragraphs, through the cell rectangle's targets — and
/// the cell with nothing to clear keeps its source bytes.
#[test]
fn a_cell_rectangle_is_cleared_and_an_untouched_cell_is_left_alone() {
    let d = doc(&["before", "after"]);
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
        for (i, c) in t.rows[0].cells.iter_mut().enumerate() {
            if let Block::Paragraph(p) = &mut c.blocks[0] {
                p.text = "cell".into();
                p.dirty = false;
                p.source_xml = Some(b"<w:p><w:r><w:t>cell</w:t></w:r></w:p>".to_vec());
                if i == 0 {
                    *p = p.apply_style(0, 4, bold_big());
                    p.direct_overrides.alignment = Some(Alignment::Center);
                    p.props.alignment = Some(Alignment::Center);
                }
            }
        }
    }
    let d = d.with_blocks(blocks);
    let targets = d.cell_rect_targets(&table, (0, 0), (0, 1));
    let c = d
        .try_clear_formatting(&targets, ClearScope::All, None)
        .expect("cleared");
    let first = c.paragraph_at_path(&cell(0)).expect("cell");
    assert_eq!(first.style_at(0), SpanStyle::default());
    assert_eq!(first.props.alignment, None);
    let second = c.paragraph_at_path(&cell(1)).expect("cell");
    assert!(!second.dirty, "nothing to clear there");
    assert!(second.source_xml.is_some());
}

fn stamp() -> ReviewStamp<'static> {
    ReviewStamp {
        author: "Ann",
        date: "2026-12-24T00:00:00Z",
    }
}

/// What a rejection has to bring back.
fn formatting(
    p: &Paragraph,
) -> (
    Vec<StyleRun>,
    Option<String>,
    ParaProperties,
    Option<SpanStyle>,
) {
    let mut direct = p.direct_overrides.clone();
    direct.change = None;
    (
        p.spans.clone(),
        p.style_id.clone(),
        direct,
        p.mark_style.as_deref().cloned(),
    )
}

/// Review mode: ONE clear records the runs, the mark and the paragraph;
/// rejecting brings everything back, accepting keeps the plain paragraph.
#[test]
fn review_mode_records_both_halves() {
    let d = dressed();
    let review = Some(stamp());
    let c = d
        .try_clear_formatting(&whole(0, 11), ClearScope::All, review)
        .expect("cleared");
    let p = para(&c, 0);
    assert_eq!(p.revisions.len(), 1, "one per stretch of one look");
    assert_eq!(p.revisions[0].kind, RevisionKind::FormatChange);
    assert_eq!((p.revisions[0].start, p.revisions[0].end), (0, 11));
    assert_eq!(p.mark_revisions.len(), 1);
    assert_eq!(
        p.props_change().and_then(|c| c.style_id.as_deref()),
        Some("Heading1")
    );
    let rejected = c.resolve_all_revisions(false);
    assert_eq!(formatting(para(&rejected, 0)), formatting(para(&d, 0)));
    assert!(!rejected.has_revisions());
    let accepted = c.resolve_all_revisions(true);
    assert_eq!(para(&accepted, 0).style_id, None);
    assert!(para(&accepted, 0).spans.is_empty());
    /* A second clear finds nothing more to do. */
    assert!(
        c.try_clear_formatting(&whole(0, 11), ClearScope::All, review)
            .is_none()
    );
}

/// Only what the clear covered is recorded, and clearing what a pending
/// change added returns the text to what it recorded: no change is left —
/// with review mode on or off.
#[test]
fn a_clear_that_restores_the_recorded_look_drops_the_record() {
    let d = doc(&["Hello world"]);
    let targets = d.range_targets(&pos(0, 0), &pos(0, 5));
    let bold = d.tracked_apply_style_targets(&targets, bold_big(), "Bob", "2026-01-01T00:00:00Z");
    assert_eq!(para(&bold, 0).revisions.len(), 1);
    for review in [None, Some(stamp())] {
        let c = bold
            .try_clear_formatting(&targets, ClearScope::Character, review)
            .expect("cleared");
        assert!(para(&c, 0).revisions.is_empty(), "{review:?}");
        assert!(para(&c, 0).spans.is_empty());
    }
    /* Part of a dressed paragraph: the record covers that part. */
    let c = dressed()
        .try_clear_formatting(
            &dressed().range_targets(&pos(0, 2), &pos(0, 5)),
            ClearScope::All,
            Some(stamp()),
        )
        .expect("cleared");
    let p = para(&c, 0);
    assert_eq!(p.revisions.len(), 1);
    assert_eq!((p.revisions[0].start, p.revisions[0].end), (2, 5));
    assert!(p.props_change().is_none());
    assert!(p.mark_revisions.is_empty());
}

/// The mark's unmodeled children stay while the change is recorded: the
/// record spells the ones the mark has.
#[test]
fn a_tracked_clear_leaves_the_marks_unmodeled_children() {
    let rpr: &[u8] = b"<w:rPr><w:b/><w:kern w:val=\"2\"/></w:rPr>";
    let d = edit(&doc(&["Hello"]), 0, |p| {
        p.mark_style = Some(Box::new(SpanStyle {
            bold: Some(true),
            ..Default::default()
        }));
        p.direct_overrides.grab_bag = bag(&[rpr]);
    });
    let c = d
        .try_clear_formatting(&whole(0, 5), ClearScope::All, Some(stamp()))
        .expect("cleared");
    let p = para(&c, 0);
    assert_eq!(p.mark_style.as_deref(), Some(&SpanStyle::default()));
    assert_eq!(
        fragments(&p.direct_overrides.grab_bag),
        [String::from_utf8_lossy(rpr).into_owned()]
    );
    assert_eq!(p.mark_revisions.len(), 1);
}

/// A run's pending `<w:rPrChange>` is history, not formatting: it stays on
/// text whose look still differs from what it recorded.
#[test]
fn a_recorded_change_survives_an_untracked_clear() {
    let change: &[u8] =
        b"<w:rPrChange w:id=\"3\" w:author=\"Bob\"><w:rPr><w:i/></w:rPr></w:rPrChange>";
    let d = edit(&doc(&["Hello"]), 0, |p| {
        *p = p.apply_style(
            0,
            5,
            SpanStyle {
                bold: Some(true),
                grab_bag: bag(&[change]),
                ..Default::default()
            },
        );
        p.revisions = vec![Revision {
            start: 0,
            end: 5,
            kind: RevisionKind::FormatChange,
            author: "Bob".into(),
            date: String::new(),
            id: Some(3),
            prev_attrs: Some(SpanStyle {
                italic: Some(true),
                ..Default::default()
            }),
            move_name: None,
        }];
    });
    let c = clear(&d, pos(0, 0), pos(0, 5), ClearScope::Character);
    let p = para(&c, 0);
    assert_eq!(p.style_at(0).bold, None);
    assert_eq!(
        fragments(&p.style_at(0).grab_bag),
        [String::from_utf8_lossy(change).into_owned()]
    );
    assert_eq!(p.revisions, para(&d, 0).revisions);
}
