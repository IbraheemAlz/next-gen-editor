//! Issue #1447 - an outline set here asks for its room (`<wp:effectExtent>`).

use crate::schema::effect_extent::with_outline;

const PT: i64 = 12_700;

/// A shape of 40 x 20 pt, turned by `rot`, its file saying `room`.
fn shape(rot: i64, room: &str) -> String {
    format!(
        "<w:drawing><wp:inline><wp:extent cx=\"508000\" cy=\"254000\"/>{room}<wp:docPr id=\"1\" name=\"S\"/>\
         <a:graphic><a:graphicData uri=\"u\"><wps:wsp><wps:spPr><a:xfrm rot=\"{rot}\"/></wps:spPr></wps:wsp>\
         </a:graphicData></a:graphic></wp:inline></w:drawing>"
    )
}

fn room([l, t, r, b]: [i64; 4]) -> String {
    format!("<wp:effectExtent l=\"{l}\" t=\"{t}\" r=\"{r}\" b=\"{b}\"/>")
}

#[test]
fn an_outline_asks_for_what_word_writes() {
    /* 3.5 pt and 6 pt as in two files of Word; a line of 1 pt asks for none. */
    for (line, asks) in [(7 * PT / 2, 19_050), (6 * PT, 31_750)] {
        let new = with_outline(&shape(0, ""), 0, line);
        assert_eq!(new, Some(shape(0, &room([asks; 4]))), "{line}");
    }
    assert_eq!(with_outline(&shape(0, ""), 0, PT), None);
}

#[test]
fn a_thinner_one_gives_back_and_a_shadow_stays() {
    let (shadow, wide) = (50_800, 31_750);
    let said = shape(0, &room([wide, wide, wide + shadow, wide + shadow]));
    let thinner = with_outline(&said, 6 * PT, 7 * PT / 2);
    let left = room([19_050, 19_050, 19_050 + shadow, 19_050 + shadow]);
    assert_eq!(thinner, Some(shape(0, &left)));
    let none = with_outline(&said, 6 * PT, 0);
    assert_eq!(none, Some(shape(0, &room([0, 0, shadow, shadow]))));
}

#[test]
fn on_its_side_the_room_is_that_of_the_turned_outline() {
    let new = with_outline(&shape(5_400_000, ""), 0, 6 * PT);
    assert_eq!(new, Some(shape(5_400_000, &room([31_750; 4]))));
}

#[test]
fn vml_has_no_word_for_it() {
    assert_eq!(with_outline("<w:pict><v:rect/></w:pict>", 0, 6 * PT), None);
}
