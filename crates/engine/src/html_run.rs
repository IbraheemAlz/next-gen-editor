//! What a run of text looks like, into HTML and out of it: the ONE writer
//! ([`push_run`], for the clipboard and the exported file) and the ONE reader
//! ([`RunLook::enter`]). What one of them spells, the other knows.
//!
//! CSS has one font, size, weight and slant for a run, the model two (Latin
//! text, and Arabic or Hebrew text). The plain declarations therefore say
//! what the run's own text shows, and Word's `mso-bidi-…` / `mso-ansi-…` the
//! other half where it differs.

use crate::clearing_break::BreakClear;
use crate::html::{
    color_to_hex, css_background_color, css_color_value, css_font_family, css_font_size_pt,
    push_attr, twips_to_css_pt,
};
use crate::html_css::declarations;
use crate::html_text::push_text_clearing;
use crate::text_ground::{AUTOMATIC, highlight_color, highlight_name};
use crate::{
    DocumentTheme, FontFamily, Ligatures, SpanStyle, UnderlineStyle, VertAlign, html_char_style,
    html_letters,
};

/* ---- writing ----------------------------------------------------------- */

/// A run's look for [`push_run`]: `look` is everything the text shows,
/// `own` (issue #801) the run's own formatting where that names a character
/// style.
#[derive(Clone, Copy)]
pub struct WrittenRun<'a> {
    pub look: &'a SpanStyle,
    pub own: Option<&'a SpanStyle>,
    /// Only browsers read it: with a kind of font for a reader who has not
    /// the one it names.
    pub page: bool,
    /// Issue #1060 — the theme its colours name.
    pub theme: Option<&'a DocumentTheme>,
    /// Issue #1352 — the line breaks of its paragraph that clear a side of the
    /// page.
    pub clears: &'a [(u32, BreakClear)],
}

/// A declaration list being written.
#[derive(Default)]
pub(crate) struct Css(pub(crate) String);

impl Css {
    pub(crate) fn push(&mut self, name: &str, value: &str) {
        self.0.push_str(name);
        self.0.push(':');
        self.0.push_str(value);
        self.0.push(';');
    }
}

/// A family as a CSS value: the faces we ship by their safe names, any other
/// (an author's string) as a quoted string. The whole list is
/// attribute-escaped where it is written. A line break would end the string,
/// and what stands behind it be rules of the page (issue #1173): no control
/// character goes in. `page`: [`WrittenRun::page`].
fn family_css(family: &FontFamily, page: bool) -> String {
    let name = family.display_name();
    let mut out = String::with_capacity(name.len() + 2);
    if matches!(family, FontFamily::Custom { .. }) {
        out.push('"');
        for c in name.chars().filter(|c| !c.is_control()) {
            if matches!(c, '"' | '\\') {
                out.push('\\');
            }
            out.push(c);
        }
        out.push('"');
    } else {
        out.push_str(name);
    }
    if page {
        out.push(',');
        out.push_str(kind_of_font(name));
    }
    out
}

/// CSS's name for the kind of font `name` is, as far as the name tells.
fn kind_of_font(name: &str) -> &'static str {
    const WITH_SERIFS: [&str; 20] = [
        "times",
        "cambria",
        "georgia",
        "garamond",
        "palatino",
        "antiqua",
        "bookman",
        "schoolbook",
        "baskerville",
        "constantia",
        "bodoni",
        "caslon",
        "serif",
        "roman",
        "amiri",
        "naskh",
        "traditional arabic",
        "simplified arabic",
        "typesetting",
        "scheherazade",
    ];
    let name = name.to_ascii_lowercase();
    let has = |words: &[&str]| words.iter().any(|word| name.contains(word));
    if has(&["courier", "consolas", "mono", "typewriter"]) {
        "monospace"
    } else if has(&WITH_SERIFS) && !has(&["sans"]) {
        "serif"
    } else {
        "sans-serif"
    }
}

