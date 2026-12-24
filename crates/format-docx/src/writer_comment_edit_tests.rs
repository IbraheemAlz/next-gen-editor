//! Issue #1180 — the text of a comment changed here: in the file only the
//! words that changed are other bytes.

use super::comment_sides_tests::{EXTENDED, extended, package_with_rels, part, save, state};
use super::*;
use crate::opc::archive::read_docx;

const IDS: &str = "word/commentsIds.xml";
const COMMENTS: &str = "word/comments.xml";
const ROOT: &str = concat!(
    "<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?>\r\n",
    r#"<w:comments xmlns:mc="http://schemas.openxmlformats.org/markup-compatibility/2006" xmlns:r="http://schemas.openxmlformats.org/officeDocument/2006/relationships" xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main" xmlns:w14="http://schemas.microsoft.com/office/word/2010/wordml" xmlns:x="urn:x" mc:Ignorable="w14 x">"#,
);

/// Three comments as Word writes them: the mark in front, the style, the
/// runs cut by spelling marks, a link, a mention.
const BODY: &str = concat!(
    r#"<w:comment w:id="0" w:author="Ann" w:date="2026-01-01T09:00:00Z" w:initials="A" x:flag="1"><w:p w14:paraId="0000000A" w14:textId="77777777" w:rsidR="00AB12CD"><w:pPr><w:pStyle w:val="CommentText"/></w:pPr><w:r><w:rPr><w:rStyle w:val="CommentReference"/></w:rPr><w:annotationRef/></w:r><w:r><w:t>First paragraph.</w:t></w:r></w:p>"#,
    "\r\n  ",
    r#"<w:p w14:paraId="0000000B" w14:textId="77777777"><w:pPr><w:pStyle w:val="CommentText"/></w:pPr><w:r><w:t xml:space="preserve">Please </w:t></w:r><w:proofErr w:type="spellStart"/><w:r><w:rPr><w:b/><w:lang w:val="en-GB"/></w:rPr><w:t>chekc</w:t></w:r><w:proofErr w:type="spellEnd"/><w:r><w:t xml:space="preserve"> the total</w:t></w:r><w:r><w:t>.</w:t></w:r></w:p>"#,
    r#"<w:p w14:paraId="0000000C" w14:textId="77777777"><w:pPr><w:pStyle w:val="CommentText"/></w:pPr><w:r><w:t xml:space="preserve">See </w:t></w:r><w:hyperlink r:id="rId1" w:history="1"><w:r><w:rPr><w:rStyle w:val="Hyperlink"/></w:rPr><w:t>our page</w:t></w:r></w:hyperlink><w:r><w:t xml:space="preserve"> and </w:t></w:r><w:hyperlink r:id="rId2"><w:r><w:rPr><w:rStyle w:val="Mention"/></w:rPr><w:t>@Sara Ali</w:t></w:r></w:hyperlink><w:r><w:t>!</w:t></w:r></w:p></w:comment>"#,
    r#"<w:comment w:id="1" w:author="Bob" w:date="2026-01-02T09:00:00Z" w:initials="B"><w:p w14:paraId="0000000D" w14:textId="77777777"><w:r><w:t>Done.</w:t></w:r></w:p></w:comment>"#,
    r#"<w:comment w:id="2" w:author="Bob"><w:p/></w:comment></w:comments>"#,
);
const ROWS: &str = concat!(
    r#"<w15:commentEx w15:paraId="0000000C" w15:done="0"/>"#,
    r#"<w15:commentEx w15:paraId="0000000D" w15:paraIdParent="0000000C" w15:done="0"/>"#,
);
const COMMENTS_IDS: &str = r#"<w16cid:commentsIds xmlns:w16cid="http://schemas.microsoft.com/office/word/2016/wordml/cid"><w16cid:commentId w16cid:paraId="0000000C" w16cid:durableId="11111111"/><w16cid:commentId w16cid:paraId="0000000D" w16cid:durableId="22222222"/></w16cid:commentsIds>"#;
const RELS: &str = r#"<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships"><Relationship Id="rId1" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/hyperlink" Target="https://x.example/a" TargetMode="External"/><Relationship Id="rId2" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/hyperlink" Target="mailto:sara@x.example" TargetMode="External"/></Relationships>"#;

fn word_like(body: &str) -> DocxArchive {
    package_with_rels(
        &[0, 1, 2],
        &[
            (COMMENTS, &format!("{ROOT}{body}")),
            (EXTENDED, &extended(ROWS)),
            (IDS, COMMENTS_IDS),
        ],
        &[("word/_rels/comments.xml.rels", RELS)],
    )
}

