//! The markup of an HTML text, piece by piece: the ONE scanner behind
//! everything that reads a paste or a `.html` file ([`crate::html_reader`],
//! [`crate::html_hidden`], [`crate::html_css`]).
//!
//! Every function looks at a byte once per call, or stops at the first hit of
//! a search nothing before it could have answered: a caller that goes on
//! where the last piece ended reads the whole input in linear time (issue
//! #654).

use std::borrow::Cow;

/// Elements that hold nothing and have no end tag.
const VOID: [&str; 11] = [
    "br", "hr", "img", "meta", "link", "input", "col", "wbr", "base", "area", "embed",
];

/// One start or end tag.
#[derive(Clone, Debug)]
pub(crate) struct Tag<'h> {
    /// Its `<`, and the byte behind its `>`.
    pub at: usize,
    pub after: usize,
    /// Lower case.
    pub name: Cow<'h, str>,
    pub end: bool,
    /// Nothing is in it: a void element, or one that says so (`<o:p/>`).
    pub closed: bool,
    /// What stands between the brackets: `p class="x"`.
    pub body: &'h str,
}

/// What a `<` starts.
pub(crate) enum Markup<'h> {
    Tag(Tag<'h>),
    /// A comment, without its brackets, and the byte behind it.
    Comment(&'h str, usize),
    /// `<!DOCTYPE …>`, `<![if …]>`, `<?xml …?>`, and the byte behind it.
    Declaration(usize),
    /// The markup is cut off: nothing more can be read.
    Cut,
}

/// What the `<` at `at` starts; `None`: it is text (`a < b`).
pub(crate) fn markup_at(html: &str, at: usize) -> Option<Markup<'_>> {
    let rest = &html[at..];
    if rest.starts_with("<!--") {
        /* `<!-->` is a whole comment. */
        let Some(close) = rest[2..].find("-->") else {
            return Some(Markup::Cut);
        };
        let body = rest.get(4..2 + close).unwrap_or("");
        return Some(Markup::Comment(body, at + 2 + close + 3));
    }
    let end = rest[1..].starts_with('/');
    let open = at + 1 + usize::from(end);
    let first = html[open..].chars().next();
    if !first.is_some_and(|c| c.is_ascii_alphabetic()) {
        if !end && !matches!(first, Some('!' | '?')) {
            return None;
        }
        return Some(match rest.find('>') {
            Some(close) => Markup::Declaration(at + close + 1),
            None => Markup::Cut,
        });
    }
    let Some(close) = tag_close(html, open) else {
        return Some(Markup::Cut);
    };
    let body = html[open..close].trim();
    let name_len = body
        .find(|c: char| c.is_ascii_whitespace() || c == '/')
        .unwrap_or(body.len());
    let name = &body[..name_len];
    let name = if name.bytes().any(|b| b.is_ascii_uppercase()) {
        Cow::Owned(name.to_ascii_lowercase())
    } else {
        Cow::Borrowed(name)
    };
    Some(Markup::Tag(Tag {
        at,
        after: close + 1,
        end,
        closed: VOID.contains(&name.as_ref()) || says_empty(body),
        name,
        body,
    }))
}

/// Whether a tag closes itself: its `/` is no part of a value (`<a
/// href=http://a.b/>` is open).
fn says_empty(body: &str) -> bool {
    body.strip_suffix('/').is_some_and(|b| {
        let last = b.rsplit(|c: char| c.is_ascii_whitespace()).next();
        last.is_none_or(|v| !v.contains('=') || v.ends_with(['"', '\'']))
    })
}

/// The `>` that ends the tag whose name starts at `from`: not one inside a
/// quoted value. A quote nothing closes is a character like any other.
fn tag_close(html: &str, from: usize) -> Option<usize> {
    let bytes = html.as_bytes();
    let mut at = from;
    let mut value = false;
    while let Some(&b) = bytes.get(at) {
        match b {
            b'>' => return Some(at),
            b'=' => value = true,
            b'"' | b'\'' if value => {
                value = false;
                at += html[at + 1..]
                    .find(char::from(b))
                    .map_or(0, |close| close + 1);
            }
            _ if b.is_ascii_whitespace() => {}
            _ => value = false,
        }
        at += 1;
    }
    None
}

/// The first tag at or behind `from`; comments and the text of scripts and
/// style sheets hold none.
pub(crate) fn next_tag(html: &str, mut from: usize) -> Option<Tag<'_>> {
    loop {
        let at = from + html.get(from..)?.find('<')?;
        from = match markup_at(html, at) {
            None => at + 1,
            Some(Markup::Comment(_, after) | Markup::Declaration(after)) => after,
            Some(Markup::Cut) => return None,
            Some(Markup::Tag(tag)) => {
                if tag.end || !matches!(tag.name.as_ref(), "script" | "style") {
                    return Some(tag);
                }
                skip_past_close(html, tag.after, &tag.name)?
            }
        };
    }
}