/// Whether most letters of `text` are of a complex script: they show the
/// `cs` half of the formatting.
fn is_complex(text: &str) -> bool {
    let (mut complex, mut other) = (0usize, 0usize);
    for c in text.chars().filter(|c| c.is_alphabetic()) {
        if text_pipeline::is_complex_script(c) {
            complex += 1;
        } else {
            other += 1;
        }
    }
    complex > other
}

/// `mso-bidi-<name>` / `mso-ansi-<name>`: the half the run's own text does
/// not show, where it is something else.
fn push_other(css: &mut Css, name: &str, complex: bool, value: &str) {
    let half = if complex { "ansi" } else { "bidi" };
    css.push(&format!("mso-{half}-{name}"), value);
}

const fn weight(bold: bool) -> &'static str {
    if bold { "bold" } else { "normal" }
}

const fn slant(italic: bool) -> &'static str {
    if italic { "italic" } else { "normal" }
}

/// An on / off property on its element: what is on is `<tag>` around the
/// text, with the other half's word where that differs; what is off says so
/// in the `<span>`.
fn push_flag<'t>(
    (shown, other): (Option<bool>, Option<bool>),
    (tag, name): (&'t str, &str),
    word: fn(bool) -> &'static str,
    complex: bool,
    css: &mut Css,
    tags: &mut Vec<(&'t str, String)>,
) {
    let differs = other.filter(|o| shown != Some(*o));
    if shown == Some(true) {
        let mut own = Css::default();
        if let Some(o) = differs {
            push_other(&mut own, name, complex, word(o));
        }
        tags.push((tag, own.0));
        return;
    }
    if shown == Some(false) {
        css.push(name, word(false));
    }
    if let Some(o) = differs {
        push_other(css, name, complex, word(o));
    }
}

/// The CSS and the elements of a run whose text is `text`.
fn markup(run: WrittenRun<'_>, text: &str) -> (String, Vec<(&'static str, String)>) {
    let s = run.look;
    let mut css = Css::default();
    let mut tags = Vec::new();
    let differs = s.font_size != s.font_size_cs
        || s.bold != s.bold_cs
        || s.italic != s.italic_cs
        || s.font_family != s.font_family_cs;
    let complex = differs && is_complex(text);
    if let Some(c) = s.resolve_color(run.theme) {
        css.push("color", &color_to_hex(c));
    } else if s.color.is_some() {
        /* Issue #1070 — automatic, whatever the style says: Word's word. */
        css.push("color", "windowtext");
    }
    if let Some(c) = s.shading(run.theme) {
        css.push("background-color", &color_to_hex(c));
        /* Issue #1026 — Word's word for a highlight: a background without it
        is shading. */
        if s.highlight == Some(c) {
            css.push("mso-highlight", &color_to_hex(c));
        }
    }
    let latin = s.font_family.clone().or_else(|| {
        s.raw_font_family
            .as_deref()
            .and_then(FontFamily::from_display_name)
    });
    let (family, other) = if complex {
        (&s.font_family_cs, &latin)
    } else {
        (&latin, &s.font_family_cs)
    };
    if let Some(f) = family {
        css.push("font-family", &family_css(f, run.page));
    }
    if let Some(f) = other.as_ref().filter(|f| family.as_ref() != Some(f)) {
        let f = family_css(f, run.page);
        if complex {
            css.push("mso-ascii-font-family", &f);
            css.push("mso-hansi-font-family", &f);
        } else {
            css.push("mso-bidi-font-family", &f);
        }
    }
    let halves = |latin, cs| if complex { (cs, latin) } else { (latin, cs) };
    let (size, other) = halves(s.font_size, s.font_size_cs);
    if let Some(pt) = size {
        css.push("font-size", &format!("{pt}pt"));
    }
    if let Some(pt) = other.filter(|o| size != Some(*o)) {
        push_other(&mut css, "font-size", complex, &format!("{pt}pt"));
    }
    let halves = |latin, cs| if complex { (cs, latin) } else { (latin, cs) };
    push_flag(
        halves(s.bold, s.bold_cs),
        ("b", "font-weight"),
        weight,
        complex,
        &mut css,
        &mut tags,
    );
    push_flag(
        halves(s.italic, s.italic_cs),
        ("i", "font-style"),
        slant,
        complex,
        &mut css,
        &mut tags,
    );
    match s.underline {
        Some(UnderlineStyle::None) => css.push("text-underline", "none"),
        Some(line) => {
            let own = html_letters::underline_css(s, line, run.theme);
            tags.push(("u", own.0));
        }
        None => {}
    }
    match (s.letters.double_strike, s.strike) {
        (Some(true), _) => {
            let mut own = Css::default();
            own.push("text-line-through", "double");
            own.push("text-decoration-style", "double");
            tags.push(("s", own.0));
        }
        (_, Some(true)) => tags.push(("s", String::new())),
        (_, Some(false)) => css.push("text-line-through", "none"),
        (_, None) => {}
    }
    html_letters::push(&s.letters, run.theme, &mut css);
    if !run.page {
        html_letters::push_typography(&s.typography, &mut css);
    }
    if let Some(caps) = s.caps {
        css.push("text-transform", if caps { "uppercase" } else { "none" });
    }
    if let Some(small) = s.small_caps {
        css.push("font-variant", if small { "small-caps" } else { "normal" });
    }
    if let Some(tw) = s.advanced.spacing_twips {
        css.push("letter-spacing", &twips_to_css_pt(tw));
    }
    if let Some(pct) = s.advanced.scale_pct {
        css.push("mso-font-width", &format!("{pct}%"));
    }
    if let Some(half) = s.advanced.position_half_pt {
        css.push("position", "relative");
        css.push("top", &twips_to_css_pt(half.saturating_mul(-10)));
        css.push("mso-text-raise", &twips_to_css_pt(half.saturating_mul(10)));
    }
    if s.vanish == Some(true) {
        css.push("display", "none");
        css.push("mso-hide", "all");
    }
    match s.vert_align {
        Some(VertAlign::Superscript) => tags.push(("sup", String::new())),
        Some(VertAlign::Subscript) => tags.push(("sub", String::new())),
        Some(VertAlign::Baseline) | None => {}
    }
    (css.0, tags)
}

