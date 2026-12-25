//! Lists, paragraph borders, shading, tab stops, automatic spacing and the
//! place of styles in the style menu (issues #577, #626, #843, #802), over
//! files built in memory. Every document is saved as a `.docx` and read
//! again too.

use engine::numbering::{LvlAlign, LvlSuffix};
use engine::{
    Alignment, Block, BorderStroke, BorderStyle, DocumentTree, Paragraph, TabKind, TabLeader,
    TabStop,
};

use crate::describe::assert_survives_a_save;
use crate::test_builder::lists::{ChangeSpec, LevelSpec, ListsSpec};
use crate::test_builder::{
    DocSpec, Para, StyleSheetSpec, StyleSpec, build, run, sprm, styled_sample,
};
use crate::{LegacyContent, NotImported, read_doc};

#[track_caller]
fn import(spec: &DocSpec) -> DocumentTree {
    let import = read_doc(&build(spec)).expect("the built document imports");
    assert_eq!(import.not_imported, Vec::new());
    assert_survives_a_save(&import.document);
    import.document
}

fn body(d: &DocumentTree) -> Vec<&Paragraph> {
    d.blocks.iter().filter_map(Block::as_paragraph).collect()
}

fn markers(d: &DocumentTree) -> Vec<&str> {
    let ps = body(d).into_iter();
    ps.filter_map(|p| p.resolved_marker.as_deref()).collect()
}

/// A paragraph at `level` of list `ilfo`.
fn item(ilfo: i16, level: u8) -> Para {
    let papx = [sprm::list_level(level), sprm::list(ilfo)].concat();
    Para::new(vec![run("item", Vec::new())], papx)
}

/// Nine levels: `1.`, `a)`, `1.1.iii`, then `Article n` in decimal.
fn outline() -> Vec<LevelSpec> {
    let mut levels = vec![
        LevelSpec::new(0, "{1}."),
        LevelSpec::new(4, "{2})"),
        LevelSpec::new(2, "{1}.{2}.{3}"),
    ];
    levels.resize(9, LevelSpec::new(1, "Article {4}"));
    levels[2].legal = true;
    for (i, level) in levels.iter_mut().enumerate() {
        level.indent = (720 * (i as i16 + 1), -360);
    }
    levels
}

fn bullets() -> Vec<LevelSpec> {
    let mut bullet = LevelSpec::new(0x17, "\u{F0B7}");
    bullet.chpx = sprm::font(1);
    vec![bullet]
}

fn listed(paragraphs: Vec<Para>, lists: ListsSpec) -> DocSpec {
    let mut spec = DocSpec::new(paragraphs);
    spec.fonts = vec!["Times New Roman".into(), "Symbol".into()];
    spec.lists = lists;
    spec
}

#[test]
fn lists_count_like_word_and_show_their_markers() {
    let lists = ListsSpec {
        lists: vec![outline(), bullets()],
        overrides: vec![
            (0, Vec::new()),
            (1, Vec::new()),
            (0, vec![(0, ChangeSpec::Start(5))]),
        ],
    };
    let items = vec![
        item(1, 0),
        item(1, 1),
        item(1, 1),
        item(1, 2),
        item(2, 0),
        item(1, 0),
        Para::plain("no item"),
        item(3, 0),
        item(3, 0),
    ];
    let d = import(&listed(items, lists));
    assert_eq!(
        markers(&d),
        ["1.", "a)", "b)", "1.2.1", "\u{2022}", "2.", "5.", "6."]
    );
    let second = body(&d)[1].shown_indent();
    assert_eq!((second.start_twips, second.hanging_twips), (1440, 360));
    let bullet = d.numbering.abstract_nums[&1].level(0).expect("a level");
    assert_eq!(bullet.marker_font.as_deref(), Some("Symbol"));
}

