//! The root of a part that is written again (issues #112 / #136): its start
//! tag as the source part spells it, with a binding for every prefix the
//! content written into it uses. A part that uses a prefix nobody binds is no
//! XML document, and the save gate refuses the whole file for it.

use super::{WRITE_FAMILY, omml, revision_ids};
use crate::opc::well_formed::binding_for;
use crate::schema::NsFamily;
use crate::schema::family::uri_in;
use crate::schema::grab_bag::unbound_prefixes;

/// The attributes of a root: names and escaped values.
pub(super) type RootAttrs = [(String, String)];

/// The namespaces the writer's own elements come from (`w` always; `r` for
/// links and references; the DrawingML set for pictures; `wps` for a text box
/// made here).
const OWN: [(&str, &str); 8] = [
    ("w", crate::schema::NS_W),
    (
        "r",
        "http://schemas.openxmlformats.org/officeDocument/2006/relationships",
    ),
    (
        "wp",
        "http://schemas.openxmlformats.org/drawingml/2006/wordprocessingDrawing",
    ),
    ("a", "http://schemas.openxmlformats.org/drawingml/2006/main"),
    (
        "pic",
        "http://schemas.openxmlformats.org/drawingml/2006/picture",
    ),
    (
        "wp14",
        "http://schemas.microsoft.com/office/word/2010/wordprocessingDrawing",
    ),
    ("wps", crate::parts::textbox::NS_WPS),
    ("m", omml::NS_MATH),
];

/// The start tag `tag` of the root around `body` with what it lacks: a binding
/// for each prefix that `body` uses without declaring it itself (Word declares
/// `a` and `pic` on `<a:graphic>` and `<pic:pic>`). One of the writer's own
/// has its namespace. Another has the one of the first root in `known` that
/// binds it (text moved out of the body keeps its `w14:` properties), and a
/// reader may ignore it here where it may there; else the one the prefix is
/// known by, as the reader binds it in a file that forgot to (issue #435).
///
/// A tag that lacks nothing stays as it is.
pub(super) fn complete(tag: &[u8], body: &str, needs_wps: bool, known: &[&RootAttrs]) -> String {
    let mut tag = String::from_utf8_lossy(tag).into_owned();
    let family = WRITE_FAMILY.with(|f| f.get());
    let unbound = unbound_prefixes(body.as_bytes());
    let mut extra = String::new();
    for (prefix, uri) in OWN {
        let used = prefix == "w" || (prefix == "wps" && needs_wps) || unbound.contains(prefix);
        if used && !declares(&tag, prefix) {
            extra.push_str(&binding(prefix, uri_in(uri, family)));
        }
    }
    let mut ignorable = Vec::new();
    for prefix in &unbound {
        if OWN.iter().any(|(own, _)| own == prefix) || declares(&tag, prefix) {
            continue;
        }
        let (uri, ignored) = namespace(prefix, known, family);
        extra.push_str(&binding(prefix, &uri));
        if ignored {
            ignorable.push(prefix.as_str());
        }
    }
    if !ignorable.is_empty() {
        let list = ignorable.join(" ");
        match value_span(&tag, "mc:Ignorable") {
            Some((_, end)) => tag.insert_str(end, &format!(" {list}")),
            None => {
                if !declares(&tag, "mc") && !unbound.contains("mc") {
                    extra.push_str(&binding("mc", &binding_for("mc", family)));
                }
                extra.push_str(&format!(" mc:Ignorable=\"{list}\""));
            }
        }
    }
    let end = ["/>", ">"].iter().find_map(|end| tag.strip_suffix(end));
    if let Some(at) = end.map(str::len) {
        tag.insert_str(at, &extra);
    }
    tag
}

/// How the writer spells the ligatures of a run (issue #912): with a binding of
/// its own, for not every part's root has it.
pub(super) const OWN_LIGATURES: &str =
    "<w14:ligatures xmlns:w14=\"http://schemas.microsoft.com/office/word/2010/wordml\"";

/// `tag`, the start tag of the root around `body`, binding `w14` for the
/// [`OWN_LIGATURES`] in it, which leave it out then: that is how Word has it,
/// and there a program that does not know them is told to pass over them.
/// Nothing changes when the root means something else by the name.
pub(super) fn share_ligatures(tag: &str, body: &mut String) -> String {
    let elsewhere = value_span(tag, "xmlns:w14")
        .is_some_and(|(from, to)| !OWN_LIGATURES.contains(&format!("\"{}\"", &tag[from..to])));
    if elsewhere || !body.contains(OWN_LIGATURES) {
        return tag.to_string();
    }
    *body = body.replace(OWN_LIGATURES, "<w14:ligatures");
    complete(tag.as_bytes(), "<w14:ligatures/>", false, &[])
}

/// The namespace of a `prefix` the writer does not use itself, and whether a
/// reader that does not know it may leave its elements out.
fn namespace(prefix: &str, known: &[&RootAttrs], family: NsFamily) -> (String, bool) {
    let name = format!("xmlns:{prefix}");
    for root in known {
        let Some((_, uri)) = root.iter().find(|(n, _)| *n == name) else {
            continue;
        };
        let ignored = root
            .iter()
            .filter(|(n, _)| n.ends_with(":Ignorable"))
            .any(|(_, list)| list.split_ascii_whitespace().any(|p| p == prefix));
        return (uri.replace('"', "&quot;"), ignored);
    }
    let uri = binding_for(prefix, family).into_owned();
    /* An extension of Word's, or one nobody knows. */
    let ignored = uri.starts_with("urn:x-nge-") || uri.contains("/office/word/20");
    (uri, ignored)
}