/// All of `s` as declarations, for text like `text`: [`markup`] where no
/// element can stand.
pub(crate) fn css_look(s: &SpanStyle, text: &str, theme: Option<&DocumentTheme>) -> String {
    let run = WrittenRun {
        look: s,
        own: None,
        page: false,
        theme,
        clears: &[],
    };
    declared_look(run, text)
}

/// [`css_look`] for a page only browsers read: `s` says the same for every
/// text.
pub(crate) fn page_look(s: &SpanStyle, theme: Option<&DocumentTheme>) -> String {
    let run = WrittenRun {
        look: s,
        own: None,
        page: true,
        theme,
        clears: &[],
    };
    declared_look(run, "")
}

fn declared_look(run: WrittenRun<'_>, text: &str) -> String {
    let (css, tags) = markup(run, text);
    let mut css = Css(css);
    let has = |name| tags.iter().any(|(tag, _)| *tag == name);
    let (under, through) = (has("u"), has("s"));
    for (tag, own) in &tags {
        match *tag {
            "b" => css.push("font-weight", weight(true)),
            "i" => css.push("font-style", slant(true)),
            /* One declaration: a second one would replace the first. */
            "u" if through => css.push("text-decoration", "underline line-through"),
            "u" => css.push("text-decoration", "underline"),
            "s" if !under => css.push("text-decoration", "line-through"),
            /* The web's word for how a line is drawn is about both here. */
            "s" => {
                if !own.is_empty() {
                    css.push("text-line-through", "double");
                }
                continue;
            }
            "sup" => css.push("vertical-align", "super"),
            "sub" => css.push("vertical-align", "sub"),
            _ => {}
        }
        css.0.push_str(own);
    }
    css.0
}

