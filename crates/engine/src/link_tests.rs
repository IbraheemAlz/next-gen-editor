//! Issues #846 / #149 — the link model: what an edit is about, what it does
//! to the text and its look, review mode, and the places links point to
//! (`links.rs`, `link_style.rs`).

use crate::char_styles::{CharacterStyle, CharacterStyles, builtin_character_style};
use crate::{
    Block, BlockPath, Bookmark, DocumentTree, Field, Hyperlink, InlineKind, InlineObject,
    LINK_COLOR, LinkEdit, LinkScope, LogicalPos, NoteKind, NoteStory, NoteType, Paragraph,
    PathStep, ReviewStamp, RevisionKind, SourceAttr, SpanStyle, StyleRun, ThemeColorRef,
    UnderlineStyle, openable_url,
};

const A: &str = "https://a.example/";
const B: &str = "https://b.example/";

const REVIEW: ReviewStamp<'static> = ReviewStamp {
    author: "Reviewer",
    date: "2026-12-24T00:00:00Z",
};

/* ---- fixtures ------------------------------------------------------- */

fn bold() -> SpanStyle {
    SpanStyle {
        bold: Some(true),
        ..Default::default()
    }
}

/// The two styles Word defines for links, as a reader records them.
fn word_styles() -> CharacterStyles {
    let look = |id: &str, slot: &str, color| {
        let style = CharacterStyle {
            id: id.into(),
            name: id.into(),
            run: SpanStyle {
                color: Some(color),
                color_theme: Some(Box::new(ThemeColorRef {
                    color: slot.into(),
                    ..Default::default()
                })),
                underline: Some(UnderlineStyle::Single),
                ..Default::default()
            },
            ..Default::default()
        };
        (String::from(id), style)
    };
    CharacterStyles::from([
        look("FollowedHyperlink", "followedHyperlink", [1, 2, 3, 255]),
        look("Hyperlink", "hyperlink", LINK_COLOR),
    ])
}

/// A run in a link style, the one of a followed link (`0`) or of a link
/// (`1`), bold when `strong`.
fn dressed(n: usize, strong: bool) -> SpanStyle {
    SpanStyle {
        char_style: Some(["FollowedHyperlink", "Hyperlink"][n].into()),
        bold: strong.then_some(true),
        ..Default::default()
    }
}

/// What Google Docs writes: the colour and the underline on the run itself.
fn painted() -> SpanStyle {
    SpanStyle {
        color: Some([0x11, 0x55, 0xCC, 0xFF]),
        underline: Some(UnderlineStyle::Single),
        ..Default::default()
    }
}

/// A paragraph of `(text, formatting, address)` runs; equal neighbours with
/// an address are one link, saved as Word saves it.
fn para(runs: &[(&str, SpanStyle, &str)]) -> Paragraph {
    let mut p = Paragraph::default();
    for (text, style, address) in runs {
        let start = p.text.len() as u32;
        p.text.push_str(text);
        let end = p.text.len() as u32;
        if *style != SpanStyle::default() {
            p.spans.push(StyleRun {
                start,
                end,
                style: style.clone(),
            });
        }
        if address.is_empty() {
            continue;
        }
        match p.hyperlinks.last_mut() {
            Some(last) if last.end == start && last.target == *address => last.end = end,
            _ => p.hyperlinks.push(Hyperlink {
                start,
                end,
                target: (*address).into(),
                attrs: vec![
                    attr("r:id", "rId9"),
                    attr("w:tooltip", "Tips &amp; tricks"),
                    attr("w:history", "1"),
                ],
                ..Default::default()
            }),
        }
    }
    p
}

fn attr(name: &str, value: &str) -> SourceAttr {
    SourceAttr {
        name: name.into(),
        value: value.into(),
        ..Default::default()
    }
}

fn tree(paras: Vec<Paragraph>) -> DocumentTree {
    let mut doc = DocumentTree::from_blocks(paras.into_iter().map(Block::Paragraph));
    doc.char_styles = word_styles().into();
    doc
}

/// `See the site now`, `the site` a link to [`A`].
fn linked() -> DocumentTree {
    let plain = SpanStyle::default;
    tree(vec![para(&[
        ("See ", plain(), ""),
        ("the site", dressed(1, false), A),
        (" now", plain(), ""),
    ])])
}

fn first(doc: &DocumentTree) -> &Paragraph {
    doc.nth_paragraph(0).expect("a paragraph")
}

/// A paragraph as text: a formatted stretch in brackets with what it is —
/// `+` inserted, `-` deleted, `~` reformatted, `b` bold, `L` / `V` in the
/// link / followed-link style, `c` / `u` coloured / underlined by the run
/// itself — and the address it links to.
fn show(p: &Paragraph) -> String {
    let links = p.links();
    let mut cuts = vec![0, p.text.len() as u32];
    cuts.extend(p.spans.iter().flat_map(|s| [s.start, s.end]));
    cuts.extend(links.iter().flat_map(|l| [l.start, l.end]));
    cuts.extend(p.revisions.iter().flat_map(|r| [r.start, r.end]));
    cuts.sort_unstable();
    cuts.dedup();
    let mut runs: Vec<(String, String)> = Vec::new();
    for w in cuts.windows(2) {
        let (a, b) = (w[0], w[1]);
        let mut what: Vec<String> = Vec::new();
        let kinds = p.revisions.iter().filter(|r| r.start <= a && b <= r.end);
        what.extend(kinds.map(|r| match r.kind {
            RevisionKind::Insert => "+".to_string(),
            RevisionKind::Delete => "-".to_string(),
            RevisionKind::FormatChange => "~".to_string(),
            other => format!("{other:?}"),
        }));
        let s = p.style_at(a);
        for (on, name) in [
            (s.bold == Some(true), "b"),
            (s.char_style.as_deref() == Some("Hyperlink"), "L"),
            (s.char_style.as_deref() == Some("FollowedHyperlink"), "V"),
            (s.color.is_some(), "c"),
            (s.underline.is_some(), "u"),
        ] {
            if on {
                what.push(name.into());
            }
        }
        let over = links.iter().filter(|l| l.start <= a && b <= l.end);
        what.extend(over.map(|l| l.address.clone()));
        let what = what.join(" ");
        let text = &p.text[a as usize..b as usize];
        match runs.last_mut() {
            Some((t, w)) if *w == what => t.push_str(text),
            _ => runs.push((text.into(), what)),
        }
    }
    runs.into_iter()
        .map(|(t, w)| {
            if w.is_empty() {
                t
            } else {
                format!("[{t}|{w}]")
            }
        })
        .collect()
}

