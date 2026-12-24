//! Issue #274 — an edited code changes its own letters in the bytes of the
//! field and nothing beside them.

use super::*;

fn source(open: &str, instruction: &str) -> FieldSource {
    FieldSource {
        instruction: instruction.into(),
        open: open.as_bytes().to_vec(),
        close: b"<w:r><w:fldChar w:fldCharType=\"end\"/></w:r>".to_vec(),
        locked: false,
        by_hand: false,
    }
}

fn run(content: &str) -> String {
    format!("<w:r w:rsidR=\"00A1\">{content}</w:r>")
}

fn mark(kind: &str) -> String {
    run(&format!("<w:fldChar w:fldCharType=\"{kind}\"/>"))
}

fn text(code: &str) -> String {
    run(&format!(
        "<w:instrText xml:space=\"preserve\">{code}</w:instrText>"
    ))
}

/// A text form field: its settings and the bookmark of its name in front of
/// the code.
fn form(code: &str) -> String {
    let settings = "<w:fldChar w:fldCharType=\"begin\" w:fldLock=\"1\"><w:ffData><w:name \
                    w:val=\"Text1\"/><w:enabled/><w:textInput><w:default w:val=\"-\"/>\
                    </w:textInput></w:ffData></w:fldChar>";
    let name = "<w:bookmarkStart w:id=\"4\" w:name=\"Text1\"/>";
    [&run(settings), name, &text(code), &mark("separate")].concat()
}

/// A field around `code`, the runs between its two marks.
fn field(code: &str) -> String {
    [&mark("begin"), code, &mark("separate")].concat()
}

/// A nested field, its result behind its own code.
fn nested(code: &str) -> String {
    let result = run("<w:t>M</w:t>");
    [field(&text(code)), result, mark("end")].concat()
}

#[test]
fn the_letters_that_changed_are_all_that_changes() {
    let quote = |c: &str| c.replace('"', "&quot;");
    let simple = |code: &str| format!("<w:fldSimple w:instr=\"{code}\" w:dirty=\"true\">");
    for (open, was, now, want) in [
        (
            form(" FORMTEXT "),
            "FORMTEXT",
            "FORMTEXT \\* MERGEFORMAT",
            form(" FORMTEXT \\* MERGEFORMAT "),
        ),
        /* The spaces around it stay, whatever the code is. */
        (
            field(&text("  PAGE   ")),
            "PAGE",
            "NUMPAGES",
            field(&text("  NUMPAGES   ")),
        ),
        /* A code over several runs changes in the run that has the letter. */
        (
            field(&[text(" DATE \\@ "), text("\"d MMM\""), text(" \\* Upper ")].concat()),
            "DATE \\@ \"d MMM\" \\* Upper",
            "DATE \\@ \"dd MMM\" \\* Upper",
            field(&[text(" DATE \\@ "), text("\"dd MMM\""), text(" \\* Upper ")].concat()),
        ),
        (
            field(&[text(" DATE \\@ "), text("\"d MMM\""), text(" \\* Upper ")].concat()),
            "DATE \\@ \"d MMM\" \\* Upper",
            "PAGE",
            field(&[text(" PAGE"), text(""), text(" ")].concat()),
        ),
        /* Signs with a meaning in XML. */
        (
            field(&text(" DATE \\@ &quot;d &lt;&amp;&gt; M&quot; ")),
            "DATE \\@ \"d <&> M\"",
            "DATE \\@ \"d <&&> M\"",
            field(&text(" DATE \\@ &quot;d &lt;&amp;&amp;&gt; M&quot; ")),
        ),
        (
            simple(&quote(" DATE \\@ \"d\" ")),
            "DATE \\@ \"d\"",
            "DATE \\@ \"d 'of' M\"",
            simple(&quote(" DATE \\@ \"d 'of' M\" ").replace('\'', "&apos;")),
        ),
        (
            "<w:fldSimple w:instr=' DATE \\@ \"d\" '>".into(),
            "DATE \\@ \"d\"",
            "DATE \\@ \"d '&'\"",
            "<w:fldSimple w:instr=' DATE \\@ \"d &apos;&amp;&apos;\" '>".into(),
        ),
    ] {
        let source = source(&open, was);
        assert_eq!(opening(&source, was, false).unwrap(), open);
        assert_eq!(opening(&source, now, false).unwrap(), want, "{now}");
        /* And back: the same bytes, but for a run that was emptied. */
        let back = FieldSource {
            instruction: now.into(),
            open: want.into_bytes(),
            ..source.clone()
        };
        let again = opening(&back, was, false).unwrap();
        assert!(Code::read(&again).unwrap().says(was));
    }
}