/// The comments part after comment `id` of `archive` was made to say `text`,
/// without its root; the side parts and the document are what they were, and
/// a reader sees the new text and nothing else new.
fn edited(archive: &DocxArchive, id: u32, text: &str) -> String {
    let doc = archive
        .document
        .edit_comment(id, text)
        .expect("another text");
    let bytes = save(archive, &doc);
    for name in [
        "word/document.xml",
        "word/_rels/comments.xml.rels",
        EXTENDED,
        IDS,
    ] {
        let source = archive.other_entries.iter().find(|(n, _)| n == name);
        if let Some((_, source)) = source {
            assert_eq!(
                part(&bytes, name).unwrap().as_bytes(),
                source.as_slice(),
                "{name}"
            );
        }
    }
    let back = read_docx(&bytes).expect("reads again").document;
    assert_eq!(back.comment_defs.len(), archive.document.comment_defs.len());
    for (other, def) in back.comment_defs.iter() {
        let was = &archive.document.comment_defs[other];
        let says = if *other == id {
            text.to_owned()
        } else {
            was.text()
        };
        assert_eq!(def.text(), says, "comment {other}");
        assert_eq!((&def.author, &def.date), (&was.author, &was.date));
        assert_eq!(state(&back, *other), state(&archive.document, *other));
    }
    let saved = part(&bytes, COMMENTS).unwrap();
    saved.strip_prefix(ROOT).expect("the root stays").to_owned()
}

/// What `text` is in `BODY`, replaced; it stands there once.
fn with(text: &str, new: &str) -> String {
    assert_eq!(BODY.matches(text).count(), 1, "{text}");
    BODY.replace(text, new)
}

#[test]
fn the_card_shows_what_the_file_says() {
    let doc = word_like(BODY).document;
    assert_eq!(
        doc.comment_defs[&0].paragraphs,
        [
            "First paragraph.",
            "Please chekc the total.",
            "See our page and @Sara Ali!"
        ]
    );
    assert_eq!(doc.comment_defs[&2].paragraphs, [""]);
    assert_eq!(state(&doc, 1), (false, Some(0)));
}

/// The second of three paragraphs: one word of it, with the formatting it
/// has.
#[test]
fn a_corrected_word_is_all_that_changes() {
    let archive = word_like(BODY);
    let fixed = "First paragraph.\nPlease check the total.\nSee our page and @Sara Ali!";
    assert_eq!(
        edited(&archive, 0, fixed),
        with("<w:t>chekc<", "<w:t>check<")
    );
}

/// Changed and changed back: the file as it was.
#[test]
fn the_old_text_typed_again_is_no_change() {
    let archive = word_like(BODY);
    let once = archive.document.edit_comment(1, "Not yet.").unwrap();
    let back = once.edit_comment(1, "Done.").unwrap();
    assert!(back.comment_defs[&1].edited);
    assert_eq!(save(&archive, &back), save(&archive, &archive.document));
}