fn at(offset: u32) -> LogicalPos {
    LogicalPos::new(BlockPath::top(0), offset)
}

fn caret(doc: &DocumentTree, offset: u32) -> LinkScope {
    doc.link_scope(Some(&at(offset)), &[]).expect("a scope")
}

fn selected(doc: &DocumentTree, from: LogicalPos, to: LogicalPos) -> Option<LinkScope> {
    doc.link_scope(None, &doc.range_targets(&from, &to))
}

fn selection(doc: &DocumentTree, from: u32, to: u32) -> LinkScope {
    selected(doc, at(from), at(to)).expect("a scope")
}

fn address(address: &str) -> LinkEdit<'_> {
    LinkEdit {
        address: Some(address),
        ..Default::default()
    }
}

fn text(text: &str) -> LinkEdit<'_> {
    LinkEdit {
        text: Some(text),
        ..Default::default()
    }
}

fn set(doc: &DocumentTree, scope: &LinkScope, edit: LinkEdit<'_>) -> (DocumentTree, u32) {
    let (doc, caret) = doc.try_set_link(scope, edit, None).expect("a change");
    crate::check_text_offsets(&doc).expect("sound offsets");
    (doc, caret.offset)
}

fn removed(doc: &DocumentTree, scope: &LinkScope) -> DocumentTree {
    let (doc, caret) = doc.try_remove_links(scope, None).expect("a change");
    assert_eq!(caret, None, "no text moved");
    crate::check_text_offsets(&doc).expect("sound offsets");
    doc
}

/* ---- what the edit is about ----------------------------------------- */

/// The caret inside a link or at either end of it is about that link; one
/// character further it is about a new link at the caret.
#[test]
fn a_caret_in_or_at_the_edge_of_a_link_is_about_that_link() {
    let doc = linked();
    let about = |offset| match caret(&doc, offset) {
        LinkScope::Link { link, .. } => Some((link.start, link.end)),
        LinkScope::Text { lo, hi, .. } => {
            assert_eq!((lo, hi), (offset, offset));
            None
        }
        LinkScope::Many(_) => panic!("one paragraph"),
    };
    assert_eq!(about(3), None);
    for offset in 4..=12 {
        assert_eq!(about(offset), Some((4, 12)), "at {offset}");
    }
    assert_eq!(about(13), None);
    /* Between two links: the one that starts there, as typing into the
    text there would. */
    let two = tree(vec![para(&[
        ("one", dressed(1, false), A),
        ("two", dressed(1, false), B),
    ])]);
    let LinkScope::Link { link, .. } = caret(&two, 3) else {
        panic!("a link");
    };
    assert_eq!(link.address, B);
}

/// A selection inside a link is about the whole link, one that reaches out
/// of it is about the selected text; white space at the ends of a selection
/// (a double-click takes the space after the word) stays out of the link.
#[test]
fn a_selection_is_about_its_text_or_the_link_around_it() {
    let doc = linked();
    assert!(matches!(selection(&doc, 5, 9), LinkScope::Link { .. }));
    assert!(matches!(selection(&doc, 4, 12), LinkScope::Link { .. }));
    /* The link and the space after it: still that link. */
    assert!(matches!(selection(&doc, 4, 13), LinkScope::Link { .. }));
    let text = |from, to| match selection(&doc, from, to) {
        LinkScope::Text { lo, hi, .. } => (lo, hi),
        other => panic!("{other:?}"),
    };
    assert_eq!(text(0, 4), (0, 3));
    assert_eq!(text(8, 16), (8, 16));
    assert_eq!(text(3, 4), (3, 4), "nothing but a space is the space");
}

/// What the dialog offers as display text: the link's or the selection's,
/// never text a reviewer deleted; none over a picture, a field that is no
/// link, or several paragraphs.
#[test]
fn the_display_text_is_the_live_text_of_one_line() {
    let doc = linked();
    let shown = |doc: &DocumentTree, scope: &LinkScope| doc.link_text(scope);
    assert_eq!(shown(&doc, &caret(&doc, 8)).as_deref(), Some("the site"));
    assert_eq!(shown(&doc, &caret(&doc, 0)).as_deref(), Some(""));
    assert_eq!(shown(&doc, &selection(&doc, 0, 3)).as_deref(), Some("See"));

    let struck = doc.tracked_delete_range(at(4), at(8), "R".into(), "D".into());
    assert_eq!(shown(&struck, &caret(&struck, 9)).as_deref(), Some("site"));
    assert_eq!(selected(&struck, at(4), at(8)), None, "deleted text");

    let mut field = doc.clone();
    let mut p = first(&doc).clone();
    p.fields.push(Field {
        start: 0,
        end: 3,
        instruction: "PAGE".into(),
        span: None,
        source: None,
    });
    field.blocks.set(0, Block::Paragraph(p));
    assert_eq!(shown(&field, &selection(&field, 0, 3)), None);

    let two = tree(vec![
        para(&[("one", SpanStyle::default(), "")]),
        para(&[("two", SpanStyle::default(), "")]),
    ]);
    let both = selected(&two, at(0), LogicalPos::new(BlockPath::top(1), 3)).expect("a scope");
    assert!(matches!(&both, LinkScope::Many(t) if t.len() == 2));
    assert_eq!(shown(&two, &both), None);
}