/// What stands in front of and behind the text of a run.
fn wrap(run: WrittenRun<'_>, text: &str, out: &mut String, inside: impl FnOnce(&mut String)) {
    let (css, tags) = markup(run, text);
    let span = !css.is_empty() || run.own.is_some();
    if span {
        out.push_str("<span");
        if let Some(own) = run.own {
            html_char_style::push_attrs(own, run.theme, out);
        }
        if !css.is_empty() {
            push_attr(out, "style", &css);
        }
        out.push('>');
    }
    for (tag, css) in &tags {
        out.push('<');
        out.push_str(tag);
        if !css.is_empty() {
            push_attr(out, "style", css);
        }
        out.push('>');
    }
    inside(out);
    for (tag, _) in tags.iter().rev() {
        out.push_str("</");
        out.push_str(tag);
        out.push('>');
    }
    if span {
        out.push_str("</span>");
    }
}

/// Write `text[lo..hi]`, a piece of the paragraph `text`, as a run: a
/// `<span style>` (and its character style, [`html_char_style`]) with
/// `<b>` / `<i>` / `<u>` / `<s>` / `<sup>` / `<sub>` in it.
pub fn push_run(text: &str, (lo, hi): (usize, usize), run: WrittenRun<'_>, out: &mut String) {
    let Some(piece) = text.get(lo..hi).filter(|p| !p.is_empty()) else {
        return;
    };
    wrap(run, piece, out, |out| {
        push_text_clearing(text, (lo, hi), run.clears, out);
    });
}

/// The look of a paragraph's mark as Word writes it: an `<o:p>` in the
/// mark's run. `blank`: the paragraph is empty, and a browser needs a line
/// to show.
pub(crate) fn push_mark(mark: WrittenRun<'_>, blank: bool, out: &mut String) {
    wrap(mark, "", out, |out| {
        out.push_str(if blank {
            "<o:p>&nbsp;</o:p>"
        } else {
            "<o:p></o:p>"
        });
    });
}

/* ---- reading ----------------------------------------------------------- */

/// What the text at one place of the markup looks like.
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct RunLook {
    pub style: SpanStyle,
    /// The text is in a link that says nothing about the look of its text.
    pub plain_link: bool,
}