fn binding(prefix: &str, uri: &str) -> String {
    format!(" xmlns:{prefix}=\"{uri}\"")
}

/// Whether the start tag `tag` binds `prefix`.
fn declares(tag: &str, prefix: &str) -> bool {
    value_span(tag, &format!("xmlns:{prefix}")).is_some()
}

/// Where the value of the attribute `name` stands in the start tag `tag`.
fn value_span(tag: &str, name: &str) -> Option<(usize, usize)> {
    let from = tag.find(|c: char| c.is_ascii_whitespace())?;
    let to = tag.strip_suffix('>').unwrap_or(tag).len();
    revision_ids::attr_span(tag.as_bytes(), from, to, name.as_bytes())
}

#[cfg(test)]
mod tests {
    use super::*;

    const W: &str = "xmlns:w=\"http://schemas.openxmlformats.org/wordprocessingml/2006/main\"";
    const W14: &str = "xmlns:w14=\"http://schemas.microsoft.com/office/word/2010/wordml\"";
    const MC: &str = "xmlns:mc=\"http://schemas.openxmlformats.org/markup-compatibility/2006\"";

    fn completed(tag: &str, body: &str, known: &[&RootAttrs]) -> String {
        complete(tag.as_bytes(), body, false, known)
    }

    fn root(attrs: &[(&str, &str)]) -> Vec<(String, String)> {
        let own = |(name, value): &(&str, &str)| (name.to_string(), value.to_string());
        attrs.iter().map(own).collect()
    }

    #[test]
    fn a_root_that_binds_all_stays_as_it_is() {
        let body = "<w:p><w:r><w:t>a</w:t></w:r><a:x xmlns:a=\"urn:a\"/></w:p>";
        for tag in [
            format!("<w:hdr {W}>"),
            format!("<w:hdr  {}\n >", W.replace('"', "'").replace('=', " = ")),
            format!("<w:hdr {W}/>"),
        ] {
            assert_eq!(completed(&tag, body, &[]), tag);
        }
        let used = "<w:p w14:paraId=\"1\"><r:x/></w:p>";
        let tag = format!("<w:hdr {W14} xmlns:r='urn:r' {W}>");
        assert_eq!(completed(&tag, used, &[]), tag);
    }

    /// Issue #912
    #[test]
    fn ligatures_are_bound_and_excused_by_the_root() {
        let own = format!("<w:r><w:rPr>{OWN_LIGATURES} w14:val=\"all\"/></w:rPr></w:r>");
        let shared = "<w:r><w:rPr><w14:ligatures w14:val=\"all\"/></w:rPr></w:r>";
        let bound = format!("<w:hdr {W} {W14} {MC} mc:Ignorable=\"w14\">");
        for tag in [format!("<w:hdr {W}>"), bound.clone()] {
            let mut body = own.clone();
            let root = share_ligatures(&tag, &mut body);
            assert_eq!(root, bound);
            assert_eq!(body, shared);
        }
        /* A root that means something else by the name, and a text without. */
        let other = format!("<w:hdr {W} xmlns:w14=\"urn:other\">");
        let mut body = own.clone();
        assert_eq!(share_ligatures(&other, &mut body), other);
        assert_eq!(body, own);
        let bare = format!("<w:hdr {W}>");
        assert_eq!(share_ligatures(&bare, &mut "<w:p/>".to_string()), bare);
    }

    #[test]
    fn a_prefix_nobody_bound_is_bound() {
        let link = "<w:hyperlink r:id=\"rId1\"/>";
        let r = "xmlns:r=\"http://schemas.openxmlformats.org/officeDocument/2006/relationships\"";
        assert_eq!(
            completed(&format!("<w:hdr {W}/>"), link, &[]),
            format!("<w:hdr {W} {r}/>")
        );
        /* As another root says, which it may be ignored in. */
        let other = root(&[
            ("xmlns:acme", "urn:acme?a&amp;b"),
            ("mc:Ignorable", "w14 acme"),
            ("xmlns:plain", "urn:plain"),
        ]);
        let body = "<w:p acme:x=\"1\"><plain:y/></w:p>";
        assert_eq!(
            completed(&format!("<w:hdr {W}>"), body, &[&root(&[]), &other]),
            format!(
                "<w:hdr {W} xmlns:acme=\"urn:acme?a&amp;b\" xmlns:plain=\"urn:plain\" {MC} mc:Ignorable=\"acme\">"
            )
        );
        /* Beside what the root lets a reader ignore already. */
        assert_eq!(
            completed(
                &format!("<w:hdr {W} {MC} {W14} mc:Ignorable = 'w14'>"),
                "<acme:y/>",
                &[&other]
            ),
            format!(
                "<w:hdr {W} {MC} {W14} mc:Ignorable = 'w14 acme' xmlns:acme=\"urn:acme?a&amp;b\">"
            )
        );
        /* As the prefix is known, or by a name of no namespace. */
        assert_eq!(
            completed(
                &format!("<w:hdr {W}>"),
                "<w:p w14:paraId=\"1\"/><mc:x/><z:q/>",
                &[]
            ),
            format!(
                "<w:hdr {W} {MC} {W14} xmlns:z=\"urn:x-nge-undeclared:z\" mc:Ignorable=\"w14 z\">"
            )
        );
    }
}
