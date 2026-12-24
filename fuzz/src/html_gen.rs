//! HTML as a clipboard or a `.html` file brings it (issue #1145), piece by
//! piece: tables whose rows end early and whose spans run past the grid,
//! style sheets, lists, notes and elements that overlap. A piece can repeat
//! some thousand times, so that the bounds of the readers are reached.

use arbitrary::Unstructured;

/// Bytes of markup one input can grow to.
const MAX_HTML: usize = 256 << 10;

/// `{n}` is a number.
const PIECES: &[&str] = &[
    "<table>",
    "<table border=1 width={n}% dir=rtl>",
    "</table>",
    "<tr>",
    "<tr><td>x",
    "<tr height=0 style='mso-hide:all'>",
    "</tr>",
    "<td>",
    "<td>x</td>",
    "<td rowspan={n}>",
    "<td rowspan=0>x",
    "<td colspan={n}>",
    "<td colspan={n} rowspan={n}>x",
    "<td colspan={n} style='mso-cell-special:placeholder;border:none'>",
    "<th style='border-top:{n}pt solid red;padding:{n}px' class='a b'>",
    "</td>",
    "<col width={n}>",
    "<colgroup span={n} width={n}>",
    "<thead>",
    "<tbody>",
    "</tfoot>",
    "<caption>x",
    "<style>.a{color:red;font-size:{n}pt} p.b,td.a{width:{n}px}</style>",
    "<style>.a,.b,",
    "{color:#00{n};mso-hide:all}",
    "x:y;",
    "</style>",
    "<p>",
    "<p class=a style='margin-left:{n}pt;text-indent:-{n}pt'>x",
    "</p>",
    "<div>",
    "</div>",
    "<b>",
    "</b>",
    "<i class='a b' style='letter-spacing:{n}pt'>",
    "</i>",
    "<span style='mso-tab-count:{n}'>",
    "</span>",
    "<br>",
    "<ul>",
    "<ol start={n} type=a>",
    "<li value={n}>x",
    "</ol>",
    "<a href='http://x/{n}'>x</a>",
    "<!--[if supportFields]><span style='mso-element:field-begin'></span>PAGE<![endif]-->",
    "<!--[if supportFields]><span style='mso-element:field-end'></span><![endif]-->",
    "<a style='mso-footnote-id:n{n}'><sup style='mso-special-character:footnote'>1</sup></a>",
    "<div style='mso-element:footnote-list'>",
    "<div style='mso-element:footnote' id=n{n}>",
    "<div style='display:none'>",
    "<!--[if !supportLists]-->",
    "<!--",
    "<script>",
    "&nbsp;&#{n};&amp",
    "السلام ",
    "x ",
    "<ruby>",
    "<ruby style='ruby-align:start'>x<rp>(<rt>y</ruby>",
    "<rt>y",
    "<rtc>",
    "</ruby>",
];

pub fn gen_html(u: &mut Unstructured) -> String {
    let mut html = String::new();
    while !u.is_empty() && html.len() < MAX_HTML {
        let Ok(piece) = u.choose(PIECES) else { break };
        let number = match u.int_in_range(0..=7u8).unwrap_or(0) {
            0 => u.arbitrary::<u32>().unwrap_or(0),
            _ => u.int_in_range(0..=70).unwrap_or(0),
        };
        let piece = piece.replace("{n}", &number.to_string());
        let times = match u.int_in_range(0..=15u8).unwrap_or(1) {
            0 => u.int_in_range(0..=5_000).unwrap_or(0),
            1..=4 => u.int_in_range(0..=64).unwrap_or(0),
            _ => 1,
        };
        html.push_str(&piece.repeat(times.min(MAX_HTML / piece.len())));
    }
    html
}