impl RunLook {
    /// The look inside the element `name` (its tag `body`, its declarations
    /// `css`). `block`: it holds paragraphs, so its background is not the
    /// text's.
    pub(crate) fn enter(&mut self, name: &str, body: &str, css: &str, block: bool) {
        let outer = (self.style.underline, self.style.strike);
        let outer_size = (self.style.font_size, self.style.font_size_cs);
        let outer_fill = self.style.bg_color;
        self.element(name, body);
        let raised = declarations(css).any(|(k, v)| k == "vertical-align" && script(v).is_some())
            || matches!(name, "sup" | "sub");
        let page = is_page_wrapper(css);
        /* The lines this element draws: how it draws them is said of them. */
        let mut through = matches!(name, "s" | "strike" | "del");
        let mut under = matches!(name, "u" | "ins");
        /* Word's word for the line says more than the web's beside it. */
        let named = declarations(css).any(|(k, _)| k == "text-underline");
        for (property, v) in declarations(css) {
            let s = &mut self.style;
            match property.as_ref() {
                "color" => match css_color_value(v) {
                    Some(Some(c)) => {
                        s.color = Some(c);
                        self.plain_link = false;
                    }
                    /* The automatic colour, whatever is around it and
                    whatever its style says ([`settle`]). */
                    Some(None) if says(v, &["windowtext", "initial", "auto"]) => {
                        s.color = Some(AUTOMATIC);
                        self.plain_link = false;
                    }
                    Some(None) => self.plain_link = false,
                    None => {}
                },
                "background" | "background-color" if !block => {
                    if let Some(c) = css_background_color(v)
                        && !(page && c == [255; 4])
                    {
                        s.bg_color = Some(c);
                        s.highlight = None;
                    }
                }
                /* Issue #1026 — the background beside it is the same colour,
                for a reader that knows no highlights. */
                "mso-highlight" if !block => {
                    let color = highlight_color(v).or_else(|| css_background_color(v));
                    if let Some(c) = color.filter(|&c| highlight_name(c).is_some()) {
                        s.highlight = Some(c);
                        s.bg_color = outer_fill;
                    }
                }
                "font-family" => {
                    if let Some(f) = css_font_family(v) {
                        s.font_family_cs = Some(f.clone());
                        s.font_family = Some(f);
                    }
                }
                "mso-ascii-font-family" | "mso-hansi-font-family" => {
                    s.font_family = css_font_family(v).or(s.font_family.take());
                }
                "mso-bidi-font-family" => {
                    s.font_family_cs = css_font_family(v).or(s.font_family_cs.take());
                }
                "font-size" => {
                    if raised && css_font_size_pt(v).is_none() {
                        /* It is small for being raised, which it is here. */
                        continue;
                    }
                    if let Some(latin) = font_size(v, outer_size.0) {
                        s.font_size = Some(latin);
                        s.font_size_cs = font_size(v, outer_size.1).or(Some(latin));
                    }
                }
                "mso-ansi-font-size" => {
                    s.font_size = font_size(v, outer_size.0).or(s.font_size);
                }
                "mso-bidi-font-size" => {
                    s.font_size_cs = font_size(v, outer_size.1).or(s.font_size_cs);
                }
                "font-weight" => self.set_bold(is_bold(v)),
                "mso-ansi-font-weight" => s.bold = is_bold(v).or(s.bold),
                "mso-bidi-font-weight" => s.bold_cs = is_bold(v).or(s.bold_cs),
                "font-style" => self.set_italic(is_italic(v)),
                "mso-ansi-font-style" => s.italic = is_italic(v).or(s.italic),
                "mso-bidi-font-style" => s.italic_cs = is_italic(v).or(s.italic_cs),
                "font" => self.shorthand(v, outer_size),
                "text-decoration" | "text-decoration-line" => {
                    self.plain_link = false;
                    /* CSS: it says which lines this element adds; those of
                    the elements around it stay. */
                    (s.underline, s.strike) = outer;
                    (under, through) = (false, false);
                    for word in v.split_ascii_whitespace() {
                        match word.to_ascii_lowercase().as_str() {
                            "underline" => {
                                under = true;
                                s.underline = Some(line_style(v).unwrap_or(UnderlineStyle::Single));
                            }
                            "line-through" => {
                                through = true;
                                s.strike = Some(true);
                            }
                            /* The colour in the shorthand. */
                            word if under => {
                                if let Some(Some(c)) = css_color_value(word) {
                                    s.letters.line_color = Some(c);
                                }
                            }
                            _ => {}
                        }
                    }
                }
                "text-decoration-style" => {
                    let seen = s.underline.is_some_and(UnderlineStyle::is_visible);
                    if through && !under {
                        if says(v, &["double"]) {
                            s.letters.double_strike = Some(true);
                            s.strike = outer.1;
                        }
                    } else if seen && !named {
                        s.underline = line_style(v).or(s.underline);
                    }
                }
                "text-underline" => {
                    self.plain_link = false;
                    html_letters::read_underline(v, s);
                }
                "text-line-through" if says(v, &["double"]) => {
                    s.letters.double_strike = Some(true);
                    s.strike = outer.1;
                }
                "text-line-through" => s.strike = Some(!says(v, &["none"])),
                "text-transform" => match v.to_ascii_lowercase().as_str() {
                    "uppercase" => s.caps = Some(true),
                    "none" => s.caps = Some(false),
                    _ => {}
                },
                "font-variant" | "font-variant-caps" => {
                    if v.split_ascii_whitespace()
                        .any(|w| says(w, &["small-caps", "all-small-caps"]))
                    {
                        s.small_caps = Some(true);
                    } else if says(v, &["normal"]) {
                        s.small_caps = Some(false);
                    }
                }
                "vertical-align" => s.vert_align = script(v).or(s.vert_align),
                "letter-spacing" => {
                    if let Some(tw) = signed_twips(v) {
                        s.advanced.spacing_twips = Some(tw);
                    }
                }
                "mso-font-width" => {
                    let said = v.strip_suffix('%').and_then(|n| n.trim().parse().ok());
                    let scale = said.and_then(crate::said_char_scale);
                    s.advanced.scale_pct = scale.or(s.advanced.scale_pct);
                }
                "mso-text-raise" => {
                    if let Some(tw) = signed_twips(v) {
                        s.advanced.position_half_pt = Some(tw / 10);
                    }
                }
                name if !block => {
                    html_letters::read(name, v, s);
                }
                _ => {}
            }
        }
        self.style.advanced = self.style.advanced.clamped();
    }

