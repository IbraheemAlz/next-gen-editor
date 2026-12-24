//! Issue #845 — the text matcher and the search over a document.

use super::*;
use crate::fields::FieldEnv;
use crate::find::{FindPosition, FindQuery, FindResults, FindView, Finder, Reader};
use crate::{StoryRef, StoryRoot};

fn para(text: &str) -> Paragraph {
    Paragraph {
        text: text.into(),
        ..Default::default()
    }
}

fn block(text: &str) -> Block {
    Block::Paragraph(para(text))
}

fn table(cells: Vec<Vec<Block>>) -> Block {
    Block::Table(Table {
        grid: vec![1000; cells.len()],
        rows: vec![TableRow {
            cells: cells
                .into_iter()
                .map(|blocks| TableCell {
                    blocks,
                    ..Default::default()
                })
                .collect(),
            ..Default::default()
        }]
        .into(),
        ..Default::default()
    })
}

fn q(text: &str) -> FindQuery {
    FindQuery {
        text: text.into(),
        ..Default::default()
    }
}

fn case(text: &str) -> FindQuery {
    FindQuery {
        match_case: true,
        ..q(text)
    }
}

fn whole(text: &str) -> FindQuery {
    FindQuery {
        whole_words: true,
        ..q(text)
    }
}

fn harakat(text: &str) -> FindQuery {
    FindQuery {
        match_harakat: true,
        ..q(text)
    }
}

fn same(text: &str) -> FindQuery {
    FindQuery {
        same_letters: true,
        ..q(text)
    }
}

fn find(doc: &DocumentTree, query: &FindQuery) -> FindResults {
    doc.find_all(query, &FindView::default())
}

/// The text each match of `query` covers in one paragraph.
fn in_para(p: &Paragraph, query: &FindQuery) -> Vec<String> {
    let doc = DocumentTree::from_blocks(vec![Block::Paragraph(p.clone())]);
    let r = find(&doc, query);
    r.matches
        .iter()
        .map(|m| p.text[m.start as usize..m.end as usize].to_string())
        .collect()
}

fn hits(text: &str, query: &FindQuery) -> Vec<String> {
    in_para(&para(text), query)
}

fn count(text: &str, query: &FindQuery) -> usize {
    hits(text, query).len()
}

/* ---- case ---- */

#[test]
fn a_plain_search_ignores_case_and_finds_parts_of_words() {
    let text = "zcat zCat ZCAT conzcat zcats";
    assert_eq!(
        hits(text, &q("zcat")),
        ["zcat", "zCat", "ZCAT", "zcat", "zcat"]
    );
    assert_eq!(
        count(text, &q("ZCaT")),
        5,
        "the query's own case is no rule"
    );
    assert_eq!(hits(text, &case("zCat")), ["zCat"]);
}

#[test]
fn case_folding_is_unicode_wide() {
    assert_eq!(hits("Straße STRASSE strasse", &q("straße")).len(), 3);
    assert_eq!(hits("Straße STRASSE", &q("STRASSE")).len(), 2);
    assert_eq!(
        hits("ΟΔΟΣ οδος οδοσ", &q("οδός")).len(),
        0,
        "an accent counts"
    );
    assert_eq!(hits("ΟΔΟΣ οδος οδοσ", &q("οδος")).len(), 3);
    assert_eq!(hits("МОСКВА Москва", &q("москва")).len(), 2);
    assert_eq!(hits("İstanbul ISTANBUL istanbul", &q("istanbul")).len(), 3);
    assert_eq!(
        hits("ısı", &q("isi")).len(),
        0,
        "the dotless i is its own letter"
    );
    assert_eq!(hits("ẞ", &q("ss")), ["ẞ"]);
    assert_eq!(count("Straße", &case("STRASSE")), 0);
}

#[test]
fn half_of_a_letter_is_never_matched() {
    assert_eq!(count("Straße", &q("stras")), 0, "half of ß");
    assert_eq!(count("ß", &q("s")), 0);
    assert_eq!(count("한글", &q("하")), 0, "a syllable is one letter");
    assert_eq!(hits("한글", &q("한")), ["한"]);
    assert_eq!(count("👨‍👩‍👧", &q("👨")), 0, "one emoji of a family");
    assert_eq!(hits("👨‍👩‍👧", &q("👨‍👩‍👧")), ["👨‍👩‍👧"]);
    assert_eq!(count("👍🏽", &q("👍")), 0, "a skin tone is part of the sign");
    assert_eq!(
        count("\u{FEFB}", &q("ل")),
        0,
        "half of the lam-alef character"
    );
    assert_eq!(hits("\u{FEFB}", &q("لا")), ["\u{FEFB}"]);
}

/* ---- accents and spellings ---- */