/// Issues #885 / #886 — where a level's numbers stand, what is behind them
/// and what they look like, as a `.docx` says it.
#[test]
fn a_level_says_how_its_numbers_look() {
    let mut fancy = LevelSpec::new(0, "{1})");
    (fancy.jc, fancy.follow) = (2, 1);
    fancy.papx = sprm::tabs_papx(&[], &[(1000, 0)]);
    fancy.chpx = [sprm::bold(true), sprm::color(192, 0, 0)].concat();
    let mut bare = LevelSpec::new(0, "{1}.");
    bare.follow = 2;
    let lists = ListsSpec {
        lists: vec![vec![fancy], vec![bare], bullets()],
        overrides: vec![(0, Vec::new()), (1, Vec::new()), (2, Vec::new())],
    };
    let d = import(&listed(vec![item(1, 0), item(2, 0), item(3, 0)], lists));
    assert_eq!(markers(&d), ["1)", "1.", "\u{2022}"]);
    let level = |list| d.numbering.abstract_nums[&list].level(0).expect("a level");
    assert_eq!(level(0).align, LvlAlign::End);
    assert_eq!(level(0).suffix, LvlSuffix::Space);
    assert_eq!(level(0).tab_stops[0].position_pt, 50.0);
    let look = level(0).marker_style.as_deref().expect("a look");
    assert_eq!(
        (look.bold, look.color),
        (Some(true), Some([192, 0, 0, 255]))
    );
    assert_eq!(level(1).align, LvlAlign::Start);
    assert_eq!(level(1).suffix, LvlSuffix::Nothing);
    assert_eq!(level(1).marker_style, None);
    assert_eq!(level(2).suffix, LvlSuffix::Tab);
    let saved = assert_survives_a_save(&d);
    assert_eq!(saved.numbering.abstract_nums, d.numbering.abstract_nums);
}

#[test]
fn a_list_override_can_replace_a_level() {
    let mut roman = LevelSpec::new(1, "({1})");
    roman.start = 4;
    let lists = ListsSpec {
        lists: vec![outline()],
        overrides: vec![(0, Vec::new()), (0, vec![(0, ChangeSpec::Level(roman))])],
    };
    let d = import(&listed(vec![item(1, 0), item(2, 0), item(2, 0)], lists));
    assert_eq!(markers(&d), ["1.", "(IV)", "(V)"]);
}

#[test]
fn a_level_says_after_which_one_it_starts_again() {
    let mut levels = outline();
    levels[1].restart_limit = Some(0);
    let lists = ListsSpec {
        lists: vec![levels],
        overrides: vec![(0, Vec::new())],
    };
    let items = [0, 1, 0, 1, 2, 1, 2].map(|level| item(1, level));
    let d = import(&listed(items.to_vec(), lists));
    assert_eq!(
        markers(&d),
        ["1.", "a)", "2.", "b)", "2.2.1", "c)", "2.3.1"]
    );
}

/// A list a style names, left by one paragraph; the own indents of another
/// one win over the list's, whether or not its index says so.
#[test]
fn a_style_binds_its_paragraphs_to_a_list() {
    let mut spec = listed(
        vec![
            Para::plain("bullet").styled(2),
            Para::new(vec![run("none", Vec::new())], sprm::list(0)).styled(2),
            Para::new(
                vec![run("indented", Vec::new())],
                [sprm::list(-1), sprm::indent_start(2000)].concat(),
            ),
            Para::new(vec![run("skipped", Vec::new())], sprm::list_level(12)).styled(2),
        ],
        ListsSpec {
            lists: vec![bullets()],
            overrides: vec![(0, Vec::new())],
        },
    );
    let style = StyleSpec::paragraph(48, "List Bullet", 0, sprm::list(1), Vec::new());
    spec.styles = Some(StyleSheetSpec::new(vec![
        Some(StyleSpec::paragraph(0, "Normal", 0x0FFF, vec![], vec![])),
        None,
        Some(style),
    ]));
    let d = import(&spec);
    let ps = body(&d);
    assert_eq!(ps[0].style_id.as_deref(), Some("ListBullet"));
    assert_eq!(ps[0].direct_overrides.list_item, None, "the style's");
    let markers = ps.iter().map(|p| p.resolved_marker.as_deref());
    let bullet = Some("\u{2022}");
    assert_eq!(markers.collect::<Vec<_>>(), [bullet, None, bullet, None]);
    assert_eq!(ps[0].shown_indent().start_twips, 720);
    assert_eq!(ps[2].shown_indent().start_twips, 2000);
}

/// Every list table cut short at every byte, and lists nothing defines: the
/// text stays, and the report says that numbers are missing.
#[test]
fn damaged_lists_are_reported() {
    let mut spec = listed(vec![item(1, 0), item(9, 0)], ListsSpec::default());
    let lost = |n| {
        vec![NotImported {
            content: LegacyContent::Lists,
            count: n,
        }]
    };
    let out = read_doc(&build(&spec)).expect("opens");
    assert_eq!(out.not_imported, lost(2));
    spec.lists = ListsSpec {
        lists: vec![outline()],
        overrides: vec![(0, vec![(0, ChangeSpec::Level(LevelSpec::new(0, "{1}")))])],
    };
    assert_eq!(
        read_doc(&build(&spec)).expect("opens").not_imported,
        lost(1)
    );
    let (word, table) = crate::test_builder::streams(&spec);
    let pair = |i: usize| crate::le::u32_at(&word, 0x9A + 8 * i).expect("a pair") as usize;
    for end in pair(73)..table.len() {
        let fib = crate::fib::Fib::parse(&word).expect("a FIB");
        let fonts = crate::ffn::FontTable::default();
        let (_, damaged) = crate::lists::read(&table[..end], &fib, &fonts);
        assert!(damaged, "cut at {end}");
    }
    assert!(pair(74) > pair(73));
}