    /// What the element itself means, before its declarations.
    fn element(&mut self, name: &str, body: &str) {
        match name {
            "b" | "strong" | "th" => self.set_bold(Some(true)),
            "i" | "em" | "cite" | "dfn" | "var" | "address" => self.set_italic(Some(true)),
            "u" | "ins" => self.style.underline = Some(UnderlineStyle::Single),
            "s" | "strike" | "del" => self.style.strike = Some(true),
            "sup" => self.style.vert_align = Some(VertAlign::Superscript),
            "sub" => self.style.vert_align = Some(VertAlign::Subscript),
            "mark" => self.style.bg_color = Some([255, 255, 0, 255]),
            "code" | "kbd" | "samp" | "tt" | "pre" => {
                self.style.font_family = css_font_family("Courier New");
                self.style.font_family_cs = self.style.font_family.clone();
            }
            "a" => self.plain_link = true,
            /* A heading's size and weight are its style's. */
            "h1" | "h2" | "h3" | "h4" | "h5" | "h6" => {
                let s = &mut self.style;
                (s.font_size, s.font_size_cs, s.bold, s.bold_cs) = (None, None, None, None);
            }
            "font" => self.font_element(body),
            _ => {}
        }
    }

    /// `<font face="…" size="4" color="…">`.
    fn font_element(&mut self, body: &str) {
        use crate::html_tags::attr;
        const SIZES: [f32; 7] = [7.5, 10.0, 12.0, 13.5, 18.0, 24.0, 36.0];
        let s = &mut self.style;
        if let Some(Some(c)) = attr(body, "color").and_then(|v| css_color_value(&v)) {
            s.color = Some(c);
            self.plain_link = false;
        }
        if let Some(f) = attr(body, "face").and_then(|v| css_font_family(&v)) {
            s.font_family_cs = Some(f.clone());
            s.font_family = Some(f);
        }
        if let Some(v) = attr(body, "size") {
            let v = v.trim();
            let relative = v.starts_with(['+', '-']);
            if let Ok(n) = v.parse::<i32>() {
                let step = if relative { n.saturating_add(3) } else { n }.clamp(1, 7);
                s.font_size = Some(SIZES[step as usize - 1]);
                s.font_size_cs = s.font_size;
            }
        }
    }

    fn set_bold(&mut self, on: Option<bool>) {
        if on.is_some() {
            (self.style.bold, self.style.bold_cs) = (on, on);
        }
    }

    fn set_italic(&mut self, on: Option<bool>) {
        if on.is_some() {
            (self.style.italic, self.style.italic_cs) = (on, on);
        }
    }

    /// The `font` shorthand: `italic bold 12pt/1.5 Arial, serif`.
    fn shorthand(&mut self, v: &str, outer: (Option<f32>, Option<f32>)) {
        let mut rest = v.trim();
        let mut look = RunLook {
            style: self.style.clone(),
            plain_link: self.plain_link,
        };
        look.set_bold(Some(false));
        look.set_italic(Some(false));
        while let Some((word, behind)) = rest
            .split_once(|c: char| c.is_ascii_whitespace())
            .or((!rest.is_empty()).then_some((rest, "")))
        {
            let size = word.split_once('/').map_or(word, |(size, _)| size);
            if let Some(latin) = font_size(size, outer.0) {
                look.style.font_size = Some(latin);
                look.style.font_size_cs = font_size(size, outer.1).or(Some(latin));
                let family = behind.trim_start().trim_start_matches('/');
                if let Some(f) = css_font_family(family) {
                    look.style.font_family_cs = Some(f.clone());
                    look.style.font_family = Some(f);
                }
                *self = look;
                return;
            }
            if says(word, &["bold", "bolder"]) || word.parse::<u16>().is_ok_and(|n| n >= 600) {
                look.set_bold(Some(true));
            } else if says(word, &["italic", "oblique"]) {
                look.set_italic(Some(true));
            } else if says(word, &["small-caps"]) {
                look.style.small_caps = Some(true);
            }
            rest = behind.trim_start();
        }
    }