/// The byte behind the first `</name …>` at or behind `from`; `None`: the
/// element is never closed.
pub(crate) fn skip_past_close(html: &str, from: usize, name: &str) -> Option<usize> {
    let mut at = from;
    loop {
        at += html.get(at..)?.find("</")?;
        let named = &html.as_bytes()[at + 2..];
        if named
            .get(..name.len())
            .is_some_and(|n| n.eq_ignore_ascii_case(name.as_bytes()))
            && named
                .get(name.len())
                .is_none_or(|&b| b == b'>' || b == b'/' || b.is_ascii_whitespace())
        {
            return Some(at + html[at..].find('>')? + 1);
        }
        at += 2;
    }
}

/// The attributes of a tag: `(name, value)`, a value without its quotes, its
/// character references not decoded.
pub(crate) fn attributes(body: &str) -> impl Iterator<Item = (&str, &str)> {
    let mut rest = body
        .split_once(|c: char| c.is_ascii_whitespace())
        .map_or("", |(_, r)| r);
    std::iter::from_fn(move || {
        rest = rest.trim_start_matches(|c: char| c.is_ascii_whitespace() || c == '/');
        if rest.is_empty() {
            return None;
        }
        /* A `=` in front of a name belongs to it, as in HTML. */
        let stop = |c: char| c.is_ascii_whitespace() || c == '=' || c == '/';
        let mut behind_first = rest.char_indices().skip(1);
        let len = behind_first
            .find(|&(_, c)| stop(c))
            .map_or(rest.len(), |(at, _)| at);
        let (name, behind) = rest.split_at(len);
        let Some(value) = behind.trim_start().strip_prefix('=') else {
            rest = behind;
            return Some((name, ""));
        };
        let value = value.trim_start();
        let quoted = value.strip_prefix(['"', '\'']).and_then(|v| {
            let quote = value.chars().next()?;
            v.split_once(quote)
        });
        let (value, behind) = quoted.unwrap_or_else(|| {
            value
                .split_once(|c: char| c.is_ascii_whitespace())
                .unwrap_or((value, ""))
        });
        rest = behind;
        Some((name, value))
    })
}

/// The value of attribute `name` as the markup has it.
pub(crate) fn raw_attr<'b>(body: &'b str, name: &str) -> Option<&'b str> {
    attributes(body)
        .find(|(n, _)| n.eq_ignore_ascii_case(name))
        .map(|(_, value)| value)
}

/// The value of attribute `name`, its character references decoded (issue
/// #713: the writers escape every attribute value).
pub(crate) fn attr<'b>(body: &'b str, name: &str) -> Option<Cow<'b, str>> {
    raw_attr(body, name).map(decode_entities)
}

/// The names of the characters U+00A0 to U+00FF, in order.
const LATIN_1: &str = "nbsp iexcl cent pound curren yen brvbar sect uml copy ordf laquo not shy \
    reg macr deg plusmn sup2 sup3 acute micro para middot cedil sup1 ordm raquo frac14 frac12 \
    frac34 iquest Agrave Aacute Acirc Atilde Auml Aring AElig Ccedil Egrave Eacute Ecirc Euml \
    Igrave Iacute Icirc Iuml ETH Ntilde Ograve Oacute Ocirc Otilde Ouml times Oslash Ugrave \
    Uacute Ucirc Uuml Yacute THORN szlig agrave aacute acirc atilde auml aring aelig ccedil \
    egrave eacute ecirc euml igrave iacute icirc iuml eth ntilde ograve oacute ocirc otilde ouml \
    divide oslash ugrave uacute ucirc uuml yacute thorn yuml";

