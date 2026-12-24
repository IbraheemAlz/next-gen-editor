//! Issue #295 — every tracked-change annotation id a save emits is unique
//! across the saved package.
//!
//! Regenerated content never prints an annotation `w:id` directly. It
//! prints a TOKEN: [`token`]`(Some(n))` — KEEP `n` — for an id the model
//! carries (a source `<w:ins w:id>`, a run's `<w:rPrChange w:id>` riding
//! its grab bag or its verbatim `<w:rPr>` bytes, a `<w:pPrChange>`, …),
//! and [`token`]`(None)` — FRESH — for one the writer has to mint (an
//! engine-made revision). [`tokenize_annotations`] turns the literal ids
//! of a regenerated paragraph / table into KEEP tokens after the fact, so
//! every byte path (verbatim source run properties included) is covered.
//! Once every regenerated part of a save is built, [`finalize`] resolves
//! the tokens over all of them together:
//!
//! - an id that passthrough bytes spell literally (clean paragraphs and
//!   tables, positioned range markers) is TAKEN in its part — those
//!   bytes cannot change;
//! - a KEEP `n` keeps `n` the first time it is resolved, in document
//!   order, unless its own part spells `n` literally;
//! - every other token gets the next id above every id the package uses
//!   (the parts the save does not regenerate included), so a minted id
//!   collides with nothing; behind [`LARGEST_ID`] the lowest free one.
//!
//! Fidelity first: only duplicates the save itself would create are
//! resolved — two parts the SOURCE already gave one id keep it.
//!
//! So a run split in two — sub-range formatting, a paragraph split, a
//! writer cut at a revision / hyperlink / field boundary — writes its
//! `<w:rPrChange>` with the source id on the first half and a fresh id on
//! the other; a wrapper re-opened around a hyperlink gets its own id; and
//! engine-made revisions no longer share the old per-paragraph `1, 2, …`
//! fallback (nor a paragraph mark the `w:id="0"` one). A save that
//! regenerates nothing carries no token and is left untouched.
//!
//! Range markers (`<w:moveFromRangeStart/End>`, …) are never tokenized:
//! an end shares its start's id, and both are positioned verbatim bytes.
//!
//! Issue #656 — a token cannot be forged by document content, on two
//! counts. It is spelled with two C0 controls XML 1.0 cannot carry, raw
//! or referenced: every text / attribute writer replaces such a character
//! with U+FFFD (`push_escaped` / `push_escaped_attr`, issue #467) and the
//! reader's well-formedness repair does the same to source bytes (issue
//! #439), so the only place one appears is where [`token`] wrote it. And
//! a token is only ever read where [`token`] writes it — as the WHOLE
//! `w:id` value of an annotation start tag ([`start_tags`] skips
//! character data, comments, processing instructions and CDATA, and
//! reads attributes as attributes). The old Private Use delimiters
//! (U+E000 / U+E001) were ordinary text — icon fonts start their glyphs
//! there — and every scan took them for a token wherever they stood.

use std::collections::HashSet;

/// The token delimiters (issue #656): C0 controls, which no XML 1.0
/// document can carry — never document text, never source bytes.
const OPEN_BYTE: u8 = 0x01;
const CLOSE_BYTE: u8 = 0x02;
const OPEN: char = OPEN_BYTE as char;
const CLOSE: char = CLOSE_BYTE as char;

/// The elements whose `w:id` is a tracked-change annotation id (one id
/// space in WordprocessingML). Range starts / ends are listed separately:
/// their ids are reserved but never rewritten.
const ANNOTATIONS: &[&[u8]] = &[
    b"w:ins",
    b"w:del",
    b"w:moveFrom",
    b"w:moveTo",
    b"w:rPrChange",
    b"w:pPrChange",
    b"w:sectPrChange",
    b"w:numberingChange",
    b"w:tblPrChange",
    b"w:tblPrExChange",
    b"w:tblGridChange",
    b"w:trPrChange",
    b"w:tcPrChange",
    b"w:cellIns",
    b"w:cellDel",
    b"w:cellMerge",
];

/// The largest id Word reads: a signed number of 32 bits.
const LARGEST_ID: u32 = i32::MAX as u32;

const RANGE_MARKERS: &[&[u8]] = &[
    b"w:moveFromRangeStart",
    b"w:moveFromRangeEnd",
    b"w:moveToRangeStart",
    b"w:moveToRangeEnd",
    b"w:customXmlInsRangeStart",
    b"w:customXmlDelRangeStart",
    b"w:customXmlMoveFromRangeStart",
    b"w:customXmlMoveToRangeStart",
];