/* ---- making a link --------------------------------------------------- */

/// A link over text in several formats: the look goes over them, the rest of
/// each format stays, the text around it is untouched, the caret stands at
/// the end.
#[test]
fn a_link_over_a_selection_keeps_the_formatting_of_the_text() {
    let plain = SpanStyle::default;
    let doc = tree(vec![para(&[
        ("one ", plain(), ""),
        ("two", bold(), ""),
        (" three", plain(), ""),
    ])]);
    let (out, end) = set(&doc, &selection(&doc, 2, 10), address(B));
    assert_eq!(
        show(first(&out)),
        format!("on[e |L {B}][two|b L {B}][ th|L {B}]ree")
    );
    assert_eq!(end, 10);
    assert_eq!(first(&out).hyperlinks.len(), 1, "one link");
    assert_eq!(
        first(&out).hyperlinks[0].attrs,
        [attr("w:history", "1")],
        "as Word writes a new one"
    );
    assert!(!out.styles_dirty, "the document has the style");
}

/// A document without the style gets Word's, in the theme's link colour, and
/// saves it.
#[test]
fn the_first_link_brings_words_link_style() {
    let doc = DocumentTree::from_text("hello world");
    let (out, _) = set(&doc, &selection(&doc, 0, 5), address(A));
    assert_eq!(show(first(&out)), format!("[hello|L {A}] world"));
    let style = out.link_style().expect("a style");
    assert!(out.styles_dirty);
    let default = out.default_char_style_id().expect("the default style");
    let word = builtin_character_style("Hyperlink", &default).expect("a built-in");
    assert_eq!(*style, word);
    let shown = out.resolve_text_style(None, Some(&first(&out).style_at(0)));
    assert_eq!(
        (shown.color, shown.underline),
        (Some(LINK_COLOR), Some(UnderlineStyle::Single))
    );
    /* The next link uses the same one. */
    let (again, _) = set(&out, &selection(&out, 6, 11), address(B));
    assert_eq!(again.char_styles, out.char_styles);

    /* `Hyperlink` is a paragraph style's id here: two styles never share
    one. */
    let mut taken = DocumentTree::from_text("hello");
    let paragraph_style = crate::ParagraphStyle::default();
    taken.styles.insert("Hyperlink".into(), paragraph_style);
    let (out, _) = set(&taken, &selection(&taken, 0, 5), address(A));
    let id = out.link_style().expect("a style").id.clone();
    assert_eq!(id, "Hyperlink1");
    assert_eq!(first(&out).style_at(0).char_style, Some(id));
}

/// At the caret a link is new text: what the dialog says, or the address
/// itself; it continues the text it is in and takes the formatting armed at
/// the caret.
#[test]
fn a_link_at_the_caret_is_new_text() {
    let doc = tree(vec![para(&[("one two", bold(), "")])]);
    let edit = LinkEdit {
        text: Some("link"),
        ..address(A)
    };
    let (out, end) = set(&doc, &caret(&doc, 4), edit);
    assert_eq!(show(first(&out)), format!("[one |b][link|b L {A}][two|b]"));
    assert_eq!(end, 8);
    let (out, end) = set(&doc, &caret(&doc, 7), address(A));
    assert_eq!(show(first(&out)), format!("[one two|b][{A}|b L {A}]"));
    assert_eq!(end, 7 + A.len() as u32);

    /* Formatting armed for typing goes on it: not bold, or (issue #902)
    from nothing. */
    let not_bold = crate::TypingFormat::from(SpanStyle {
        bold: Some(false),
        ..Default::default()
    });
    let mut plain = crate::TypingFormat::default();
    plain.arm_plain();
    for armed in [not_bold, plain] {
        let edit = LinkEdit {
            typing: Some(&armed),
            ..edit
        };
        let (out, _) = set(&doc, &caret(&doc, 0), edit);
        assert_eq!(show(first(&out)), format!("[link|L {A}][one two|b]"));
    }

    let no_address = doc.try_set_link(&caret(&doc, 4), text("link"), None);
    assert!(no_address.is_none());
}

/// A selection over several paragraphs: each gets its part of the link, an
/// empty one and one of nothing but spaces none.
#[test]
fn a_link_over_several_paragraphs_is_one_in_each() {
    let line = |t: &str| para(&[(t, SpanStyle::default(), "")]);
    let doc = tree(vec![
        line("one two"),
        line(""),
        line("  "),
        line("three four"),
    ]);
    let to = LogicalPos::new(BlockPath::top(3), 5);
    let scope = selected(&doc, at(4), to.clone()).expect("a scope");
    let edit = LinkEdit {
        text: Some("ignored: the text of several paragraphs is not one line"),
        ..address(A)
    };
    let (out, end) = doc.try_set_link(&scope, edit, None).expect("a change");
    let shown: Vec<String> = (0..4)
        .map(|i| show(out.nth_paragraph(i).expect("a paragraph")))
        .collect();
    assert_eq!(
        shown,
        [
            format!("one [two|L {A}]"),
            String::new(),
            "  ".into(),
            format!("[three|L {A}] four")
        ]
    );
    assert_eq!(end, to);
}

/// Linking text that reaches into a link takes that part out of the old
/// link; what is outside the selection keeps it.
#[test]
fn a_link_over_part_of_another_takes_only_that_part() {
    let doc = linked();
    let (out, _) = set(&doc, &selection(&doc, 8, 16), address(B));
    assert_eq!(
        show(first(&out)),
        format!("See [the |L {A}][site now|L {B}]")
    );
    let old = &first(&out).hyperlinks[0];
    assert_eq!(old.attrs, first(&doc).hyperlinks[0].attrs);
}