#[test]
fn accents_count_and_two_spellings_of_a_letter_are_one() {
    assert_eq!(count("café", &q("cafe")), 0);
    assert_eq!(count("cafe\u{301}", &q("cafe")), 0, "decomposed too");
    assert_eq!(hits("café cafe\u{301} CAFÉ", &q("café")).len(), 3);
    assert_eq!(hits("café cafe\u{301}", &q("cafe\u{301}")).len(), 2);
    assert_eq!(hits("café", &q("caf")), ["caf"]);
    /* Marks typed in another order. */
    assert_eq!(count("a\u{301}\u{327}", &q("a\u{327}\u{301}")), 1);
    assert_eq!(hits("e\u{301}", &case("é")), ["e\u{301}"], "with case too");
}

#[test]
fn ligatures_spaces_quotes_and_hyphens_match_their_plain_spelling() {
    assert_eq!(hits("oﬃce", &q("office")), ["oﬃce"]);
    assert_eq!(count("oﬃce", &q("off")), 0, "part of the ligature");
    assert_eq!(count("10\u{A0}km 10\u{202F}km", &q("10 km")), 2);
    assert_eq!(count("“don’t”", &q("\"don't\"")), 1);
    assert_eq!(count("e\u{2011}mail", &q("e-mail")), 1);
    assert_eq!(
        hits("co\u{AD}operate", &q("cooperate")),
        ["co\u{AD}operate"]
    );
    assert_eq!(count("a\u{2014}b", &q("a-b")), 0, "a dash is not a hyphen");
}

/* ---- Arabic ---- */

#[test]
fn the_kashida_never_counts() {
    assert_eq!(hits("كتـاب والكتـــاب", &q("كتاب")), ["كتـاب", "كتـــاب"]);
    assert_eq!(hits("كتاب", &q("كتـاب")), ["كتاب"]);
    assert_eq!(hits("كتاب الكتاب", &q("كتاب")), ["كتاب", "كتاب"]);
    /* A kashida stretches the letter before it: the match takes it along,
    and a word that begins with one begins at its first letter. */
    assert_eq!(hits("كتابــ ـها", &q("كتاب")), ["كتابــ"]);
    assert_eq!(hits("ـها", &q("ها")), ["ها"]);
    assert_eq!(hits("1445 هـ", &q("ه")), ["هـ"]);
}

#[test]
fn a_query_of_kashidas_finds_kashidas_and_never_a_marked_one() {
    assert_eq!(hits("كتـــاب", &q("ـ")), ["ـ", "ـ", "ـ"]);
    assert_eq!(hits("كتـــاب", &q("ــ")), ["ــ"]);
    assert_eq!(
        hits("كتـَـاب", &q("ـ")),
        ["ـ"],
        "removing kashidas must never take a haraka along"
    );
}

#[test]
fn harakat_count_only_when_asked() {
    assert_eq!(hits("كِتَاب كتاب", &q("كتاب")), ["كِتَاب", "كتاب"]);
    assert_eq!(hits("كِتَاب كتاب", &q("كِتَابٌ")).len(), 2);
    assert_eq!(hits("كِتَاب كتاب", &harakat("كتاب")), ["كتاب"]);
    assert_eq!(hits("كِتَاب كتاب", &harakat("كِتَاب")), ["كِتَاب"]);
    assert_eq!(count("هٰذا", &q("هذا")), 1, "the superscript alef");
    /* Shadda and fatha in either order. */
    assert_eq!(count("مدرّ\u{64E}س", &harakat("مدر\u{64E}\u{651}س")), 1);
    /* A haraka drawn on the kashida belongs to the letter before it. */
    assert_eq!(hits("كتـَاب", &harakat("كتَاب")), ["كتـَاب"]);
    assert_eq!(count("كتـَاب", &harakat("كت")), 0);
    assert_eq!(count("שָׁלוֹם", &q("שלום")), 1, "Hebrew points");
}

#[test]
fn alef_ya_and_ta_forms_are_letters_of_their_own_unless_asked() {
    assert_eq!(count("أحمد", &q("احمد")), 0);
    assert_eq!(count("أحمد ا\u{654}حمد", &q("أحمد")), 2, "two spellings");
    assert_eq!(count("أحمد إحمد آحمد ٱحمد", &same("احمد")), 4);
    assert_eq!(count("احمد", &same("أحمد")), 1);
    assert_eq!(count("مصطفى", &q("مصطفي")), 0);
    assert_eq!(count("مصطفى", &same("مصطفي")), 1);
    assert_eq!(count("مدرسة", &q("مدرسه")), 0);
    assert_eq!(count("مدرسة", &same("مدرسه")), 1);
    assert_eq!(count("مسؤول", &same("مسوول")), 1);
    /* A maddah over another letter is a reading mark, not a letter. */
    assert_eq!(count("الٓمٓ", &q("الم")), 1);
    assert_eq!(count("آ", &q("ا")), 0);
}