/// The `w:id` value regenerated content writes: KEEP `id`, or FRESH.
pub(super) fn token(id: Option<u32>) -> String {
    match id {
        Some(n) => format!("{OPEN}{n}{CLOSE}"),
        None => format!("{OPEN}{CLOSE}"),
    }
}

/// Issue #306 — the start tag `tag` of an annotation, as a file spells it and
/// without its end, with [`token`]`(id)` for its id.
pub(super) fn with_token(tag: &str, id: Option<u32>) -> String {
    let mut out = tag.to_owned();
    let Some(found) = start_tags(tag.as_bytes()).next() else {
        return out;
    };
    match found.id {
        Some((s, e, _)) => out.replace_range(s..e, &token(id)),
        None => out.insert_str(1 + found.name.len(), &format!(" w:id=\"{}\"", token(id))),
    }
    out
}

/// Issue #282 — `xml` with every token written as the number it stands
/// for (a KEEP `n` as `n`, a FRESH one as `0`): what a re-read of
/// not-yet-finalized content sees, for verification only. Issue #656 —
/// the same tokens [`finalize`] resolves ([`token_spans`]), nothing else.
pub(super) fn detokenize(xml: &str) -> String {
    let spans = token_spans(xml.as_bytes());
    if spans.is_empty() {
        return xml.to_owned();
    }
    let mut out = String::with_capacity(xml.len());
    let mut cursor = 0;
    for (s, e, keep) in spans {
        /* Token bounds sit right inside an attribute's ASCII quotes. */
        out.push_str(&xml[cursor..s]);
        match keep {
            Some(n) => out.push_str(&n.to_string()),
            None => out.push('0'),
        }
        cursor = e;
    }
    out.push_str(&xml[cursor..]);
    out
}

/// Every annotation start tag in `xml[from..]` whose `w:id` is a literal
/// number: rewrite the number into a KEEP token. Range markers and
/// already-tokenized ids are left alone.
pub(super) fn tokenize_annotations(xml: &mut String, from: usize) {
    let mut edits: Vec<(usize, usize, u32)> = Vec::new();
    for tag in start_tags(&xml.as_bytes()[from..]) {
        if !ANNOTATIONS.contains(&tag.name) {
            continue;
        }
        if let Some((s, e, IdValue::Literal(n))) = tag.id {
            edits.push((from + s, from + e, n));
        }
    }
    for (s, e, n) in edits.into_iter().rev() {
        xml.replace_range(s..e, &token(Some(n)));
    }
}

/// Resolve every token in `parts` (document order: the first part first);
/// `reserved` adds the annotation ids of the parts the save passes through
/// untouched. A KEEP `n` keeps `n` unless the same part spells `n`
/// literally or an earlier KEEP already claimed it (a duplicate this save
/// would introduce); every other token gets an id above every id of the
/// package, or behind the last one Word reads the lowest free one — so a
/// fresh id never collides with anything. An id two parts
/// of the SOURCE already shared is left as the source had it (fidelity
/// first: only duplicates the save would create are resolved). A no-op —
/// not a byte changed — when no part carries a token.
pub(super) fn finalize(parts: &mut [&mut Vec<u8>], reserved: &HashSet<u32>) {
    if !parts.iter().any(|p| may_hold_tokens(p)) {
        return;
    }
    let mut used = reserved.clone();
    let mut literals: Vec<HashSet<u32>> = Vec::with_capacity(parts.len());
    for p in parts.iter() {
        let mut own = HashSet::new();
        for tag in start_tags(p) {
            let annotation = ANNOTATIONS.contains(&tag.name);
            let known = annotation || RANGE_MARKERS.contains(&tag.name);
            match tag.id {
                Some((_, _, IdValue::Literal(n))) if known => {
                    own.insert(n);
                    used.insert(n);
                }
                Some((_, _, IdValue::Keep(n))) if annotation => {
                    used.insert(n);
                }
                _ => {}
            }
        }
        literals.push(own);
    }
    let largest = used.iter().copied().max().unwrap_or(0);
    let mut next = largest.saturating_add(1);
    let mut fresh = || -> u32 {
        loop {
            /* A file may name an id at the end of what Word reads. */
            if next > LARGEST_ID {
                next = 1;
            }
            let id = next;
            next += 1;
            if used.insert(id) {
                return id;
            }
        }
    };
    let mut assigned: HashSet<u32> = HashSet::new();
    for (p, own) in parts.iter_mut().zip(&literals) {
        let spans = token_spans(p);
        if spans.is_empty() {
            continue;
        }
        let mut out = Vec::with_capacity(p.len());
        let mut cursor = 0;
        for (s, e, keep) in spans {
            out.extend_from_slice(&p[cursor..s]);
            let id = match keep {
                Some(n) if !own.contains(&n) && assigned.insert(n) => n,
                /* No id of the package: collides with nothing. */
                _ => {
                    let c = fresh();
                    assigned.insert(c);
                    c
                }
            };
            out.extend_from_slice(id.to_string().as_bytes());
            cursor = e;
        }
        out.extend_from_slice(&p[cursor..]);
        **p = out;
    }
}