/* ---- changing a link ------------------------------------------------- */

/// A new address goes over the whole link and keeps its text, its look, its
/// tooltip; the place in the old target goes with that target.
#[test]
fn a_new_address_keeps_text_look_and_tooltip() {
    let mut p = first(&linked()).clone();
    p.hyperlinks[0].attrs.push(attr("w:anchor", "part"));
    let doc = tree(vec![p]);
    let was = &first(&doc).links()[0];
    assert_eq!(was.address, format!("{A}#part"), "the full address");
    assert_eq!(was.tooltip.as_deref(), Some("Tips & tricks"));

    let (out, end) = set(&doc, &caret(&doc, 6), address(B));
    assert_eq!(show(first(&out)), format!("See [the site|L {B}] now"));
    assert_eq!(end, 12);
    let link = &first(&out).links()[0];
    assert_eq!(link.tooltip.as_deref(), Some("Tips & tricks"));
}

/// New display text replaces the words that differ and nothing else: `site`
/// keeps its bold, the link covers all of it.
#[test]
fn new_display_text_replaces_only_what_differs() {
    let doc = tree(vec![para(&[
        ("See ", SpanStyle::default(), ""),
        ("the ", dressed(1, false), A),
        ("site", dressed(1, true), A),
        (" now", SpanStyle::default(), ""),
    ])]);
    let scope = caret(&doc, 5);
    let changed = |new: &str| {
        let (out, end) = set(&doc, &scope, text(new));
        assert_eq!(end, 4 + new.len() as u32);
        show(first(&out))
    };
    assert_eq!(
        changed("the big site"),
        format!("See [the big |L {A}][site|b L {A}] now")
    );
    assert_eq!(
        changed("the sites"),
        format!("See [the |L {A}][sites|b L {A}] now")
    );
    assert_eq!(changed("site"), format!("See [site|b L {A}] now"));
    assert_eq!(
        changed("the site map"),
        format!("See [the |L {A}][site map|b L {A}] now")
    );
    assert_eq!(changed("موقع"), format!("See [موقع|L {A}] now"));
    /* Text and address in one step. */
    let edit = LinkEdit {
        text: Some("here"),
        ..address(B)
    };
    let (out, _) = set(&doc, &scope, edit);
    assert_eq!(show(first(&out)), format!("See [here|L {B}] now"));
}

/// An edit that says what is already there is no edit.
#[test]
fn an_edit_that_changes_nothing_is_none() {
    let doc = linked();
    let scope = caret(&doc, 6);
    for edit in [
        address(A),
        text("the site"),
        text(""),
        LinkEdit::default(),
        LinkEdit {
            text: Some("the site"),
            ..address(A)
        },
    ] {
        for review in [None, Some(REVIEW)] {
            let changed = doc.try_set_link(&scope, edit, review).is_some();
            assert!(!changed, "{edit:?}");
        }
    }
}

/// A link that was followed is shown as such; pointed somewhere else it has
/// not been followed. New text alone changes nothing there.
#[test]
fn a_followed_link_to_a_new_address_looks_unvisited() {
    let doc = tree(vec![para(&[("site", dressed(0, true), A)])]);
    assert_eq!(show(first(&doc)), format!("[site|b V {A}]"));
    let (out, _) = set(&doc, &caret(&doc, 1), address(B));
    assert_eq!(show(first(&out)), format!("[site|b L {B}]"));
    assert_eq!(first(&out).style_at(0), dressed(1, true));
    let (out, _) = set(&doc, &caret(&doc, 1), text("sites"));
    assert_eq!(show(first(&out)), format!("[sites|b V {A}]"));
}

/* ---- removing a link ------------------------------------------------- */

/// The text stays and stops looking like a link; bold is its own.
#[test]
fn removing_a_link_keeps_its_text_without_the_look() {
    let doc = tree(vec![para(&[
        ("See ", SpanStyle::default(), ""),
        ("the ", dressed(1, false), A),
        ("site", dressed(1, true), A),
        (" now", SpanStyle::default(), ""),
    ])]);
    let out = removed(&doc, &caret(&doc, 4));
    assert_eq!(show(first(&out)), "See the [site|b] now");
    assert_eq!(first(&out).style_at(8), bold());

    let plain = DocumentTree::from_text("no link");
    let nothing = plain.try_remove_links(&caret(&plain, 3), None);
    assert!(nothing.is_none());
}

/// Google Docs writes the colour and the underline on the run: without the
/// link both are those of the text beside it.
#[test]
fn a_painted_link_takes_the_colour_of_the_text_beside_it() {
    let red = SpanStyle {
        color: Some([200, 0, 0, 255]),
        ..Default::default()
    };
    let doc = tree(vec![para(&[
        ("See ", SpanStyle::default(), ""),
        ("site", painted(), A),
        (" now", red.clone(), ""),
    ])]);
    let out = removed(&doc, &caret(&doc, 6));
    assert_eq!(first(&out).style_at(4), red);
    /* Nothing beside it: plain text. */
    let doc = tree(vec![para(&[("site", painted(), A)])]);
    let out = removed(&doc, &caret(&doc, 2));
    assert_eq!(show(first(&out)), "site");
    /* Coloured link text without an underline never looked like a link. */
    let doc = tree(vec![para(&[
        ("a ", SpanStyle::default(), ""),
        ("b", red, A),
    ])]);
    let out = removed(&doc, &caret(&doc, 2));
    assert_eq!(show(first(&out)), "a [b|c]");
}