#[test]
fn presentation_forms_match_the_letters_they_draw() {
    /* "كتاب" as a PDF gives it: initial kaf, medial teh, final alef,
    isolated beh. */
    assert_eq!(count("\u{FEDB}\u{FE98}\u{FE8E}\u{FE8F}", &q("كتاب")), 1);
    assert_eq!(count("\u{FDF2}", &q("الله")), 1);
    assert_eq!(count("سلام", &q("لا")), 1, "lam and alef are two letters");
}

#[test]
fn a_match_ends_with_its_whole_letters() {
    /* The fatha after the last letter comes along; the next word stays. */
    assert_eq!(hits("كتبَ الولد", &q("كتب")), ["كتبَ"]);
    assert_eq!(hits("a\u{200D}b", &q("a")), ["a\u{200D}"]);
}

/* ---- whole words ---- */

#[test]
fn whole_words_go_by_the_engines_word_rule() {
    assert_eq!(hits("zcat conzcat zcats zcat.", &whole("zcat")).len(), 2);
    assert_eq!(count("كتاب الكتاب وكتاب", &whole("كتاب")), 1);
    assert_eq!(count("كِتَابٌ، كتـاب", &whole("كتاب")), 2);
    assert_eq!(count("don't", &whole("don")), 0, "one word");
    assert_eq!(count("123.45", &whole("123")), 1, "a full stop ends a word");
    assert_eq!(count("C++ code", &whole("C++")), 1);
    assert_eq!(count("one two three", &whole("one two")), 1);
    assert_eq!(count("one twofold", &whole("one two")), 0);
    /* Direction marks around the word are not letters of it. */
    assert_eq!(count("\u{200F}كتاب\u{200F} x", &whole("كتاب")), 1);
    assert_eq!(
        count("ـكتابـ", &whole("كتاب")),
        1,
        "stretched on both sides"
    );
}

/* ---- breaks, runs and walls ---- */

#[test]
fn a_match_crosses_formatting_runs() {
    let mut p = para("hello world");
    p = p.apply_style(
        3,
        8,
        SpanStyle {
            bold: Some(true),
            ..Default::default()
        },
    );
    assert_eq!(p.spans.len(), 1);
    assert_eq!(in_para(&p, &q("lo wo")), ["lo wo"]);
}

#[test]
fn a_line_break_is_the_space_between_two_words() {
    assert_eq!(hits("foo\u{2028}bar", &q("foo bar")), ["foo\u{2028}bar"]);
    assert_eq!(
        hits("foo \u{2028} bar", &q("foo bar")),
        ["foo \u{2028} bar"]
    );
    assert_eq!(hits("a b\u{2028}c", &q("a b c")), ["a b\u{2028}c"]);
    assert_eq!(hits("foo\rbar", &q("foo bar")), ["foo\rbar"]);
    /* Never a space at the edge: replacing spaces must not join lines. */
    assert_eq!(count("foo\u{2028}bar", &q(" ")), 0);
    assert_eq!(count("foo\u{2028}bar", &q("foo ")), 0);
    assert_eq!(hits("foo \u{2028}bar", &q("foo ")), ["foo "]);
    assert_eq!(count("foo\u{2028}bar", &q("foobar")), 0);
    assert_eq!(count("x\u{2028}a\u{2028}b", &q(" a b")), 0);
    assert_eq!(count("a\u{2028}b\u{2028}x", &q("a b ")), 0);
    assert_eq!(count("x a\u{2028}b y", &q(" a b ")), 1);
    assert_eq!(
        count("foo\u{C}bar", &q("foo bar")),
        0,
        "a page break is a wall"
    );
    /* Both readings, left to right, never overlapping. */
    assert_eq!(
        hits("a a\u{2028}a a", &q("a a")),
        ["a a", "a a"],
        "the first from the left wins"
    );
    assert_eq!(hits("a\u{2028}a a", &q("a a")), ["a\u{2028}a"]);
}

#[test]
fn two_spaces_are_not_one() {
    assert_eq!(count("a  b", &q("a b")), 0);
    assert_eq!(count("a  b", &q("a  b")), 1);
    assert_eq!(count("a  b", &q("  ")), 1);
    assert_eq!(count("a\tb", &q("a b")), 0, "a tab is no space");
    assert_eq!(count("a\tb", &q("a\tb")), 1);
}