#[test]
fn a_field_in_the_code_stays_what_it_is() {
    let whole = |sex: &str, rest: &str, tail: &str| {
        let code = [text(" IF "), nested(sex), text(rest), text(tail)].concat();
        field(&code)
    };
    let open = whole(" MERGEFIELD Sex ", " = \"M\" ", "\"Dear Mr\" \"Dear Ms\" ");
    let was = "IF { MERGEFIELD Sex } = \"M\" \"Dear Mr\" \"Dear Ms\"";
    let source = source(&open, was);
    for (now, want) in [
        (
            "IF { MERGEFIELD Sex } = \"M\" \"Mr\" \"Dear Ms\"",
            whole(" MERGEFIELD Sex ", " = \"M\" ", "\"Mr\" \"Dear Ms\" "),
        ),
        (
            "IF { MERGEFIELD Title } = \"M\" \"Dear Mr\" \"Dear Ms\"",
            whole(
                " MERGEFIELD Title ",
                " = \"M\" ",
                "\"Dear Mr\" \"Dear Ms\" ",
            ),
        ),
        /* In front of it, in it and behind it at once. */
        (
            "COMPARE { MERGEFIELD Title } = \"F\" \"Dear Mr\" \"Dear Ms\"",
            whole(
                " MERGEFIELD Title ",
                " = \"F\" ",
                "\"Dear Mr\" \"Dear Ms\" ",
            )
            .replacen("> IF <", "> COMPARE <", 1),
        ),
        ("IF { MERGEFIELD Sex }", whole(" MERGEFIELD Sex ", "", " ")),
    ] {
        assert_eq!(opening(&source, now, false).unwrap(), want, "{now}");
    }
    /* It cannot go, and none can come, by letters alone. */
    for now in [
        "IF \"F\" = \"M\" \"Dear Mr\" \"Dear Ms\"",
        "IF { MERGEFIELD Sex } = { MERGEFIELD Sex",
        "PAGE",
    ] {
        let said = opening(&source, now, false);
        assert!(
            said.is_none_or(|open| Code::read(&open).unwrap().says(now)),
            "{now}"
        );
    }
    assert!(opening(&source, "PAGE", false).is_none());

    /* Behind a field that ends the code there is only the space around it. */
    let open = field(&[text(" = "), nested("PAGE"), text(" ")].concat());
    let last = FieldSource {
        instruction: "= { PAGE }".into(),
        open: open.into_bytes(),
        ..FieldSource::default()
    };
    let want = field(&[text(" = "), nested("PAGE"), text(" + 1 ")].concat());
    assert_eq!(opening(&last, "= { PAGE } + 1", false).unwrap(), want);
}

#[test]
fn a_bare_element_says_that_its_spaces_count_when_it_has_some_now() {
    let bare = |code: &str| run(&format!("<w:instrText>{code}</w:instrText>"));
    let open = field(&[bare("PAGE"), bare(" \\* Arabic")].concat());
    let spaced = source(&open, "PAGE \\* Arabic");
    assert_eq!(
        opening(&spaced, "PAGE \\* roman", false).unwrap(),
        field(&[bare("PAGE"), bare(" \\* roman")].concat()),
        "one that had a space says what it said"
    );
    let open = field(&[bare("IF"), nested("PAGE"), bare("= 1")].concat());
    let source = FieldSource {
        instruction: "IF{ PAGE }= 1".into(),
        open: open.into_bytes(),
        ..FieldSource::default()
    };
    assert_eq!(
        opening(&source, "IF { PAGE }= 1", false).unwrap(),
        field(&[text("IF "), nested("PAGE"), bare("= 1")].concat())
    );
}