fn stop(twips: i32, kind: TabKind, leader: TabLeader) -> TabStop {
    TabStop {
        position_pt: twips as f32 / 20.0,
        kind,
        leader,
    }
}

/// What a level says itself, as a `.docx` spells it (issue #1073): the stops
/// add up over the style, in the file it is saved to as well.
#[test]
fn tab_stops_change_those_of_the_style() {
    let mut spec = styled_sample();
    let sheet = spec.styles.as_mut().expect("a sheet");
    let normal = sheet.styles[0].as_mut().expect("Normal");
    normal
        .papx
        .extend(sprm::tabs_papx(&[], &[(1000, 0), (3000, 2)]));
    /* TBD: right-aligned (2) with dots (1 << 3); a bar (4). */
    let own = sprm::tabs_papx(&[1010], &[(5000, 2 | 1 << 3), (2000, 4)]);
    /* The wide reach takes the stop at 3 000 away; the size byte is 255. */
    let wide = sprm::tabs(&[(2900, 200)], &[(4000, 3)], Some(255));
    spec.paragraphs = vec![
        Para::plain("inherits"),
        Para::new(vec![run("own", Vec::new())], own),
        Para::new(vec![run("wide", Vec::new())], wide),
        /* Not the style's: that of its list level. */
        Para::new(
            vec![run("item", Vec::new())],
            sprm::tabs_papx(&[720], &[(3000, 2)]),
        ),
    ];
    let d = import(&spec);
    let left = stop(1000, TabKind::Left, TabLeader::None);
    let right = stop(3000, TabKind::Right, TabLeader::None);
    let clear = |at| stop(at, TabKind::Clear, TabLeader::None);
    let bar = stop(2000, TabKind::Bar, TabLeader::None);
    let dots = stop(5000, TabKind::Right, TabLeader::Dot);
    let point = stop(4000, TabKind::Decimal, TabLeader::None);
    let shown: [&[TabStop]; 4] = [
        &[left, right],
        &[clear(1000), bar, right, dots],
        &[left, clear(3000), point],
        &[clear(720), left, right],
    ];
    let own: [&[TabStop]; 4] = [
        &[],
        &[clear(1000), bar, dots],
        &[clear(3000), point],
        &[clear(720)],
    ];
    let saved = format_docx::save_docx(&d).expect("it saves");
    let again = format_docx::read_docx(&saved).expect("it opens").document;
    for doc in [&d, &again] {
        for (i, p) in body(doc).into_iter().enumerate() {
            assert_eq!(p.props.tab_stops, shown[i], "{i}");
            assert_eq!(p.direct_overrides.tab_stops, own[i], "{i}");
        }
    }
}

#[test]
fn a_paragraph_has_its_borders_and_its_shading() {
    let line = |size, rgb: [u8; 3]| [rgb[0], rgb[1], rgb[2], 0, size, 1, 4, 0];
    let borders = [
        sprm::paragraph_border80(0, [8, 1, 6, 1]),
        sprm::paragraph_border80(1, [4, 1, 2, 0]),
        sprm::paragraph_border(1, line(12, [1, 2, 3])),
        sprm::paragraph_border(4, line(6, [9, 9, 9])),
        sprm::paragraph_shading([240, 230, 140]),
    ]
    .concat();
    let rtl = [sprm::rtl_paragraph(true), borders.clone()].concat();
    let spec = DocSpec::new(vec![
        Para::new(vec![run("boxed", sprm::char_shading([1, 2, 3]))], borders),
        Para::new(vec![run("rtl", sprm::highlight(7))], rtl),
        Para::new(
            vec![run("grey", Vec::new())],
            sprm::paragraph_shading80(5 << 10),
        ),
    ]);
    let d = import(&spec);
    let ps = body(&d);
    let b = ps[0].props.borders.clone().expect("borders");
    let red = BorderStroke {
        style: BorderStyle::Single,
        size_eighth_pt: 8,
        color: Some([255, 0, 0, 255]),
        space_pt: Some(1),
        ..BorderStroke::default()
    };
    assert_eq!(b.top, Some(red));
    let leading = b.left.clone().expect("the newer one");
    assert_eq!(
        (leading.size_eighth_pt, leading.color, leading.space_pt),
        (12, Some([1, 2, 3, 255]), Some(4))
    );
    assert_eq!((b.bottom, b.right), (None, None));
    assert_eq!(b.inside_h.expect("between").size_eighth_pt, 6);
    assert_eq!(ps[0].props.shading, Some([240, 230, 140, 255]));
    let mirrored = ps[1].props.borders.clone().expect("borders");
    assert_eq!((mirrored.left, mirrored.right), (None, Some(leading)));
    assert_eq!(ps[2].props.shading, Some([191, 191, 191, 255]));
    let behind = |p: &Paragraph| (p.spans[0].style.bg_color, p.spans[0].style.highlight);
    assert_eq!(behind(ps[0]), (Some([1, 2, 3, 255]), None));
    assert_eq!(behind(ps[1]), (None, Some([255, 255, 0, 255])));
}