#[test]
fn no_match_contains_an_object_or_a_live_field() {
    let mut p = para("one\u{FFFC}two");
    p.inline_objects.push(InlineObject {
        at: 3,
        kind: InlineKind::FootnoteRef {
            id: 1,
            custom_mark_follows: false,
        },
        anchor: None,
        source_xml: None,
        drawing: None,
        look: None,
    });
    assert_eq!(in_para(&p, &q("onetwo")).len(), 0);
    assert_eq!(in_para(&p, &q("one")), ["one"]);

    let field = |instruction: &str| Field {
        start: 5,
        end: 7,
        instruction: instruction.into(),
        span: None,
        source: None,
    };
    let mut p = para("page 12 of 12");
    p.fields = vec![field("PAGE")];
    assert_eq!(in_para(&p, &q("12")), ["12"], "only the typed one");
    assert_eq!(in_para(&p, &q("page 12")).len(), 0);
    /* A cross reference shows its stored text. */
    p.fields = vec![field("REF x")];
    assert_eq!(in_para(&p, &q("page 12")), ["page 12"]);
    /* A live date shows something else than the file holds. */
    p.fields = vec![field("AUTHOR")];
    let doc = DocumentTree::from_blocks(vec![Block::Paragraph(p.clone())]);
    let author = |name: &str| FindView {
        field_codes: false,
        env: FieldEnv {
            author: Some(name.into()),
            ..Default::default()
        },
    };
    let n = |view: &FindView| doc.find_all(&q("page 12"), view).matches.len();
    assert_eq!(n(&author("12")), 1);
    assert_eq!(n(&author("Nobody")), 0);
    /* The field codes are shown instead of any result. */
    p.fields = vec![field("REF x")];
    let codes = FindView {
        field_codes: true,
        ..Default::default()
    };
    let doc = DocumentTree::from_blocks(vec![Block::Paragraph(p)]);
    assert_eq!(doc.find_all(&q("page 12"), &codes).matches.len(), 0);
    assert_eq!(doc.find_all(&q("page"), &codes).matches.len(), 1);
}

#[test]
fn todays_date_is_found_in_the_language_it_shows() {
    let env = FieldEnv {
        date: Some((2026, 12, 24)),
        ..Default::default()
    };
    let instruction = "DATE \\@ \"d MMMM yyyy\"";
    let date = |start, end| Field {
        start,
        end,
        instruction: instruction.into(),
        span: None,
        source: None,
    };
    let shown = date(0, 1)
        .evaluate_in(&env.with_language(DateLanguage::for_tag("ar-SA")))
        .expect("a date");
    let lead = "الرياض في ";
    let mut p = para(&format!("{lead}{shown}"));
    p.fields = vec![date(lead.len() as u32, p.text.len() as u32)];
    let month = shown.split(' ').nth(1).expect("a month").to_string();
    assert!(!month.is_ascii(), "{month:?} is spelled in Arabic");
    let doc = DocumentTree::from_blocks(vec![Block::Paragraph(p)]);
    let n = |date| {
        let view = FindView {
            field_codes: false,
            env: FieldEnv {
                date: Some(date),
                ..env.clone()
            },
        };
        doc.find_all(&q(&month), &view).matches.len()
    };
    assert_eq!(n((2026, 12, 24)), 1);
    assert_eq!(n((2027, 1, 2)), 0, "the screen shows another month by then");
}

/* ---- tracked changes ---- */

fn revision(kind: RevisionKind, start: u32, end: u32) -> Revision {
    Revision {
        start,
        end,
        kind,
        author: "A".into(),
        date: "2026-12-24T00:00:00Z".into(),
        id: None,
        prev_attrs: None,
        move_name: None,
    }
}

#[test]
fn deleted_text_is_not_there() {
    /* z[del c][ins k]at */
    let mut p = para("zckat zcat");
    p.revisions = vec![
        revision(RevisionKind::Delete, 1, 2),
        revision(RevisionKind::Insert, 2, 3),
    ];
    assert_eq!(
        in_para(&p, &q("zcat")),
        ["zcat"],
        "only the one still there"
    );
    assert_eq!(
        in_para(&p, &q("zkat")),
        ["zckat"],
        "read across the deletion"
    );
    assert_eq!(in_para(&p, &whole("zkat")), ["zckat"]);
    assert_eq!(in_para(&p, &q("c")), ["c"]);

    let mut p = para("old new");
    p.revisions = vec![revision(RevisionKind::MoveFrom, 0, 3)];
    assert_eq!(in_para(&p, &q("old")).len(), 0, "moved away");
    p.revisions = vec![revision(RevisionKind::Delete, 0, 7)];
    assert_eq!(in_para(&p, &q("new")).len(), 0, "all of it deleted");
    /* A match beside deleted text does not take it along. */
    let mut p = para("one two three");
    p.revisions = vec![revision(RevisionKind::Delete, 4, 8)];
    assert_eq!(in_para(&p, &q("one")), ["one"]);
    assert_eq!(in_para(&p, &q("three")), ["three"]);
    assert_eq!(in_para(&p, &q("one three")), ["one two three"]);
    /* A deleted accent: the letter is found, whole. */
    let mut p = para("cafe\u{301}!");
    p.revisions = vec![revision(RevisionKind::Delete, 4, 6)];
    assert_eq!(in_para(&p, &q("cafe")), ["cafe\u{301}"]);
}