/// A document's own style for its links (LibreOffice's `Internet Link`)
/// goes with the link: the file would give the text the look back. A style
/// the text beside the link is in as well stays, and so does what the text
/// has of its own.
#[test]
fn removing_a_link_takes_a_link_style_of_another_name_off() {
    let foreign = |strong: bool| SpanStyle {
        char_style: Some("InternetLink".into()),
        bold: strong.then_some(true),
        ..painted()
    };
    let doc = tree(vec![para(&[
        ("See ", SpanStyle::default(), ""),
        ("the ", foreign(false), A),
        ("site", foreign(true), A),
        (" now", SpanStyle::default(), ""),
    ])]);
    let out = removed(&doc, &caret(&doc, 6));
    let p = first(&out);
    assert_eq!(p.style_at(4), SpanStyle::default());
    assert_eq!(p.style_at(8), bold());
    let typed = doc.insert_text(at(12), "X");
    assert_eq!(first(&typed).style_at(12), bold(), "typed behind the link");

    let strong = SpanStyle {
        char_style: Some("Strong".into()),
        ..bold()
    };
    let doc = tree(vec![para(&[
        ("See ", strong.clone(), ""),
        (
            "site",
            SpanStyle {
                char_style: strong.char_style.clone(),
                bold: Some(true),
                ..painted()
            },
            A,
        ),
    ])]);
    let out = removed(&doc, &caret(&doc, 6));
    assert_eq!(first(&out).style_at(4), strong, "the line's own style");
}

/// Every link a selection touches goes, each whole.
#[test]
fn removing_the_links_of_a_selection() {
    let plain = SpanStyle::default;
    let look = || dressed(1, false);
    let line = para(&[
        ("a ", plain(), ""),
        ("one", look(), A),
        (" b ", plain(), ""),
        ("two", look(), B),
        (" c", plain(), ""),
    ]);
    let doc = tree(vec![line.clone(), line]);
    let out = removed(&doc, &selection(&doc, 4, 9));
    assert_eq!(show(first(&out)), "a one b two c");
    let to = LogicalPos::new(BlockPath::top(1), 4);
    let out = removed(&doc, &selected(&doc, at(6), to).expect("a scope"));
    assert_eq!(
        show(first(&out)),
        format!("a [one|L {A}] b two c"),
        "the first link is outside the selection"
    );
    assert_eq!(
        show(out.nth_paragraph(1).expect("a paragraph")),
        format!("a one b [two|L {B}] c")
    );
}

/* ---- HYPERLINK fields ------------------------------------------------ */

fn field_linked(instruction: &str) -> DocumentTree {
    let mut p = para(&[
        ("See ", SpanStyle::default(), ""),
        ("the site", dressed(1, false), ""),
        (" now", SpanStyle::default(), ""),
    ]);
    p.fields.push(Field {
        start: 4,
        end: 12,
        instruction: instruction.into(),
        span: None,
        source: None,
    });
    tree(vec![p])
}

