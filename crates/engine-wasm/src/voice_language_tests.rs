//! Issue #1362 — which language a voice is told for the text: what its letters
//! do not say, by its run, its style and the document. The twin in the page is
//! `ts/e2e/a11y-language.spec.ts`.

use super::a11y_review_tests::{Mirror, ok, select};
use super::review_record_tests::open;
use super::*;
use bridge::SpokenPart;
use format_docx::test_fixtures::docx_with_styles;

const ARABIC: &str = "مرحبا";

/// A line of runs, each with the attributes of its `<w:lang>`.
fn line(runs: &[(&str, &str)]) -> String {
    let run = |(lang, text): &(&str, &str)| {
        let look = match *lang {
            "" => String::new(),
            lang => format!("<w:rPr><w:lang {lang}/></w:rPr>"),
        };
        format!("<w:r>{look}<w:t xml:space=\"preserve\">{text}</w:t></w:r>")
    };
    format!("<w:p>{}</w:p>", runs.iter().map(run).collect::<String>())
}

/// `body` in a document whose own language is `lang`.
fn document(lang: &str, body: &str) -> Engine {
    let styles = format!(
        "<w:docDefaults><w:rPrDefault><w:rPr><w:lang {lang}/></w:rPr></w:rPrDefault>\
         </w:docDefaults><w:style w:type=\"paragraph\" w:styleId=\"Quote\">\
         <w:name w:val=\"Quote\"/><w:rPr><w:lang w:val=\"en-GB\"/></w:rPr></w:style>"
    );
    open(&docx_with_styles(body, &styles))
}

/// The runs of a paragraph: `text [languages]`.
fn runs(node: &A11yNode) -> Vec<String> {
    let A11yNode::Paragraph(p) = node else {
        panic!("{node:?}");
    };
    let shown = |r: &A11yRun| format!("{} [{}]", r.text, r.languages.join(" "));
    p.runs.iter().map(shown).collect()
}

fn read(e: &mut Engine) -> Vec<Vec<String>> {
    Mirror::of(e).nodes.iter().map(runs).collect()
}

#[test]
fn a_run_names_the_language_its_letters_do_not() {
    let mut e = document("w:val=\"en-US\"", &line(&[("", "plain")]));
    assert_eq!(read(&mut e), [["plain []"]]);
    for (lang, text, languages) in [
        ("w:val=\"fr-FR\"", "Bonjour", "fr-FR"),
        ("w:val=\"en-GB\"", "Hello", ""),
        ("w:val=\"es-ES_tradnl\"", "Hola", "es-ES"),
        /* A code of Windows, and what is no language. */
        ("w:val=\"040C\"", "Bonjour", ""),
        ("w:val=\"x-none\"", "Bonjour", ""),
        /* Each kind of letters goes by its own. */
        ("w:val=\"fr-FR\" w:bidi=\"ar-SA\"", ARABIC, ""),
        ("w:val=\"fr-FR\"", "12 %", ""),
        ("w:bidi=\"ar-EG\"", ARABIC, ""),
        ("w:bidi=\"fa-IR\"", ARABIC, "fa-IR"),
        ("w:bidi=\"ur-PK\"", "Word", ""),
        (
            "w:val=\"fr-FR\" w:bidi=\"fa-IR\"",
            "le مرحبا",
            "fr-FR fa-IR",
        ),
        ("w:eastAsia=\"ja-JP\"", "漢字", "ja-JP"),
        ("w:eastAsia=\"ja-JP\"", "Word", ""),
        /* One that is written in other letters is not theirs. */
        ("w:val=\"en-US\" w:bidi=\"en-US\"", ARABIC, ""),
        ("w:val=\"ar-SA\"", "Word", ""),
    ] {
        let mut e = document("w:val=\"en-US\"", &line(&[(lang, text)]));
        let said = format!("{text} [{languages}]");
        assert_eq!(read(&mut e), [[said]], "{lang}");
    }
}

#[test]
fn the_document_and_its_styles_say_it_too() {
    let quote =
        line(&[("", "Hello")]).replace("<w:p>", "<w:p><w:pPr><w:pStyle w:val=\"Quote\"/></w:pPr>");
    let body = line(&[("", "Bonjour"), ("w:val=\"de-DE\"", " Welt")]) + &quote;
    let mut e = document("w:val=\"fr-FR\"", &body);
    let said = [vec!["Bonjour [fr-FR]", " Welt [de-DE]"], vec!["Hello []"]];
    assert_eq!(read(&mut e), said);
}

/// A sign between two words is of no language: one run, as before.
#[test]
fn what_is_read_in_one_voice_stays_one_run() {
    let french = "w:val=\"fr-FR\"";
    let body = line(&[
        (french, "Paris"),
        ("", ", "),
        (french, "Lyon"),
        ("", " and"),
    ]);
    let mut e = document("w:val=\"en-US\"", &body);
    assert_eq!(read(&mut e), [["Paris, Lyon [fr-FR]", " and []"]]);
}