/* ---- the document ---- */

fn note(doc: &mut DocumentTree, kind: NoteKind, id: u32, text: &str) {
    let stories = match kind {
        NoteKind::Footnote => &mut doc.footnote_stories,
        NoteKind::Endnote => &mut doc.endnote_stories,
    };
    if let Some(story) = stories.get_mut(&(id as i32)) {
        story.body = vec![block(text)];
    }
}

/// "cat" once in every place text can stand.
fn everywhere() -> DocumentTree {
    let top = DocumentTree::from_blocks(vec![
        block("cat one"),
        table(vec![
            vec![block("cat two"), table(vec![vec![block("cat three")]])],
            vec![block("cat four")],
        ]),
        block("cat five, cat seven"),
        block("cat eight"),
    ]);
    /* A text box anchored between "five," and "cat seven". */
    let (doc, host, at) =
        top.insert_text_box_at(LogicalPos::new(BlockPath::top(2), 10), 914_400, 914_400);
    let doc = doc.with_updated_text_box(&host, at, vec![block("cat six")]);
    let (doc, end) = doc.insert_note_at(LogicalPos::new(BlockPath::top(0), 7), NoteKind::Endnote);
    let (doc, second) =
        doc.insert_note_at(LogicalPos::new(BlockPath::top(3), 9), NoteKind::Footnote);
    let (mut doc, first) =
        doc.insert_note_at(LogicalPos::new(BlockPath::top(0), 7), NoteKind::Footnote);
    note(&mut doc, NoteKind::Endnote, end, "cat endnote");
    note(&mut doc, NoteKind::Footnote, second, "cat second footnote");
    note(&mut doc, NoteKind::Footnote, first, "cat first footnote");
    doc.headers
        .insert("h1".into(), vec![table(vec![vec![block("cat header")]])]);
    doc.headers.insert("h2".into(), vec![block("cat unused")]);
    doc.footers.insert("f1".into(), vec![block("cat footer")]);
    doc.body_section.header_refs.default = Some("h1".into());
    doc.body_section.footer_refs.default = Some("f1".into());
    doc
}

fn texts(doc: &DocumentTree, r: &FindResults) -> Vec<String> {
    (0..r.matches.len())
        .map(|i| {
            let (story, path, m) = r.place(i).expect("a match has a place");
            let tree = doc.story_tree(story).expect("the story");
            let p = tree.paragraph_at_path(path).expect("the paragraph");
            p.text[m.start as usize..].replace('\u{FFFC}', "")
        })
        .collect()
}

#[test]
fn every_story_is_searched_in_order() {
    let doc = everywhere();
    let r = find(&doc, &q("cat"));
    assert_eq!(
        texts(&doc, &r),
        [
            "cat one",
            "cat two",
            "cat three",
            "cat four",
            "cat five, cat seven",
            "cat six",
            "cat seven",
            "cat eight",
            "cat header",
            "cat footer",
            "cat first footnote",
            "cat second footnote",
            "cat endnote",
        ],
        "the body with its cells and boxes in place, then what surrounds it"
    );
}

#[test]
fn two_boxes_of_one_paragraph_are_searched_where_they_stand() {
    let doc = DocumentTree::from_blocks(vec![block("cat a, cat b")]);
    let boxed = |doc: &DocumentTree, at, text: &str| {
        let at = LogicalPos::new(BlockPath::top(0), at);
        let (doc, host, at) = doc.insert_text_box_at(at, 914_400, 914_400);
        doc.with_updated_text_box(&host, at, vec![block(text)])
    };
    let doc = boxed(&boxed(&doc, 12, "cat last"), 5, "cat middle");
    let r = find(&doc, &q("cat"));
    let stories: Vec<usize> = (0..r.matches.len())
        .map(|i| r.place(i).expect("a place").0.boxes.len())
        .collect();
    assert_eq!(stories, [0, 1, 0, 1]);
    assert_eq!(texts(&doc, &r)[1], "cat middle");
    assert_eq!(texts(&doc, &r)[3], "cat last");
    /* The model may hold them in any order. */
    let mut doc = doc;
    if let Some(Block::Paragraph(p)) = doc.blocks.get_mut(0) {
        p.inline_objects.reverse();
    }
    let r = find(&doc, &q("cat"));
    assert_eq!(texts(&doc, &r)[1], "cat middle");
}