/// Words in front, behind and between take the look of what is beside them.
#[test]
fn added_words_look_like_their_neighbours() {
    let archive = word_like(BODY);
    let text =
        "First short paragraph.\nPlease check twice the total, too.\nSee our page and @Sara Ali!";
    let expected = with("First paragraph.", "First short paragraph.")
        .replace("<w:t>chekc<", "<w:t>check<")
        .replace(
            " the total</w:t></w:r>",
            " twice the total, too</w:t></w:r>",
        );
    let saved = edited(&archive, 0, text);
    let words = |xml: &str| xml.replace(r#" xml:space="preserve""#, "");
    assert_eq!(words(&saved), words(&expected));
}

/// A link nobody touched keeps its address; one whose words change is text,
/// for the box it was edited in does not show where it leads.
#[test]
fn a_link_whose_words_change_is_text() {
    let archive = word_like(BODY);
    let text = "First paragraph.\nPlease chekc the total.\nSee our page and @Omar Ali!";
    let saved = edited(&archive, 0, text);
    assert!(
        saved.contains(r#"<w:hyperlink r:id="rId1" w:history="1">"#),
        "{saved}"
    );
    assert!(!saved.contains("rId2"), "{saved}");
    assert!(!saved.contains("Mention"), "{saved}");
    let there = BODY.find(r#"<w:p w14:paraId="0000000C""#).unwrap();
    assert_eq!(saved[..there], BODY[..there], "the paragraphs before it");
    let next = r#"<w:comment w:id="1""#;
    assert_eq!(
        saved[saved.find(next).unwrap()..],
        BODY[BODY.find(next).unwrap()..]
    );
}

/// Another language: the paragraph and its runs say which way they run, as
/// for the same text typed into a new comment.
#[test]
fn an_arabic_text_in_the_place_of_an_english_one() {
    let archive = word_like(BODY);
    let saved = edited(&archive, 1, "تم التعديل");
    let new = concat!(
        r#"<w:p w14:paraId="0000000D" w14:textId="77777777"><w:pPr><w:bidi/><w:rPr><w:rtl/></w:rPr></w:pPr>"#,
        r#"<w:r><w:rPr><w:rtl/></w:rPr><w:t>تم التعديل</w:t></w:r></w:p>"#
    );
    let old =
        r#"<w:p w14:paraId="0000000D" w14:textId="77777777"><w:r><w:t>Done.</w:t></w:r></w:p>"#;
    let words = |xml: &str| xml.replace(r#" xml:space="preserve""#, "");
    assert_eq!(words(&saved), words(&with(old, new)));
    /* And back again. */
    let doc = archive.document.edit_comment(1, "تم التعديل").unwrap();
    let again = read_docx(&save(&archive, &doc)).unwrap();
    let saved = edited(&again, 1, "Done again.");
    assert!(saved.contains(r#"<w:bidi w:val="false"/>"#), "{saved}");
    assert!(
        saved.contains("<w:r><w:t>Done again.</w:t></w:r>"),
        "{saved}"
    );
}

/// The last paragraph of a comment is what the other parts know it by: a
/// line behind it takes that name over.
#[test]
fn a_line_more_and_a_line_less_keep_the_thread() {
    let archive = word_like(BODY);
    let more = "First paragraph.\nPlease chekc the total.\nSee our page and @Sara Ali!\nThanks";
    let saved = edited(&archive, 0, more);
    let last = r#"<w:pPr><w:pStyle w:val="CommentText"/></w:pPr><w:r><w:t xml:space="preserve">Thanks</w:t></w:r></w:p></w:comment>"#;
    let at = saved.find(last).unwrap_or_else(|| panic!("{saved}"));
    assert!(
        saved[..at].ends_with(r#"<w:p w14:paraId="0000000C" w14:textId="00000002">"#),
        "{saved}"
    );
    assert!(
        saved.contains(r#"<w:p w14:paraId="00000001" w14:textId="77777777"><w:pPr>"#),
        "{saved}"
    );
    assert_eq!(saved.matches("0000000C").count(), 1);

    let less = "First paragraph.\nPlease chekc the total.";
    let saved = edited(&archive, 0, less);
    assert!(
        saved.contains(r#"<w:p w14:paraId="0000000C" w14:textId="77777777"><w:pPr>"#),
        "{saved}"
    );
    assert!(
        !saved.contains("0000000B") && !saved.contains("Sara"),
        "{saved}"
    );

    let between = "First paragraph.\nNew\nPlease chekc the total.\nSee our page and @Sara Ali!";
    let saved = edited(&archive, 0, between);
    let new = r#"<w:p w:rsidR="00AB12CD" w14:paraId="00000001" w14:textId="00000002"><w:pPr><w:pStyle w:val="CommentText"/></w:pPr><w:r><w:t xml:space="preserve">New</w:t></w:r></w:p>"#;
    let first = "First paragraph.</w:t></w:r></w:p>";
    assert_eq!(saved, with(first, &format!("{first}{new}")));
}

/// A picture is not in the box, and not in what the text loses.
#[test]
fn what_the_card_does_not_show_stays() {
    let picture = r#"<w:p w14:paraId="0000000C"><w:r><w:object x:n="1"/></w:r><w:r><w:t>caption</w:t></w:r></w:p>"#;
    let deleted = r#"<w:p w14:paraId="0000000B"><w:r><w:t xml:space="preserve">one </w:t></w:r><w:del w:id="5" w:author="A"><w:r><w:delText>gone</w:delText></w:r></w:del><w:r><w:tab/><w:t>two</w:t><w:br/><w:t>three</w:t></w:r></w:p>"#;
    let body = format!(
        r#"<w:comment w:id="0" w:author="A">{deleted}{picture}</w:comment><w:comment w:id="1" w:author="A"><w:p/></w:comment><w:comment w:id="2" w:author="A"/></w:comments>"#
    );
    let archive = package_with_rels(&[0, 1, 2], &[(COMMENTS, &format!("{ROOT}{body}"))], &[]);
    assert_eq!(
        archive.document.comment_defs[&0].text(),
        "one \ttwo\u{2028}three\ncaption"
    );
    let saved = edited(&archive, 0, "one \t2\u{2028}three\ncaption");
    assert_eq!(saved, body.replace("<w:t>two<", "<w:t>2<"));
    /* The line of the picture is taken away: the picture stays. */
    let doc = archive
        .document
        .edit_comment(0, "one \ttwo\u{2028}three")
        .unwrap();
    let bytes = save(&archive, &doc);
    let saved = part(&bytes, COMMENTS).unwrap();
    assert!(saved.contains(r#"<w:object x:n="1"/>"#), "{saved}");
    assert!(!saved.contains("caption"), "{saved}");
    assert!(saved.contains("<w:delText>gone</w:delText>"), "{saved}");
}

/// A comment with no paragraph, and one with an empty one.
#[test]
fn a_comment_that_said_nothing_says_something() {
    let body = r#"<w:comment w:id="0" w:author="A"/><w:comment w:id="1" w:author="A"></w:comment><w:comment w:id="2" w:author="A"><w:p/></w:comment></w:comments>"#;
    let archive = package_with_rels(&[0, 1, 2], &[(COMMENTS, &format!("{ROOT}{body}"))], &[]);
    let p = |ids: &str| {
        format!(r#"<w:p{ids}><w:r><w:t xml:space="preserve">text</w:t></w:r></w:p></w:comment>"#)
    };
    let ids = r#" w14:paraId="00000001" w14:textId="00000002""#;
    let first = r#"<w:comment w:id="0" w:author="A"/>"#;
    let opened = r#"<w:comment w:id="0" w:author="A">"#;
    assert_eq!(
        edited(&archive, 0, "text"),
        body.replace(first, &format!("{opened}{}", p(ids)))
    );
    assert_eq!(
        edited(&archive, 1, "text"),
        body.replacen("></w:comment>", &format!(">{}", p(ids)), 1)
    );
    assert_eq!(
        edited(&archive, 2, "text"),
        body.replace("<w:p/></w:comment>", &p(""))
    );
}

/// Every mark at the start of the file counts where the bytes are counted.
#[test]
fn a_part_with_a_byte_order_mark() {
    let source = format!("\u{FEFF}{ROOT}{BODY}");
    let archive = package_with_rels(
        &[0, 1, 2],
        &[
            (COMMENTS, &source),
            (EXTENDED, &format!("\u{FEFF}{}", extended(ROWS))),
        ],
        &[("word/_rels/comments.xml.rels", RELS)],
    );
    let doc = archive.document.edit_comment(1, "Undone.").unwrap();
    let bytes = save(&archive, &doc.set_comment_resolved(0, true));
    assert_eq!(
        part(&bytes, COMMENTS).unwrap(),
        source.replace("Done.", "Undone.")
    );
    let rows = extended(&ROWS.replacen("done=\"0\"", "done=\"1\"", 1));
    assert_eq!(part(&bytes, EXTENDED).unwrap(), format!("\u{FEFF}{rows}"));
}

/// Edited, answered, resolved, saved, opened and edited again.
#[test]
fn a_comment_can_be_edited_after_every_save() {
    let archive = word_like(BODY);
    let mut archive = archive;
    for (n, text) in ["one\ntwo", "one\ntwo\nثلاثة", "لا شيء", "nothing\n\nleft"]
        .iter()
        .enumerate()
    {
        let doc = archive.document.edit_comment(0, text).unwrap();
        let date = "2026-12-24T00:00:00Z".to_owned();
        let (doc, answer) = doc
            .reply_to_comment(0, "ok".into(), "Zed".into(), date)
            .unwrap();
        let doc = doc.set_comment_resolved(0, n % 2 == 0);
        let bytes = save(&archive, &doc);
        archive = read_docx(&bytes).unwrap();
        assert_eq!(archive.document.comment_defs[&0].text(), *text);
        assert_eq!(state(&archive.document, 0), (n % 2 == 0, None));
        assert_eq!(state(&archive.document, answer), (false, Some(0)));
        assert_eq!(state(&archive.document, 1), (false, Some(0)));
    }
    let people = part(&save(&archive, &archive.document), "word/people.xml").unwrap();
    assert_eq!(people.matches("w15:author=\"Zed\"").count(), 1);
}

/// A comment made here is written from its text, edited or not; so is every
/// comment where the package was lost.
#[test]
fn a_comment_made_here_is_written_as_it_is_now() {
    let archive = word_like(BODY);
    let date = "2026-12-24T00:00:00Z".to_owned();
    let (doc, id) = (archive.document)
        .reply_to_comment(0, "frist".into(), "Zed".into(), date)
        .unwrap();
    let doc = doc.edit_comment(id, "first\n\nlast").unwrap();
    let back = read_docx(&save(&archive, &doc)).unwrap().document;
    assert_eq!(back.comment_defs[&id].paragraphs, ["first", "", "last"]);
    let mut lost = doc.edit_comment(0, "other").unwrap();
    lost.source_package = None;
    let back = read_docx(&build_minimal_docx(&lost).unwrap())
        .unwrap()
        .document;
    assert_eq!(back.comment_defs[&0].text(), "other");
    assert_eq!(state(&back, id), (false, Some(0)));
}