    /// Into a table: a page without a doctype (every fragment on a
    /// clipboard is one) starts its text over, but for font and colour.
    pub(crate) fn enter_table(&mut self) {
        let s = &mut self.style;
        (s.font_size, s.font_size_cs, s.bold, s.bold_cs) = (None, None, None, None);
        (s.italic, s.italic_cs, s.small_caps) = (None, None, None);
    }
}

pub(crate) fn says(v: &str, words: &[&str]) -> bool {
    words.iter().any(|w| v.trim().eq_ignore_ascii_case(w))
}

/// The page around a selection as Chrome copies it: a `<span>` with the
/// computed style of everything, the white of the page included.
fn is_page_wrapper(css: &str) -> bool {
    declarations(css).any(|(k, v)| k == "float" && says(v, &["none"]))
        && declarations(css).any(|(k, v)| k == "display" && says(v, &["inline"]))
}

fn is_bold(v: &str) -> Option<bool> {
    let v = v.trim();
    if let Ok(n) = v.parse::<f32>() {
        return Some(n >= 600.0);
    }
    if says(v, &["bold", "bolder"]) {
        return Some(true);
    }
    says(v, &["normal", "lighter"]).then_some(false)
}

fn is_italic(v: &str) -> Option<bool> {
    let word = v.split_ascii_whitespace().next()?;
    if says(word, &["italic", "oblique"]) {
        return Some(true);
    }
    says(word, &["normal"]).then_some(false)
}

/// The line a CSS decoration draws, when that is not a single one.
fn line_style(v: &str) -> Option<UnderlineStyle> {
    v.split_ascii_whitespace()
        .find_map(|w| match w.to_ascii_lowercase().as_str() {
            "solid" => Some(UnderlineStyle::Single),
            "double" => Some(UnderlineStyle::Double),
            "dotted" => Some(UnderlineStyle::Dotted),
            "dashed" => Some(UnderlineStyle::Dashed),
            "wavy" => Some(UnderlineStyle::Wavy),
            _ => None,
        })
}

fn script(v: &str) -> Option<VertAlign> {
    if says(v, &["super", "text-top"]) {
        Some(VertAlign::Superscript)
    } else {
        says(v, &["sub"]).then_some(VertAlign::Subscript)
    }
}

/// A `font-size`: an absolute one, or a part of the size around it where
/// that is known.
fn font_size(v: &str, outer: Option<f32>) -> Option<f32> {
    let of_outer = || {
        let v = v.trim();
        let factor = if says(v, &["smaller"]) {
            5.0 / 6.0
        } else if says(v, &["larger"]) {
            1.2
        } else if let Some(n) = v.strip_suffix('%') {
            n.trim().parse::<f32>().ok()? / 100.0
        } else {
            let em = v.len().checked_sub(2).and_then(|at| v.get(at..))?;
            if !em.eq_ignore_ascii_case("em") {
                return None;
            }
            v[..v.len() - 2].trim().parse::<f32>().ok()?
        };
        let pt = outer? * factor;
        (pt.is_finite() && pt > 0.0).then(|| (pt * 2.0).round() / 2.0)
    };
    css_font_size_pt(v)
        .or_else(of_outer)
        .map(crate::clamp_font_size_pt)
}

/// A CSS length that may be negative, in twips.
fn signed_twips(v: &str) -> Option<i32> {
    let v = v.trim();
    let (sign, v) = match v.strip_prefix('-') {
        Some(v) => (-1, v),
        None => (1, v),
    };
    Some(sign * crate::html::css_length_to_twips(v)?)
}