/// A tracked deletion spells a code its own way and keeps the settings.
#[test]
fn a_deleted_field_keeps_its_settings() {
    let source = source(&form(" FORMTEXT "), "FORMTEXT");
    let deleted = |code| form(code).replace("w:instrText", "w:delInstrText");
    assert_eq!(
        opening(&source, "FORMTEXT", true).unwrap(),
        deleted(" FORMTEXT ")
    );
    assert_eq!(
        opening(&source, "FORMTEXT \\* Upper", true).unwrap(),
        deleted(" FORMTEXT \\* Upper ")
    );
    let was_deleted = FieldSource {
        open: deleted(" FORMTEXT ").into_bytes(),
        ..source
    };
    assert_eq!(
        opening(&was_deleted, "FORMTEXT", false).unwrap(),
        form(" FORMTEXT ")
    );
    let simple = FieldSource {
        instruction: "PAGE".into(),
        open: b"<w:fldSimple w:instr=\"PAGE\">".to_vec(),
        close: b"</w:fldSimple>".to_vec(),
        locked: false,
        by_hand: false,
    };
    assert!(
        opening(&simple, "PAGE", true).is_none(),
        "no runs of its own"
    );
}

/// Whatever is typed, what is written says it, and the runs are the same.
#[test]
fn any_edit_reads_back_and_keeps_the_runs() {
    let mut seed = 7_u32;
    let mut roll = move |n: usize| {
        seed = seed.wrapping_mul(1_103_515_245).wrapping_add(12_345);
        (seed >> 16) as usize % n
    };
    let letters = ['A', 'b', ' ', '"', '&', '<', '\\', 'ج', '\'', '}', '{', '1'];
    let bones = |open: &str| {
        let code = Code::read(open).unwrap();
        let mut out = open.to_owned();
        for e in code.elements.iter().rev() {
            out.replace_range(e.text.clone(), "");
        }
        out.replace(" xml:space=\"preserve\"", "")
    };
    let mut kept = 0;
    for _ in 0..2_000 {
        let code = [
            text(" IF "),
            nested(" PAGE "),
            text(" = &quot;1&quot; "),
            text("\"a\" "),
        ];
        let open = field(&code.concat());
        let was = "IF { PAGE } = \"1\" \"a\"";
        let mut now: Vec<char> = was.chars().collect();
        for _ in 0..1 + roll(4) {
            let at = roll(now.len());
            match roll(3) {
                0 if now.len() > 4 => drop(now.remove(at)),
                1 => now[at] = letters[roll(letters.len())],
                _ => now.insert(at, letters[roll(letters.len())]),
            }
        }
        let now: String = now.into_iter().collect::<String>().trim().to_owned();
        if now.is_empty() {
            continue;
        }
        let source = source(&open, was);
        let Some(said) = opening(&source, &now, false) else {
            continue;
        };
        kept += 1;
        assert!(Code::read(&said).unwrap().says(&now), "{now}: {said}");
        assert_eq!(bones(&said), bones(&open), "{now}");
    }
    assert!(kept > 1_000, "{kept}");
}

#[test]
fn a_source_that_says_something_else_is_left_alone() {
    for open in [
        "",
        "<w:r>",
        "<w:r><w:instrText>PAGE</w:instrText></w:r>",
        "<w:fldSimple w:dirty=\"1\">",
        "<w:r><w:fldChar w:fldCharType=\"end\"/></w:r>",
        "<w:r><w:fldChar w:fldCharType=\"begin\"/><w:instrText>P&amp;x;</w:instrText></w:r>",
    ] {
        assert!(
            opening(&source(open, "TIME"), "PAGE", false).is_none(),
            "{open}"
        );
    }
}