/// [`finalize`] for one standalone part (a part built outside a package
/// save — unit tests).
#[cfg(test)]
pub(super) fn finalize_one(xml: String) -> String {
    let mut bytes = xml.into_bytes();
    finalize(&mut [&mut bytes], &HashSet::new());
    String::from_utf8(bytes).expect("finalize replaces tokens by ASCII digits")
}

/// Every literal annotation / range-marker id in `xml` — what a part the
/// save passes through untouched reserves.
pub(super) fn literal_ids(xml: &[u8], into: &mut HashSet<u32>) {
    for tag in start_tags(xml) {
        if (ANNOTATIONS.contains(&tag.name) || RANGE_MARKERS.contains(&tag.name))
            && let Some((_, _, IdValue::Literal(n))) = tag.id
        {
            into.insert(n);
        }
    }
}

/// Cheap pre-check: no token without its opening byte.
fn may_hold_tokens(xml: &[u8]) -> bool {
    xml.contains(&OPEN_BYTE)
}

/// Issue #656 — `(value start, value end, KEEP id)` of every token in
/// `xml`, in document order: the `w:id` value of an annotation start tag
/// that is exactly [`token`]'s spelling (`None` = FRESH). The ONE reading
/// [`finalize`] and [`detokenize`] share.
fn token_spans(xml: &[u8]) -> Vec<(usize, usize, Option<u32>)> {
    if !may_hold_tokens(xml) {
        return Vec::new();
    }
    start_tags(xml)
        .filter(|tag| ANNOTATIONS.contains(&tag.name))
        .filter_map(|tag| match tag.id? {
            (s, e, IdValue::Keep(n)) => Some((s, e, Some(n))),
            (s, e, IdValue::Fresh) => Some((s, e, None)),
            _ => None,
        })
        .collect()
}

fn find(hay: &[u8], needle: &[u8]) -> Option<usize> {
    hay.windows(needle.len()).position(|w| w == needle)
}

#[derive(Clone, Copy)]
enum IdValue {
    Literal(u32),
    Keep(u32),
    Fresh,
    Other,
}

struct StartTag<'a> {
    name: &'a [u8],
    /// `(value start, value end, value)` of the tag's `w:id` attribute.
    id: Option<(usize, usize, IdValue)>,
}

/// Every `<w:…` start tag of `xml`, in document order. Issue #656 — read
/// as markup, never as a byte pattern: character data, end tags,
/// comments, processing instructions, CDATA sections and declarations
/// are skipped whole, and a tag ends at the first `>` outside a quoted
/// attribute value — so neither text nor a commented-out element is ever
/// taken for a tag.
fn start_tags(xml: &[u8]) -> impl Iterator<Item = StartTag<'_>> {
    let mut i = 0;
    std::iter::from_fn(move || {
        loop {
            let at = i + xml.get(i..)?.iter().position(|&b| b == b'<')?;
            let rest = &xml[at..];
            for (open, close) in [
                (&b"<!--"[..], &b"-->"[..]),
                (b"<![CDATA[", b"]]>"),
                (b"<?", b"?>"),
            ] {
                if rest.starts_with(open) {
                    let from = at + open.len();
                    i = from + find(&xml[from..], close)? + close.len();
                    break;
                }
            }
            if i > at {
                continue;
            }
            let tag_end = tag_end(xml, at + 1);
            i = tag_end.max(at + 1);
            if !rest.starts_with(b"<w:") {
                /* An end tag, a declaration or another prefix's tag. */
                continue;
            }
            let name_start = at + 1;
            let name_len = xml[name_start..tag_end]
                .iter()
                .position(|&b| b.is_ascii_whitespace() || b == b'/')
                .unwrap_or(tag_end - name_start);
            return Some(StartTag {
                name: &xml[name_start..name_start + name_len],
                id: id_attr(xml, name_start + name_len, tag_end),
            });
        }
    })
}

