//! Letters the model has no field for, and one that is none, over files built
//! in memory.

use engine::{GrabBag, Paragraph};

use crate::describe::assert_survives_a_save;
use crate::test_builder::{DocSpec, Para, build, run, sprm};
use crate::{NotImported, read_doc};

/// The first paragraph of a document of the one paragraph `p`, after a save.
#[track_caller]
fn saved(p: Para) -> Paragraph {
    let import = read_doc(&build(&DocSpec::new(vec![p]))).expect("the built document imports");
    assert_eq!(import.not_imported, Vec::<NotImported>::new());
    let d = assert_survives_a_save(&import.document);
    d.blocks[0].as_paragraph().expect("a paragraph").clone()
}

/// An outline, a shadow, relief and a double strike are the XML a `.docx` has
/// for them; the strike is shown, once.
#[test]
fn letters_with_an_effect_keep_it() {
    let all = [0x2A53, 0x0838, 0x0839, 0x0858, 0x0854];
    let on: Vec<u8> = all.iter().flat_map(|op| sprm::toggle(*op, 1)).collect();
    let off = sprm::toggle(0x0839, 0);
    let p = saved(Para::new(
        vec![run("all", on), run("off", off), run("none", Vec::new())],
        Vec::new(),
    ));
    let bags: Vec<_> = p
        .spans
        .iter()
        .map(|s| GrabBag::fragments_of(&s.style.grab_bag).concat())
        .map(|b| String::from_utf8(b).expect("text"))
        .collect();
    let all = "<w:dstrike/><w:outline/><w:shadow/><w:emboss/><w:imprint/>";
    assert_eq!(bags, [all, "<w:shadow w:val=\"0\"/>"]);
    assert_eq!(p.spans[0].style.strike, Some(true));
}

/// The character that stands for an object in the model is dropped where the
/// file has it as text.
#[test]
fn an_object_that_is_none_is_no_text() {
    let p = saved(Para::plain("a\u{FFFC}b"));
    assert_eq!((p.text.as_str(), p.inline_objects.len()), ("ab", 0));
}