/// The language chosen in the status bar is there with the next change of the
/// copy, and gone with Undo.
#[test]
fn a_language_that_is_chosen_reaches_the_copy() {
    let mut e = document("w:val=\"en-US\"", &line(&[("", "one deux")]));
    let mut mirror = Mirror::of(&mut e);
    ok(&mut e, select(bpos_top(0, 4), bpos_top(0, 8)));
    let attrs = TextAttrsPatch {
        language: Some("fr-FR".into()),
        ..Default::default()
    };
    mirror.after(&mut e, Command::ApplyFormatting { range: None, attrs });
    assert_eq!(runs(&mirror.nodes[0]), ["one  []", "deux [fr-FR]"]);
    mirror.after(&mut e, Command::Undo);
    assert_eq!(runs(&mirror.nodes[0]), ["one deux []"]);
}

/// The description of a picture is in the language of the text around it.
#[test]
fn a_picture_is_named_in_the_language_of_its_line() {
    let picture = engine::InlineObject {
        at: 3,
        kind: engine::InlineKind::Image {
            rel_id: "rId3".into(),
            width_emu: 9_525,
            height_emu: 9_525,
            media_key: None,
            framing: Default::default(),
        },
        anchor: None,
        source_xml: Some(
            br#"<w:drawing><wp:inline><wp:docPr id="1" name="Image 1" descr="Un chat"/></wp:inline></w:drawing>"#
                .to_vec(),
        ),
        drawing: None,
        look: None,
    };
    let french = SpanStyle {
        lang: Some(Box::new(engine::Lang::named(
            engine::LangSlot::Latin,
            "fr-FR",
        ))),
        ..Default::default()
    };
    let text = "Ici\u{FFFC}";
    let mut doc = DocumentTree::new();
    doc.blocks = vec![engine::Block::Paragraph(engine::Paragraph {
        text: text.into(),
        spans: vec![engine::StyleRun {
            start: 0,
            end: text.len() as u32,
            style: french,
        }],
        inline_objects: vec![picture],
        ..Default::default()
    })]
    .into();
    let mut e = super::tests::test_engine_with_doc(doc);
    assert_eq!(read(&mut e), [["Ici [fr-FR]", " [fr-FR]"]]);
}

/// The parts of the ONE message of a command, as `text [languages]`; `+` in
/// front of text that goes on without a pause.
fn told(e: &mut Engine, cmd: Command) -> (String, Vec<String>) {
    ok(e, cmd);
    let all = e.announcements();
    let [
        Event::Announcement {
            message, spoken, ..
        },
    ] = &all[..]
    else {
        panic!("one message: {all:?}");
    };
    let part = |p: &SpokenPart| match p {
        SpokenPart::Words { text } => format!("({text})"),
        SpokenPart::Text {
            text,
            languages,
            goes_on,
        } => {
            let goes_on = if *goes_on { "+" } else { "" };
            format!("{goes_on}{text} [{}]", languages.join(" "))
        }
    };
    (message.clone(), spoken.iter().map(part).collect())
}

/// With the reading on, a line is said in its languages and without a pause
/// between them, a word and a letter in theirs.
#[test]
fn a_line_is_said_in_its_languages() {
    let french = "w:val=\"fr-FR\"";
    let mixed = line(&[
        (french, "Il dit "),
        ("w:val=\"en-GB\"", "hello"),
        (french, ", é"),
    ]);
    let body = line(&[("", "First")]) + &mixed;
    let mut e = document("w:val=\"en-US\"", &body);
    ok(&mut e, select(bpos_top(0, 0), bpos_top(0, 0)));
    let (on, passed) = (true, false);
    ok(&mut e, Command::SetCaretReading { on, passed });
    e.announcements();
    let key = |direction| Command::MoveCaret {
        direction,
        extend: false,
    };
    let down = told(&mut e, key(MoveDirection::Down));
    let parts = ["Il dit  [fr-FR]", "+hello []", "+, é [fr-FR]"];
    assert_eq!(
        down,
        ("Il dit hello, é".into(), parts.map(str::to_owned).into())
    );
    let word = told(&mut e, key(MoveDirection::WordRight));
    assert_eq!(word.1, ["dit [fr-FR]"]);
    told(&mut e, key(MoveDirection::LineEnd));
    let letter = told(&mut e, key(MoveDirection::Left));
    assert_eq!(letter.1, ["é [fr-FR]"]);
    /* What is deleted, too. */
    let forward = true;
    let by_word = false;
    let deleted = told(&mut e, Command::DeleteAtCaret { forward, by_word });
    assert_eq!(deleted.1, ["é [fr-FR]", "(deleted)"]);
}