#[test]
fn a_part_no_page_shows_and_a_covered_cell_are_not_searched() {
    let mut doc = everywhere();
    let n = |doc: &DocumentTree| find(doc, &q("cat")).matches.len();
    assert_eq!(n(&doc), 13);
    doc.body_section.header_refs.first = Some("h2".into());
    assert_eq!(n(&doc), 13, "a first-page header without a title page");
    doc.body_section.title_pg = true;
    assert_eq!(n(&doc), 14, "and with one");

    let covered = DocumentTree::from_blocks(vec![Block::Table(Table {
        grid: vec![1000],
        rows: [VMergeRole::Restart, VMergeRole::Continue]
            .into_iter()
            .map(|v_merge| TableRow {
                cells: vec![TableCell {
                    props: CellProperties {
                        v_merge,
                        ..Default::default()
                    },
                    blocks: vec![block("cat")],
                    ..Default::default()
                }],
                ..Default::default()
            })
            .collect(),
        ..Default::default()
    })]);
    assert_eq!(n(&covered), 1);
}

#[test]
fn a_header_shared_by_two_sections_is_searched_once() {
    let mut doc = DocumentTree::from_blocks(vec![block("one"), block("two")]);
    doc.headers.insert("h1".into(), vec![block("cat header")]);
    let section = SectionProps {
        header_refs: HeaderFooterRefs {
            default: Some("h1".into()),
            ..Default::default()
        },
        ..Default::default()
    };
    if let Some(Block::Paragraph(p)) = doc.blocks.get_mut(0) {
        p.section_end = Some(Box::new(section.clone()));
    }
    doc.body_section = section;
    assert_eq!(doc.effective_sections().len(), 2);
    assert_eq!(find(&doc, &q("cat")).matches.len(), 1);
}

fn at(story: StoryRef, path: BlockPath, offset: u32) -> FindPosition {
    FindPosition {
        story,
        path,
        offset,
    }
}

#[test]
fn the_first_match_from_a_position_counts_the_whole_document() {
    let doc = everywhere();
    let r = find(&doc, &q("cat"));
    let all = texts(&doc, &r);
    let from = |story: StoryRef, path: BlockPath, offset: u32| {
        all.get(r.first_from(&at(story, path, offset)))
            .map_or("none", String::as_str)
    };
    let body = StoryRef::body;
    assert_eq!(from(body(), BlockPath::top(0), 0), "cat one");
    assert_eq!(from(body(), BlockPath::top(0), 1), "cat two");
    assert_eq!(
        from(body(), BlockPath::top(2), 1),
        "cat six",
        "the box next"
    );
    assert_eq!(from(body(), BlockPath::top(2), 13), "cat seven");
    assert_eq!(from(body(), BlockPath::top(3), 5), "cat header");
    let in_box = StoryRef {
        root: StoryRoot::Body,
        boxes: vec![(BlockPath::top(2), 10)],
    };
    assert_eq!(from(in_box.clone(), BlockPath::top(0), 0), "cat six");
    assert_eq!(from(in_box, BlockPath::top(0), 1), "cat seven");
    let endnotes = r.roots.last().cloned().expect("the endnote");
    assert_eq!(from(StoryRef::of(endnotes), BlockPath::top(0), 1), "none");
    assert_eq!(
        from(
            StoryRef::of(StoryRoot::Header("h2".into())),
            BlockPath::top(0),
            0
        ),
        "none",
        "a part no page shows comes after everything"
    );

    let (story, path, m) = r.place(4).expect("cat five");
    assert_eq!(r.index_of(story, path, m.start, m.end), Some(4));
    assert_eq!(r.index_of(story, path, m.start, m.end + 1), None);
}

#[test]
fn one_paragraph_is_searched_as_in_the_whole_document() {
    let doc = everywhere();
    let view = FindView::default();
    let mut finder = Finder::new(&doc, &q("cat"), &view).expect("something to look for");
    let r = find(&doc, &q("cat"));
    for (k, found) in r.paragraphs.iter().enumerate() {
        let story = &r.stories[found.story as usize];
        let whole: Vec<(u32, u32)> = r
            .matches
            .iter()
            .filter(|m| m.paragraph == k as u32)
            .map(|m| (m.start, m.end))
            .collect();
        assert_eq!(finder.matches_at(story, &found.path), whole);
    }
    assert!(Finder::new(&doc, &q(""), &view).is_none());
}

#[test]
fn an_empty_query_finds_nothing() {
    for text in ["", "\u{200F}", "\u{64E}", "\u{FFFC}", "\u{C}"] {
        let r = find(&everywhere(), &q(text));
        assert!(r.matches.is_empty(), "{text:?}");
    }
}