/// A `HYPERLINK` field is a link: read with its address and tip, edited into
/// a `<w:hyperlink>`, removed with its text kept.
#[test]
fn a_hyperlink_field_is_a_link() {
    let read = |code: &str| {
        let doc = field_linked(code);
        let links = first(&doc).links();
        links
            .first()
            .map(|l| (l.address.clone(), l.tooltip.clone()))
    };
    let tip = Some("Our <site>".to_string());
    assert_eq!(
        read(r#" HYPERLINK "https://a.example/" \o "Our <site>" "#),
        Some((A.into(), tip.clone()))
    );
    assert_eq!(
        read(r#" HYPERLINK \l "_Toc1" "#),
        Some(("#_Toc1".into(), None))
    );
    assert_eq!(
        read(r#"HYPERLINK "https://a.example/" \l "part""#),
        Some((format!("{A}#part"), None))
    );
    assert_eq!(read("HYPERLINK"), None);
    assert_eq!(read("PAGE"), None);

    let doc = field_linked(r#" HYPERLINK "https://a.example/" \o "Our <site>" "#);
    assert_eq!(doc.link_text(&caret(&doc, 6)).as_deref(), Some("the site"));
    let (out, _) = set(&doc, &caret(&doc, 6), address(B));
    assert_eq!(show(first(&out)), format!("See [the site|L {B}] now"));
    assert!(first(&out).fields.is_empty());
    assert_eq!(first(&out).links()[0].tooltip, tip);

    let out = removed(&doc, &caret(&doc, 6));
    assert_eq!(show(first(&out)), "See the site now");
    assert!(first(&out).fields.is_empty());

    /* Part of it under another link: the rest stays a link. */
    let (out, _) = set(&doc, &selection(&doc, 8, 16), address(B));
    assert_eq!(
        show(first(&out)),
        format!("See [the |L {A}][site now|L {B}]")
    );
}

/* ---- review mode ----------------------------------------------------- */

/// Every link edit under review: rejecting brings the original paragraph
/// back, accepting gives what the same edit gives without review.
#[test]
fn a_recorded_link_edit_rejects_to_the_original_and_accepts_to_the_edit() {
    let doc = linked();
    let text_and_address = LinkEdit {
        text: Some("this page"),
        ..address(B)
    };
    let edits: [(&str, LinkScope, Option<LinkEdit<'_>>, String); 6] = [
        (
            "a new link",
            selection(&doc, 0, 3),
            Some(address(B)),
            format!("[See|-][See|+ L {B}] [the site|L {A}] now"),
        ),
        (
            "at the caret",
            caret(&doc, 16),
            Some(text_and_address),
            format!("See [the site|L {A}] now[this page|+ L {B}]"),
        ),
        (
            "a new address",
            caret(&doc, 6),
            Some(address(B)),
            format!("See [the site|- L {A}][the site|+ L {B}] now"),
        ),
        (
            "a new text",
            caret(&doc, 6),
            Some(text("this page")),
            format!("See [the site|- L {A}][this page|+ L {A}] now"),
        ),
        (
            "both",
            caret(&doc, 6),
            Some(text_and_address),
            format!("See [the site|- L {A}][this page|+ L {B}] now"),
        ),
        (
            "removed",
            caret(&doc, 6),
            None,
            format!("See [the site|- L {A}][the site|+] now"),
        ),
    ];
    for (what, scope, edit, recorded) in edits {
        let run = |review| match edit {
            Some(edit) => {
                let (doc, caret) = doc.try_set_link(&scope, edit, review).expect("a change");
                (doc, Some(caret))
            }
            None => doc.try_remove_links(&scope, review).expect("a change"),
        };
        let (tracked, caret) = run(Some(REVIEW));
        crate::check_text_offsets(&tracked).expect("sound offsets");
        assert_eq!(show(first(&tracked)), recorded, "{what}");
        let caret = caret.expect("the text is new").offset;
        let inserted = first(&tracked)
            .revisions
            .iter()
            .find(|r| r.kind == RevisionKind::Insert)
            .expect("an insertion");
        assert_eq!(caret, inserted.end, "{what}: the caret follows the new run");
        assert_eq!(
            (inserted.author.as_str(), inserted.date.as_str()),
            (REVIEW.author, REVIEW.date)
        );

        let rejected = tracked.resolve_all_revisions(false);
        assert_eq!(show(first(&rejected)), show(first(&doc)), "{what}");
        assert_eq!(first(&rejected).links(), first(&doc).links(), "{what}");
        let accepted = tracked.resolve_all_revisions(true);
        let (plain, _) = run(None);
        assert_eq!(show(first(&accepted)), show(first(&plain)), "{what}");
        assert_eq!(first(&accepted).spans, first(&plain).spans, "{what}");
        assert_eq!(first(&accepted).links(), first(&plain).links(), "{what}");
    }
}

/// The reviewer's own pending text is not marked deleted beside its copy.
#[test]
fn a_link_over_the_reviewers_own_insertion_stays_one_insertion() {
    let doc = tree(vec![para(&[("one ", SpanStyle::default(), "")])]);
    let doc = doc.tracked_insert_text(
        at(4),
        "two",
        REVIEW.author.to_owned(),
        REVIEW.date.to_owned(),
    );
    let (out, _) = doc
        .try_set_link(&selection(&doc, 4, 7), address(A), Some(REVIEW))
        .expect("a change");
    assert_eq!(show(first(&out)), format!("one [two|+ L {A}]"));
    let out = out.resolve_all_revisions(false);
    assert_eq!(show(first(&out)), "one ");
}

/// A picture cannot be repeated as an insertion: the link goes over it in
/// place and the new look of the text beside it is a recorded change.
#[test]
fn a_link_over_a_picture_is_made_in_place() {
    let mut p = para(&[("ab\u{FFFC}cd", SpanStyle::default(), "")]);
    p.inline_objects.push(InlineObject {
        at: 2,
        kind: InlineKind::Image {
            rel_id: "rId1".into(),
            width_emu: 914_400,
            height_emu: 914_400,
            media_key: None,
            framing: Default::default(),
        },
        anchor: None,
        source_xml: None,
        drawing: None,
        look: None,
    });
    let doc = tree(vec![p]);
    let scope = selection(&doc, 1, 6);
    assert_eq!(doc.link_text(&scope), None);
    let edit = LinkEdit {
        text: Some("no text over a picture"),
        ..address(A)
    };
    let (out, _) = set(&doc, &scope, edit);
    let shown = format!("a[b|L {A}][\u{FFFC}|{A}][c|L {A}]d");
    assert_eq!(show(first(&out)), shown);
    assert_eq!(first(&out).inline_objects, first(&doc).inline_objects);

    let (tracked, _) = doc
        .try_set_link(&scope, edit, Some(REVIEW))
        .expect("a change");
    assert_eq!(
        show(first(&tracked)),
        format!("a[b|~ L {A}][\u{FFFC}|{A}][c|~ L {A}]d")
    );
    let rejected = tracked.resolve_all_revisions(false);
    assert_eq!(
        show(first(&rejected)),
        format!("a[b\u{FFFC}c|{A}]d"),
        "the look is what review mode can record"
    );
}

/* ---- hidden text (issue #857) ---------------------------------------- */

/// `note Price`, the first word and its space hidden.
fn with_hidden_note(address: &str) -> DocumentTree {
    let hidden = SpanStyle {
        vanish: Some(true),
        ..Default::default()
    };
    tree(vec![para(&[
        ("note ", hidden, address),
        ("Price", bold(), address),
    ])])
}

/// A link put in beside hidden text shows, in the formatting of the text a
/// reader sees there: the caret at the start of the line stands behind the
/// hidden words.
#[test]
fn a_link_made_beside_hidden_text_shows() {
    let hidden = |doc: &DocumentTree| doc.hidden_text().ranges(first(doc));
    let doc = with_hidden_note("");
    assert_eq!(hidden(&doc), [(0, 5)]);
    let new = LinkEdit {
        text: Some("x"),
        ..address(A)
    };
    for review in [None, Some(REVIEW)] {
        let (out, _) = doc
            .try_set_link(&caret(&doc, 5), new, review)
            .expect("a change");
        let p = first(&out);
        assert_eq!(p.text, "note xPrice", "{review:?}");
        assert_eq!(hidden(&out), [(0, 5)], "{review:?}");
        let style = p.style_at(5);
        assert_eq!(style.bold, Some(true), "{review:?}: as the visible text");
        assert_eq!(style.char_style.as_deref(), Some("Hyperlink"));
        assert_eq!(p.links()[0].address, A);
        assert_eq!((p.links()[0].start, p.links()[0].end), (5, 6));
    }
}

/// Hidden words of a link are no display text to edit: the dialog does not
/// show them and a new text does not take them away; a new address reaches
/// them all the same.
#[test]
fn hidden_words_of_a_link_are_not_its_display_text() {
    let doc = with_hidden_note(A);
    let link = caret(&doc, 7);
    assert_eq!(doc.link_text(&link), None);
    assert_eq!(doc.link_text(&selection(&doc, 0, 10)), None);
    assert!(doc.try_set_link(&link, text("Cost"), None).is_none());
    let edit = LinkEdit {
        text: Some("Cost"),
        ..address(B)
    };
    for review in [None, Some(REVIEW)] {
        let (out, _) = doc.try_set_link(&link, edit, review).expect("a change");
        let out = out.resolve_all_revisions(true);
        let p = first(&out);
        assert_eq!(p.text, "note Price", "{review:?}");
        assert_eq!(out.hidden_text().ranges(p), [(0, 5)], "{review:?}");
        assert_eq!(p.links().len(), 1, "{review:?}");
        assert_eq!(p.links()[0].address, B, "{review:?}");
    }
    let plain = with_hidden_note("");
    assert_eq!(
        plain.link_text(&selection(&plain, 5, 10)).as_deref(),
        Some("Price"),
        "nothing hidden in it"
    );
}

/* ---- text beside a link ---------------------------------------------- */

/// Typed text at either end of a link is outside it and does not look like
/// it; inside it is part of it. Google Docs does the same at the end, Word
/// joins there.
#[test]
fn typed_text_at_the_ends_of_a_link_is_plain_text() {
    let doc = tree(vec![para(&[
        ("See ", SpanStyle::default(), ""),
        ("the site", dressed(1, true), A),
        (" now", SpanStyle::default(), ""),
    ])]);
    let typed = |doc: &DocumentTree, offset| show(first(&doc.insert_text(at(offset), "X")));
    assert_eq!(
        typed(&doc, 12),
        format!("See [the site|b L {A}][X|b] now"),
        "bold is the text's own"
    );
    assert_eq!(typed(&doc, 4), format!("See X[the site|b L {A}] now"));
    assert_eq!(typed(&doc, 8), format!("See [the Xsite|b L {A}] now"));

    /* A link at the paragraph start: the donor is the character after. */
    let alone = tree(vec![para(&[("site", dressed(1, false), A)])]);
    assert_eq!(typed(&alone, 0), format!("X[site|L {A}]"));
    assert_eq!(typed(&alone, 4), format!("[site|L {A}]X"));
    assert_eq!(alone.typing_style_at(&at(4)), SpanStyle::default());

    /* The look written on the run (Google Docs), and a field. */
    let google = tree(vec![para(&[("site", painted(), A)])]);
    assert_eq!(typed(&google, 4), format!("[site|c u {A}]X"));
    let field = field_linked(r#"HYPERLINK "https://a.example/""#);
    assert_eq!(typed(&field, 12), format!("See [the site|L {A}]X now"));

    /* Text in the style that is no link keeps it. */
    let quoted = tree(vec![para(&[("site", dressed(1, false), "")])]);
    assert_eq!(typed(&quoted, 4), "[siteX|L]");
}

/// Enter at the end of a paragraph that ends in a link: the new paragraph
/// types plain text (it used to go on in blue).
#[test]
fn a_paragraph_after_a_link_does_not_type_in_its_look() {
    let doc = tree(vec![para(&[("site", dressed(1, true), A)])]);
    let out = doc.split_paragraph(at(4));
    let next = LogicalPos::new(BlockPath::top(1), 0);
    assert_eq!(out.typing_style_at(&next), bold());
    let out = doc.tracked_split_paragraph(at(0), REVIEW.author, REVIEW.date);
    assert_eq!(out.typing_style_at(&at(0)), bold(), "the paragraph above");
}

/// A link inserted into an empty paragraph does not dress its mark.
#[test]
fn the_mark_of_a_paragraph_is_never_dressed_as_a_link() {
    let doc = tree(vec![Paragraph {
        mark_style: Some(Box::new(bold())),
        ..Default::default()
    }]);
    let (out, _) = set(&doc, &caret(&doc, 0), address(A));
    let out = out.mark_follows_text(&BlockPath::top(0), None);
    assert_eq!(show(first(&out)), format!("[{A}|b L {A}]"));
    assert_eq!(first(&out).mark_style.as_deref(), Some(&bold()));
}

/// A row added under a cell that ends in a link types plain text.
#[test]
fn a_new_table_row_does_not_type_in_the_look_of_the_link_above() {
    let doc = tree(vec![Paragraph::default()]).insert_table(BlockPath::top(1), 1, 1);
    let cell = |row| BlockPath {
        steps: vec![
            PathStep::Block(1),
            PathStep::Cell { row, col: 0 },
            PathStep::Block(0),
        ],
    };
    let scope = doc.link_scope(Some(&LogicalPos::new(cell(0), 0)), &[]);
    let (doc, _) = doc
        .try_set_link(&scope.expect("a scope"), address(A), None)
        .expect("a change");
    let linked = doc.paragraph_at_path(&cell(0)).expect("the cell");
    assert_eq!(show(linked), format!("[{A}|L {A}]"));
    let doc = doc.insert_row(BlockPath::top(1), 1);
    let style = doc.typing_style_at(&LogicalPos::new(cell(1), 0));
    assert_eq!(style, SpanStyle::default());
}

/* ---- places in the document ------------------------------------------ */

/// A link to a heading needs a bookmark there: a hidden one the heading has
/// is used, the table of contents' is not (rebuilding the table drops it),
/// else Word's `_Hlk…` is made, unique across the document.
#[test]
fn a_heading_gets_a_bookmark_a_link_can_point_at() {
    let heading = |names: &[&str]| Paragraph {
        text: "Scope".into(),
        bookmarks: names
            .iter()
            .map(|n| Bookmark {
                name: (*n).into(),
                id: None,
            })
            .collect(),
        ..Default::default()
    };
    let doc = tree(vec![
        heading(&["_Toc123", "_GoBack", "Mine"]),
        heading(&["_Ref77"]),
        heading(&["_HLK100000000"]),
    ]);
    let (same, name) = doc
        .with_place_bookmark(&BlockPath::top(1))
        .expect("a place");
    assert_eq!(name, "_Ref77");
    let names = |doc: &DocumentTree, n| doc.nth_paragraph(n).expect("one").bookmarks.len();
    assert_eq!(names(&same, 1), 1, "nothing new there");
    let (out, name) = doc
        .with_place_bookmark(&BlockPath::top(0))
        .expect("a place");
    assert_eq!(name, "_Hlk100000001", "names differ in more than case");
    assert_eq!(out.anchor_place(&name).map(|(_, b)| b.start), Some(at(0)));
    /* The next link to the same heading finds it. */
    let (again, second) = out
        .with_place_bookmark(&BlockPath::top(0))
        .expect("a place");
    assert_eq!(second, name);
    assert_eq!(names(&again, 0), 4);
    assert!(doc.with_place_bookmark(&BlockPath::top(9)).is_none());
}

/// Where a link's place is: names match exactly first, then in any case;
/// `_top` is the document's start; a bookmark of a note is in the note.
#[test]
fn a_place_is_found_by_its_bookmark() {
    let marked = |text: &str, name: &str| Paragraph {
        text: text.into(),
        bookmarks: vec![Bookmark {
            name: name.into(),
            id: None,
        }],
        ..Default::default()
    };
    let mut host = para(&[("ab\u{FFFC}", SpanStyle::default(), "")]);
    host.inline_objects.push(InlineObject {
        at: 2,
        kind: InlineKind::FootnoteRef {
            id: 5,
            custom_mark_follows: false,
        },
        anchor: None,
        source_xml: None,
        drawing: None,
        look: None,
    });
    let mut doc = tree(vec![marked("One", "budget"), marked("Two", "Budget"), host]);
    doc.footnote_stories.insert(
        5,
        NoteStory {
            id: 5,
            kind: NoteKind::Footnote,
            note_type: NoteType::Normal,
            body: vec![Block::Paragraph(marked("note", "InNote"))],
            source_xml: None,
            dirty: false,
        },
    );
    let place = |name: &str| {
        let (story, mark) = doc.anchor_place(name)?;
        Some((story.is_body(), mark.start))
    };
    let top = |block, offset| Some((true, LogicalPos::new(BlockPath::top(block), offset)));
    assert_eq!(place("Budget"), top(1, 0));
    assert_eq!(place("budget"), top(0, 0));
    assert_eq!(place("BUDGET"), top(0, 0), "in any case, the first");
    assert_eq!(place("InNote"), Some((false, at(0))));
    assert_eq!(place("_top"), top(0, 0));
    assert_eq!(place("gone"), None);
    let title = |name: &str| {
        let (story, mark) = doc.anchor_place(name)?;
        doc.place_title(&story, &mark.start)
    };
    assert_eq!(title("budget").as_deref(), Some("One"));
    assert_eq!(title("InNote").as_deref(), Some("note"));

    /* A link says the name as the bookmark does. */
    let spelled = |name: &str| doc.anchor_place(name).map(|(_, mark)| mark.name);
    assert_eq!(spelled("Budget").as_deref(), Some("Budget"));
    assert_eq!(spelled("BUDGET").as_deref(), Some("budget"));
    assert_eq!(spelled("innote").as_deref(), Some("InNote"));
    assert_eq!(spelled("gone"), None);
}

/// A copy writes every link with its full address: a field's too, and the
/// `#part` Word keeps beside the relationship. An unsafe one stays text.
#[test]
fn a_copy_carries_every_link_with_its_full_address() {
    let copy = |doc: &DocumentTree| {
        let blocks: Vec<Block> = doc.blocks.iter().cloned().collect();
        crate::html::to_clipboard_html(&blocks, doc).html
    };
    for (code, href) in [
        (r#" HYPERLINK "https://a.example/" "#, A.to_string()),
        (r#" HYPERLINK \l "_Toc1" "#, "#_Toc1".to_string()),
        (
            r#"HYPERLINK "https://a.example/" \l "part""#,
            format!("{A}#part"),
        ),
    ] {
        let html = copy(&field_linked(code));
        assert_eq!(html.matches("<a ").count(), 1, "{code}: {html}");
        assert!(html.contains(&format!("<a href=\"{href}\"")), "{html}");
        /* A browser completes a relative one with the page it copies from:
        that one rides along as it is. */
        let own = format!("data-nge-href=\"{href}\"");
        assert_eq!(html.contains(&own), !href.contains(':'), "{html}");
    }
    let html = copy(&field_linked(r#"HYPERLINK "javascript:alert(1)""#));
    assert!(html.contains("the site") && !html.contains("<a "), "{html}");

    let mut p = para(&[("the part", SpanStyle::default(), A)]);
    p.hyperlinks[0].attrs.push(attr("w:anchor", "part"));
    let html = copy(&tree(vec![p]));
    assert!(html.contains(&format!("<a href=\"{A}#part\"")), "{html}");
}

/// Only an absolute address with a known scheme is ever opened.
#[test]
fn only_absolute_addresses_with_a_known_scheme_are_opened() {
    for ok in [
        A,
        "HTTP://x.example",
        "mailto:a@b.example",
        "tel:+49",
        "ftp://x/y",
    ] {
        assert_eq!(openable_url(ok), Some(ok));
    }
    for bad in [
        "",
        "#place",
        "page.html",
        "/admin",
        "//evil.example",
        "?q=a:b",
        "dir/a:b",
        "javascript:alert(1)",
        "java\nscript:alert(1)",
        "file:///etc/passwd",
        "data:text/html,x",
        "vbscript:x",
    ] {
        assert_eq!(openable_url(bad), None, "{bad:?}");
    }
}