/// The other names of HTML 4 (its symbol and special sets), each followed by
/// its character.
const NAMED: &str = "amp & lt < gt > quot \" apos ' OElig Œ oelig œ Scaron Š scaron š Yuml Ÿ \
    fnof ƒ circ ˆ tilde ˜ Alpha Α Beta Β Gamma Γ Delta Δ Epsilon Ε Zeta Ζ Eta Η Theta Θ Iota Ι \
    Kappa Κ Lambda Λ Mu Μ Nu Ν Xi Ξ Omicron Ο Pi Π Rho Ρ Sigma Σ Tau Τ Upsilon Υ Phi Φ Chi Χ \
    Psi Ψ Omega Ω alpha α beta β gamma γ delta δ epsilon ε zeta ζ eta η theta θ iota ι kappa κ \
    lambda λ mu μ nu ν xi ξ omicron ο pi π rho ρ sigmaf ς sigma σ tau τ upsilon υ phi φ chi χ \
    psi ψ omega ω thetasym ϑ upsih ϒ piv ϖ ndash – mdash — lsquo ‘ rsquo ’ sbquo ‚ ldquo “ \
    rdquo ” bdquo „ dagger † Dagger ‡ bull • hellip … permil ‰ prime ′ Prime ″ lsaquo ‹ \
    rsaquo › oline ‾ frasl ⁄ euro € image ℑ weierp ℘ real ℜ trade ™ alefsym ℵ larr ← uarr ↑ \
    rarr → darr ↓ harr ↔ crarr ↵ lArr ⇐ uArr ⇑ rArr ⇒ dArr ⇓ hArr ⇔ forall ∀ part ∂ exist ∃ \
    empty ∅ nabla ∇ isin ∈ notin ∉ ni ∋ prod ∏ sum ∑ minus − lowast ∗ radic √ prop ∝ infin ∞ \
    ang ∠ and ∧ or ∨ cap ∩ cup ∪ int ∫ there4 ∴ sim ∼ cong ≅ asymp ≈ ne ≠ equiv ≡ le ≤ ge ≥ \
    sub ⊂ sup ⊃ nsub ⊄ sube ⊆ supe ⊇ oplus ⊕ otimes ⊗ perp ⊥ sdot ⋅ lceil ⌈ rceil ⌉ lfloor ⌊ \
    rfloor ⌋ lang 〈 rang 〉 loz ◊ spades ♠ clubs ♣ hearts ♥ diams ♦";

/// The spaces and marks among the names of HTML 4, which cannot stand in
/// [`NAMED`].
const INVISIBLE: [(&str, char); 7] = [
    ("ensp", '\u{2002}'),
    ("emsp", '\u{2003}'),
    ("thinsp", '\u{2009}'),
    ("zwnj", '\u{200C}'),
    ("zwj", '\u{200D}'),
    ("lrm", '\u{200E}'),
    ("rlm", '\u{200F}'),
];

/// What a reference to 0x80 to 0x9F means: the characters Windows has there
/// (HTML's "numeric character reference end state"). `\0`: none.
const WINDOWS_1252: [char; 32] = [
    '€', '\0', '‚', 'ƒ', '„', '…', '†', '‡', 'ˆ', '‰', 'Š', '‹', 'Œ', '\0', 'Ž', '\0', '\0', '‘',
    '’', '“', '”', '•', '–', '—', '˜', '™', 'š', '›', 'œ', '\0', 'ž', 'Ÿ',
];

fn named_char(name: &str) -> Option<char> {
    /* The first of LATIN_1 is by far the most frequent. */
    let latin = |name| LATIN_1.split_ascii_whitespace().position(|n| n == name);
    if name == "nbsp" {
        return Some('\u{A0}');
    }
    let mut words = NAMED.split_ascii_whitespace();
    while let (Some(n), Some(c)) = (words.next(), words.next()) {
        if n == name {
            return c.chars().next();
        }
    }
    if let Some((_, c)) = INVISIBLE.iter().find(|(n, _)| *n == name) {
        return Some(*c);
    }
    char::from_u32(0xA0 + u32::try_from(latin(name)?).ok()?)
}

fn numbered_char(number: &str) -> Option<char> {
    let code = match number.strip_prefix(['x', 'X']) {
        Some(hex) => u32::from_str_radix(hex, 16).ok()?,
        None => number.parse().ok()?,
    };
    match code {
        0x80..=0x9F => match WINDOWS_1252[code as usize - 0x80] {
            '\0' => char::from_u32(code),
            c => Some(c),
        },
        _ => char::from_u32(code),
    }
}

/// `s` with its character references read: the numeric ones and the names of
/// HTML 4. What is none stays as it stands (`R&D`).
pub(crate) fn decode_entities(s: &str) -> Cow<'_, str> {
    if !s.contains('&') {
        return Cow::Borrowed(s);
    }
    let mut out = String::with_capacity(s.len());
    let mut rest = s;
    while let Some(amp) = rest.find('&') {
        out.push_str(&rest[..amp]);
        rest = &rest[amp..];
        /* Issue #592 - the entity's `;` must sit within the first 12 BYTES.
        Search the bytes, never `rest[..12]`: a byte index is not a char
        boundary when a multi-byte letter straddles it (`R&amp;` followed by
        Arabic text), and slicing there panics. `;` is ASCII, so `semi`
        itself is on a boundary and so is `&rest[1..semi]` below. */
        let reference = rest
            .bytes()
            .take(12)
            .position(|b| b == b';')
            .and_then(|semi| {
                let name = &rest[1..semi];
                let c = match name.strip_prefix('#') {
                    Some(number) => numbered_char(number),
                    None => named_char(name),
                };
                c.map(|c| (c, semi + 1))
            });
        let (c, len) = reference.unwrap_or(('&', 1));
        out.push(c);
        rest = &rest[len..];
    }
    out.push_str(rest);
    Cow::Owned(out)
}