/* ---- rows and the seed ---- */

#[test]
fn a_result_shows_its_line() {
    let ctx = |p: &Paragraph, query: &str| {
        let doc = DocumentTree::from_blocks(vec![Block::Paragraph(p.clone())]);
        let r = find(&doc, &q(query));
        let (story, path, m) = r.place(0).expect("a match");
        let p = Reader::new(&doc).paragraph(story, path).expect("its text");
        let c = p.context(m.start, m.end);
        (c.before, c.found, c.after)
    };
    let s = |a: &str, b: &str, c: &str| (a.to_string(), b.to_string(), c.to_string());
    assert_eq!(ctx(&para("the cat sat"), "cat"), s("the ", "cat", " sat"));
    assert_eq!(
        ctx(&para("a\u{2028}cat\tsat"), "cat"),
        s("a ", "cat", " sat")
    );
    let long = format!("{}needle{}", "word ".repeat(20), " tail".repeat(40));
    let (before, found, after) = ctx(&para(&long), "needle");
    assert!(
        before.starts_with("…word ") && before.ends_with(' '),
        "{before:?}"
    );
    assert!(before.chars().count() <= 33);
    assert_eq!(found, "needle");
    assert!(
        after.ends_with('…') && after.chars().count() == 65,
        "{after:?}"
    );
    /* Deleted text and objects are not read out. */
    let mut p = para("the \u{FFFC}old cat");
    p.revisions = vec![revision(RevisionKind::Delete, 7, 11)];
    assert_eq!(ctx(&p, "cat"), s("the ", "cat", ""));
}

#[test]
fn a_selection_seeds_the_box_with_what_finds_it() {
    let seed = |p: &Paragraph, s: usize, e: usize| {
        let doc = DocumentTree::from_blocks(vec![Block::Paragraph(p.clone())]);
        let p = Reader::new(&doc)
            .paragraph(&StoryRef::body(), &BlockPath::top(0))
            .expect("the paragraph");
        p.seed(&doc, s as u32, e as u32, &FindView::default())
    };
    let round = |p: &Paragraph, s: usize, e: usize| {
        let text = seed(p, s, e).expect("a seed");
        assert!(!in_para(p, &q(&text)).is_empty(), "{text:?} finds itself");
        text
    };
    let p = para("one two  ");
    assert_eq!(round(&p, 4, 9), "two", "a double click's trailing space");
    let p = para("foo \u{2028} bar");
    assert_eq!(round(&p, 0, p.text.len()), "foo bar");
    let p = para("10\u{A0}km");
    assert_eq!(round(&p, 0, p.text.len()), "10 km");
    let mut p = para("one two three");
    p.revisions = vec![revision(RevisionKind::Delete, 4, 8)];
    assert_eq!(round(&p, 0, p.text.len()), "one three");
    let p = para("a\u{FFFC}b   ");
    assert_eq!(seed(&p, 0, 5), None, "an object is not text");
    assert_eq!(seed(&p, 5, 8), None, "only spaces");
}

/* ---- hidden text (#857) ---- */

fn hidden() -> SpanStyle {
    SpanStyle {
        vanish: Some(true),
        ..Default::default()
    }
}

/// `AB[secret]CD, secret` with the first `secret` hidden.
fn half_hidden() -> Paragraph {
    para("ABsecretCD, secret").apply_style(2, 8, hidden())
}

#[test]
fn hidden_text_is_not_found_and_a_match_may_span_it() {
    let doc = DocumentTree::from_blocks(vec![Block::Paragraph(half_hidden())]);
    let r = find(&doc, &q("secret"));
    let at: Vec<(u32, u32)> = r.matches.iter().map(|m| (m.start, m.end)).collect();
    assert_eq!(at, [(12, 18)], "only the one that shows");
    assert_eq!(in_para(&half_hidden(), &q("abcd")), ["ABsecretCD"]);
    assert_eq!(in_para(&half_hidden(), &whole("abcd")), ["ABsecretCD"]);
    assert_eq!(in_para(&half_hidden(), &q("ab")), ["AB"]);
    assert_eq!(in_para(&half_hidden(), &q("bsecret")).len(), 0);

    /* The line of a result and the box's seed read what shows. */
    let (story, path, m) = r.place(0).expect("a match");
    let p = Reader::new(&doc).paragraph(story, path).expect("its text");
    let line = p.context(m.start, m.end);
    assert_eq!(
        (line.before.as_str(), line.found.as_str()),
        ("ABCD, ", "secret")
    );
    assert_eq!(p.text(0, 10), "ABCD");
    assert_eq!(p.text(12, 18), "secret");
    let seed = |s, e| p.seed(&doc, s, e, &FindView::default());
    assert_eq!(seed(0, 10).as_deref(), Some("ABCD"));
    assert_eq!(seed(2, 8), None);
}