/// The `>` that ends the tag whose name starts at `from`: the first one
/// outside a quoted attribute value (`xml.len()` when the tag never ends).
pub(super) fn tag_end(xml: &[u8], from: usize) -> usize {
    let mut quote: Option<u8> = None;
    for (k, &b) in xml[from..].iter().enumerate() {
        match quote {
            Some(q) if b == q => quote = None,
            Some(_) => {}
            None if b == b'"' || b == b'\'' => quote = Some(b),
            None if b == b'>' => return from + k,
            None => {}
        }
    }
    xml.len()
}

/// The `w:id` attribute value within `xml[from..to)` (one start tag's
/// attribute list).
fn id_attr(xml: &[u8], from: usize, to: usize) -> Option<(usize, usize, IdValue)> {
    let (s, e) = attr_span(xml, from, to, b"w:id")?;
    Some((s, e, id_value(&xml[s..e])))
}

/// Where the value of the attribute `wanted` stands within `xml[from..to)`
/// (one start tag's attribute list). Issue #656 — the list is read attribute
/// by attribute (`name = "value"`), so a ` w:id='7'` spelled INSIDE another
/// value (an author's name) is never taken for the tag's id; a malformed list
/// ends the read.
pub(super) fn attr_span(
    xml: &[u8],
    from: usize,
    to: usize,
    wanted: &[u8],
) -> Option<(usize, usize)> {
    let skip_ws = |mut j: usize| {
        while j < to && xml[j].is_ascii_whitespace() {
            j += 1;
        }
        j
    };
    let mut j = from;
    loop {
        j = skip_ws(j);
        if j >= to || xml[j] == b'/' {
            return None;
        }
        let name_start = j;
        while j < to && !xml[j].is_ascii_whitespace() && xml[j] != b'=' && xml[j] != b'/' {
            j += 1;
        }
        let name = &xml[name_start..j];
        j = skip_ws(j);
        if j >= to || xml[j] != b'=' {
            return None;
        }
        j = skip_ws(j + 1);
        let quote = *xml.get(j).filter(|_| j < to)?;
        if quote != b'"' && quote != b'\'' {
            return None;
        }
        let vs = j + 1;
        let ve = vs + xml[vs..to].iter().position(|&b| b == quote)?;
        if name == wanted {
            return Some((vs, ve));
        }
        j = ve + 1;
    }
}

/// What one `w:id` value says: [`token`]'s KEEP / FRESH spelling, a
/// literal number, or anything else.
fn id_value(value: &[u8]) -> IdValue {
    if let Some(inner) = value
        .strip_prefix(&[OPEN_BYTE][..])
        .and_then(|v| v.strip_suffix(&[CLOSE_BYTE][..]))
    {
        if inner.is_empty() {
            return IdValue::Fresh;
        }
        return digits(inner).map_or(IdValue::Other, IdValue::Keep);
    }
    digits(value).map_or(IdValue::Other, IdValue::Literal)
}

/// A non-empty all-ASCII-digit value that fits a `u32`.
fn digits(value: &[u8]) -> Option<u32> {
    if value.is_empty() || !value.iter().all(u8::is_ascii_digit) {
        return None;
    }
    std::str::from_utf8(value).ok()?.parse().ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A file may name an id at the very end of what Word reads: the new ones
    /// are still numbers Word reads, and nobody else's.
    #[test]
    fn a_new_id_is_free_and_one_that_word_reads() {
        for taken in [LARGEST_ID - 1, LARGEST_ID, u32::MAX] {
            let fresh = with_token("<w:ins", None) + ">x</w:ins>";
            let xml = format!("<w:del w:id=\"{taken}\"/>{fresh}{fresh}<w:ins w:id=\"1\"/>");
            let out = finalize_one(xml);
            let ids: Vec<u32> = start_tags(out.as_bytes())
                .filter_map(|tag| match tag.id {
                    Some((_, _, IdValue::Literal(n))) => Some(n),
                    _ => None,
                })
                .collect();
            assert_eq!(ids.len(), 4, "{out}");
            assert_eq!((ids[0], ids[3]), (taken, 1), "{out}");
            assert_eq!(ids.iter().collect::<HashSet<_>>().len(), 4, "{out}");
            assert!(ids[1].max(ids[2]) <= LARGEST_ID, "{out}");
        }
    }
}