/// `s` without what it says is off where `base`, what the text has without
/// it, has it off already: foreign markup spells every default. `cells` is
/// what the style of the table around it gives text in one cell or another:
/// where any of that is on, "off" says something (issue #1301).
pub(crate) fn settle(s: &mut SpanStyle, cells: &[SpanStyle], base: impl FnOnce() -> SpanStyle) {
    let off = [
        s.bold,
        s.bold_cs,
        s.italic,
        s.italic_cs,
        s.strike,
        s.caps,
        s.small_caps,
    ];
    let (advanced, typography) = (&s.advanced, &s.typography);
    if !off.contains(&Some(false))
        && s.color != Some(AUTOMATIC)
        && s.underline != Some(UnderlineStyle::None)
        && advanced.spacing_twips != Some(0)
        && advanced.position_half_pt != Some(0)
        && advanced.scale_pct != Some(100)
        && typography.kern_from_half_pt != Some(0)
        && typography.ligatures != Some(Ligatures::NONE)
    {
        return;
    }
    let base = base();
    let below = || cells.iter().chain([&base]);
    let flag = |own: &mut Option<bool>, of: fn(&SpanStyle) -> Option<bool>| {
        if *own == Some(false) && below().all(|b| of(b) != Some(true)) {
            *own = None;
        }
    };
    flag(&mut s.bold, |b| b.bold);
    flag(&mut s.bold_cs, |b| b.bold_cs);
    flag(&mut s.italic, |b| b.italic);
    flag(&mut s.italic_cs, |b| b.italic_cs);
    flag(&mut s.strike, |b| b.strike);
    flag(&mut s.caps, |b| b.caps);
    flag(&mut s.small_caps, |b| b.small_caps);
    let colored = |b: &SpanStyle| b.named_color().is_some() || b.color_theme.is_some();
    if s.color == Some(AUTOMATIC) && !below().any(colored) {
        s.color = None;
    }
    let drawn = |b: &SpanStyle| b.underline.is_some_and(UnderlineStyle::is_visible);
    if s.underline == Some(UnderlineStyle::None) && !below().any(drawn) {
        s.underline = None;
    }
    let plain = |own: &mut Option<i32>, of: fn(&SpanStyle) -> Option<i32>| {
        if *own == Some(0) && below().all(|b| of(b).unwrap_or(0) == 0) {
            *own = None;
        }
    };
    plain(&mut s.advanced.spacing_twips, |b| b.advanced.spacing_twips);
    plain(&mut s.advanced.position_half_pt, |b| {
        b.advanced.position_half_pt
    });
    let full = |b: &SpanStyle| b.advanced.scale_pct.unwrap_or(100) == 100;
    if s.advanced.scale_pct == Some(100) && below().all(full) {
        s.advanced.scale_pct = None;
    }
    /* Text of which nothing says it has both (`typography`). */
    let (own, all) = (&mut s.typography, base.typography.spelled_out());
    let cells = || cells.iter().map(|cell| cell.typography);
    if own.kern_from_half_pt == Some(0)
        && all.kern_from_half_pt == Some(0)
        && cells().all(|c| c.kern_from_half_pt.unwrap_or(0) == 0)
    {
        own.kern_from_half_pt = None;
    }
    let unjoined = |kinds: Option<Ligatures>| kinds.is_none_or(|k| k == Ligatures::NONE);
    if own.ligatures == Some(Ligatures::NONE)
        && unjoined(all.ligatures)
        && cells().all(|c| unjoined(c.ligatures))
    {
        own.ligatures = None;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_name_of_a_font_stays_one_string_of_the_sheet() {
        let name = "A\n}body{background:url(https://host/x)}p{x:\r\u{c}\"\\B";
        let family = FontFamily::Custom {
            id: "a".into(),
            display: name.into(),
        };
        for page in [false, true] {
            let css = family_css(&family, page);
            assert!(!css.contains(char::is_control), "{css:?}");
            let string = r#""A}body{background:url(https://host/x)}p{x:\"\\B""#;
            assert!(css.starts_with(string), "{css:?}");
        }
    }
}