#[test]
fn text_a_style_hides_is_not_found() {
    let styled = |run: SpanStyle| Paragraph {
        style_id: Some("Note".into()),
        ..para("a cat").apply_style(0, 2, run)
    };
    let mut doc = DocumentTree::from_blocks(vec![
        Block::Paragraph(styled(SpanStyle::default())),
        Block::Paragraph(styled(SpanStyle {
            vanish: Some(false),
            ..Default::default()
        })),
        block("a cat"),
    ]);
    doc.styles.insert(
        "Note".into(),
        ParagraphStyle {
            id: "Note".into(),
            run: hidden(),
            ..Default::default()
        },
    );
    assert_eq!(find(&doc, &q("cat")).matches.len(), 1);
    assert_eq!(
        find(&doc, &q("a")).matches.len(),
        3,
        "a run shows itself again"
    );
}

#[test]
fn text_a_table_style_hides_is_not_found() {
    let row = |text: &str| TableRow {
        cells: vec![TableCell {
            blocks: vec![block(text), table(vec![vec![block(text)]])],
            ..Default::default()
        }],
        ..Default::default()
    };
    let mut hides_first = Table {
        grid: vec![2000],
        rows: vec![row("cat one"), row("cat two")].into(),
        ..Default::default()
    };
    hides_first.props.table_style_id = Some("T".into());
    let mut doc = DocumentTree::from_blocks(vec![Block::Table(hides_first.clone())]);
    doc.headers
        .insert("h1".into(), vec![Block::Table(hides_first)]);
    doc.body_section.header_refs.default = Some("h1".into());
    let mut style = TableStyle {
        id: "T".into(),
        ..Default::default()
    };
    style.parts.insert(
        TableRegion::FirstRow,
        TableStylePart {
            run: hidden(),
            ..Default::default()
        },
    );
    doc.table_styles.insert("T".into(), style);
    let r = find(&doc, &q("cat"));
    let shown: Vec<String> = (0..r.matches.len())
        .map(|i| {
            let (story, path, _) = r.place(i).expect("a match");
            let p = doc.paragraph_in(story, path).expect("its text");
            format!("{:?} {}", story.root, p.text)
        })
        .collect();
    /* The nested table has no style of its own: the outer one's look ends at
    its cells. */
    assert_eq!(
        shown,
        [
            "Body cat one",
            "Body cat two",
            "Body cat two",
            "Header(\"h1\") cat one",
            "Header(\"h1\") cat two",
            "Header(\"h1\") cat two",
        ]
    );
}

#[test]
fn a_box_and_a_note_anchored_in_hidden_text_are_not_searched() {
    let doc = DocumentTree::from_blocks(vec![block("one two")]);
    let at = |o| LogicalPos::new(BlockPath::top(0), o);
    let (doc, host, anchor) = doc.insert_text_box_at(at(3), 914_400, 914_400);
    let doc = doc.with_updated_text_box(&host, anchor, vec![block("cat in a box")]);
    let (mut doc, id) = doc.insert_note_at(at(3), NoteKind::Footnote);
    if let Some(n) = doc.footnote_stories.get_mut(&(id as i32)) {
        n.body = vec![block("cat at the foot")];
    }
    assert_eq!(find(&doc, &q("cat")).matches.len(), 2);
    let len = doc.nth_paragraph(0).expect("the host").text.len() as u32;
    let doc = doc.apply_style(at(3), at(len - 4), hidden());
    assert_eq!(find(&doc, &q("cat")).matches.len(), 0);
    assert_eq!(find(&doc, &q("one two")).matches.len(), 1);
}

#[test]
fn a_paragraph_is_read_where_it_is() {
    let doc = everywhere();
    let r = find(&doc, &q("cat"));
    for i in 0..r.matches.len() {
        let (story, path, _) = r.place(i).expect("a match");
        let copy = doc.story_tree(story).expect("the story");
        let text = |p: Option<&Paragraph>| p.map(|p| p.text.clone());
        assert!(text(copy.paragraph_at_path(path)).is_some());
        assert_eq!(
            text(doc.paragraph_in(story, path)),
            text(copy.paragraph_at_path(path))
        );
    }
    let body = StoryRef::body();
    for steps in [
        vec![],
        vec![PathStep::Block(99)],
        vec![PathStep::Block(0), PathStep::Block(0)],
        vec![PathStep::Block(0), PathStep::Cell { row: 0, col: 0 }],
    ] {
        assert!(doc.paragraph_in(&body, &BlockPath { steps }).is_none());
    }
}