#[test]
fn spacing_and_the_flags_of_a_paragraph_survive_a_save() {
    let papx = [
        sprm::auto_spacing(true, false),
        sprm::contextual_spacing(true),
        sprm::no_line_number_no_hyphens(),
        sprm::widow_control(false),
        sprm::outline_level(2),
    ]
    .concat();
    let own = Para::new(vec![run("own", Vec::new())], papx.clone());
    let mut spec = DocSpec::new(vec![own, Para::plain("styled").styled(1)]);
    spec.styles = Some(StyleSheetSpec::new(vec![
        Some(StyleSpec::paragraph(0, "Normal", 0x0FFF, vec![], vec![])),
        Some(StyleSpec::paragraph(0x0FFE, "Close", 0, papx, vec![])),
    ]));
    let d = import(&spec);
    for p in body(&d) {
        let q = &p.props;
        assert_eq!(q.auto_spacing.before, Some(true), "{}", p.text);
        assert_eq!(q.auto_spacing.after, Some(false));
        assert_eq!(q.contextual_spacing, Some(true));
        assert_eq!(q.suppress_line_numbers, Some(true));
        assert_eq!(q.suppress_auto_hyphens, Some(true));
        assert_eq!((q.widow_control, q.outline_level), (Some(false), Some(2)));
    }
}

#[test]
fn styles_keep_their_place_in_the_style_menu() {
    let mut spec = styled_sample();
    let sheet = spec.styles.as_mut().expect("a sheet");
    sheet.std_base = 18;
    let at = |sheet: &mut StyleSheetSpec, i: usize, flags, link, priority| {
        let style = sheet.styles[i].as_mut().expect("a style");
        (style.flags, style.link, style.priority) = (flags, link, priority);
    };
    at(sheet, 1, 1 << 12, 15, 9);
    at(sheet, 15, 1 << 8 | 1 << 11 | 1 << 1, 1, 99);
    let d = import(&spec);
    let heading = &d.styles["Heading1"];
    assert_eq!(heading.link.as_deref(), Some("QuoteChar"));
    assert_eq!(heading.gallery.ui_priority, Some(9));
    assert!(heading.gallery.q_format && !heading.gallery.semi_hidden);
    let quote = &d.char_styles["QuoteChar"];
    assert_eq!(quote.link.as_deref(), Some("Heading1"));
    let g = quote.gallery;
    assert!(g.hidden && g.semi_hidden && g.unhide_when_used && !g.q_format);
}

/// Issue #1271 — the logical value (sprmPJc) names Word's ways to justify; the
/// older physical one (sprmPJc80) counts in the same numbers how far
/// punctuation is compressed.
#[test]
fn a_justification_draws_letters_out_only_by_its_logical_value() {
    let ways = [
        (3, Alignment::Justify),
        (4, Alignment::Distribute),
        (5, Alignment::MediumKashida),
        (7, Alignment::HighKashida),
        (8, Alignment::LowKashida),
        (9, Alignment::Justify),
    ];
    let para = |props: Vec<u8>| Para::new(vec![run("text", Vec::new())], props);
    let logical = ways.map(|(value, _)| para(sprm::jc(value)));
    let physical = ways.map(|(value, _)| para(sprm::jc80(value)));
    /* Word writes both; the later one counts. */
    let both = para([sprm::jc80(5), sprm::jc(8)].concat());
    let paras = [&logical[..], &physical[..], &[both]].concat();
    let d = import(&DocSpec::new(paras));
    let read: Vec<_> = (body(&d).iter())
        .map(|p| p.props.alignment.expect("aligned"))
        .collect();
    let mut wanted = ways.map(|(_, way)| way).to_vec();
    wanted.extend([Alignment::Justify; 6]);
    wanted.push(Alignment::LowKashida);
    assert_eq!(read, wanted);
}
