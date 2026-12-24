//! What Word asks of a saved package beyond the schemas (issue #107): every
//! reference has its target, every pair its other half, every story its last
//! paragraph. For packages this editor wrote from a document made here: what
//! somebody else's file says wrongly is kept as it is.

use std::collections::{HashMap, HashSet};
use std::io::Read as _;

use quick_xml::events::{BytesStart, Event as Xml};

/// An element with what stands in it; names keep their prefix.
#[derive(Default)]
struct El {
    name: String,
    attrs: Vec<(String, String)>,
    kids: Vec<El>,
}

impl El {
    fn attr(&self, name: &str) -> Option<&str> {
        self.attrs
            .iter()
            .find(|(n, _)| n == name)
            .map(|(_, v)| v.as_str())
    }

    fn child(&self, name: &str) -> Option<&El> {
        self.kids.iter().find(|k| k.name == name)
    }

    /// This element and all in it. A fallback repeats the choice beside it
    /// and is left out.
    fn walk<'a>(&'a self, visit: &mut impl FnMut(&'a El)) {
        visit(self);
        for k in &self.kids {
            if k.name != "mc:Fallback" {
                k.walk(visit);
            }
        }
    }
}

fn element(e: &BytesStart) -> El {
    let attrs = e.attributes().flatten().map(|a| {
        let value = a.unescape_value().unwrap_or_default().into_owned();
        (String::from_utf8_lossy(a.key.as_ref()).into_owned(), value)
    });
    El {
        name: String::from_utf8_lossy(e.name().as_ref()).into_owned(),
        attrs: attrs.collect(),
        kids: Vec::new(),
    }
}

/// The root element of a part; `None` where it is not well formed.
fn parse(xml: &[u8]) -> Option<El> {
    let mut reader = quick_xml::Reader::from_reader(xml);
    let mut open = vec![El::default()];
    loop {
        match reader.read_event().ok()? {
            Xml::Start(e) => open.push(element(&e)),
            Xml::Empty(e) => open.last_mut()?.kids.push(element(&e)),
            Xml::End(_) => {
                let done = open.pop()?;
                open.last_mut()?.kids.push(done);
            }
            Xml::Eof => break,
            _ => {}
        }
    }
    (open.len() == 1).then(|| open.pop()?.kids.pop())?
}

/// The parts of a package, their relationships resolved.
struct Package {
    names: HashSet<String>,
    roots: HashMap<String, El>,
}

/// `target` as the part `from` means it.
fn resolve(from: &str, target: &str) -> String {
    if let Some(absolute) = target.strip_prefix('/') {
        return absolute.to_owned();
    }
    let mut path: Vec<&str> = from.split('/').collect();
    path.pop();
    for step in target.split('/') {
        match step {
            ".." => {
                path.pop();
            }
            "." => {}
            _ => path.push(step),
        }
    }
    path.join("/")
}

impl Package {
    /// Of the part `name` (empty: of the package): id, target, inside.
    fn rels(&self, name: &str) -> Vec<(&str, String, bool)> {
        let (dir, base) = name.rsplit_once('/').unwrap_or(("", name));
        let sep = if dir.is_empty() { "" } else { "/" };
        let Some(root) = self.roots.get(&format!("{dir}{sep}_rels/{base}.rels")) else {
            return Vec::new();
        };
        let one = |r: &'_ El| {
            let inside = r.attr("TargetMode") != Some("External");
            let target = r.attr("Target").unwrap_or_default();
            let target = if inside {
                resolve(name, target)
            } else {
                target.to_owned()
            };
            (target, inside)
        };
        root.kids
            .iter()
            .map(|r| {
                let (target, inside) = one(r);
                (r.attr("Id").unwrap_or_default(), target, inside)
            })
            .collect()
    }

    /// The `attr`s of the elements `name` right under the root of `part`.
    fn ids(&self, part: &str, name: &str, attr: &str) -> Vec<&str> {
        self.roots.get(part).map_or_else(Vec::new, |root| {
            root.kids
                .iter()
                .filter(|k| k.name == name)
                .filter_map(|k| k.attr(attr))
                .collect()
        })
    }
}

/// Every fault of `bytes`, one line each; empty for a package Word takes.
pub fn package_faults(bytes: &[u8]) -> Vec<String> {
    let mut faults = Vec::new();
    let Ok(mut zip) = zip::ZipArchive::new(std::io::Cursor::new(bytes)) else {
        return vec!["not a package".to_owned()];
    };
    let mut package = Package {
        names: HashSet::new(),
        roots: HashMap::new(),
    };
    for i in 0..zip.len() {
        let mut data = Vec::new();
        let Ok(mut file) = zip.by_index(i) else {
            return vec![format!("entry {i} cannot be read")];
        };
        let name = file.name().to_owned();
        if file.read_to_end(&mut data).is_err() {
            return vec![format!("{name} cannot be read")];
        }
        if name.ends_with(".xml") || name.ends_with(".rels") {
            match parse(&data) {
                Some(root) => {
                    package.roots.insert(name.clone(), root);
                }
                None => faults.push(format!("{name} is not well formed")),
            }
        }
        if !package.names.insert(name.clone()) {
            faults.push(format!("{name} stands twice in the package"));
        }
    }
    parts(&package, &mut faults);
    let mut names: Vec<&String> = package.roots.keys().collect();
    names.sort_unstable();
    let mut drawings = HashSet::new();
    for name in names {
        if name.starts_with("word/") && !name.ends_with(".rels") {
            story(&package, name, &mut faults);
            package.roots[name].walk(&mut |e| {
                let id = e.attr("id").filter(|_| e.name == "wp:docPr");
                if let Some(id) = id.filter(|id| !drawings.insert(*id)) {
                    faults.push(format!("two drawings are number {id}"));
                }
            });
        }
    }
    faults
}

/// Content types and relationships: each names a part that is there, and
/// each part is named.
fn parts(package: &Package, faults: &mut Vec<String>) {
    const TYPES: &str = "[Content_Types].xml";
    let Some(types) = package.roots.get(TYPES) else {
        faults.push("no content types".to_owned());
        return;
    };
    let mut typed = HashSet::new();
    let mut extensions = HashSet::new();
    for t in &types.kids {
        if let Some(ext) = t.attr("Extension") {
            extensions.insert(ext.to_ascii_lowercase());
        }
        if let Some(part) = t.attr("PartName") {
            let part = part.trim_start_matches('/');
            if !typed.insert(part) {
                faults.push(format!("two content types for {part}"));
            }
            if !package.names.contains(part) {
                faults.push(format!("a content type for {part}, which is not there"));
            }
        }
    }
    let mut linked: HashSet<String> = HashSet::new();
    let mut names: Vec<&str> = package.names.iter().map(String::as_str).collect();
    names.sort_unstable();
    for from in std::iter::once("").chain(names.iter().copied()) {
        for (_, target, inside) in package.rels(from) {
            if inside {
                if !package.names.contains(&target) {
                    faults.push(format!("{from} names {target}, which is not there"));
                }
                linked.insert(target);
            }
        }
    }
    for name in names {
        let ext = name.rsplit_once('.').map_or("", |(_, e)| e);
        if name == TYPES || name.ends_with(".rels") {
            continue;
        }
        if !typed.contains(name) && !extensions.contains(&ext.to_ascii_lowercase()) {
            faults.push(format!("{name} has no content type"));
        }
        if !linked.contains(name) {
            faults.push(format!("nothing refers to {name}"));
        }
    }
}

const SETTINGS: &str = "word/settings.xml";

/// The stories that end with a paragraph of their own.
const STORIES: [&str; 6] = [
    "w:hdr",
    "w:ftr",
    "w:txbxContent",
    "w:footnote",
    "w:endnote",
    "w:comment",
];

/// One part of the document: what it names, its pairs, its last paragraphs.
fn story(package: &Package, part: &str, faults: &mut Vec<String>) {
    let Some(root) = package.roots.get(part) else {
        return;
    };
    let mut say = |what: String| faults.push(format!("{part}: {what}"));
    let rels: HashSet<&str> = package.rels(part).into_iter().map(|(id, ..)| id).collect();
    let styles: HashMap<&str, &str> =
        package
            .roots
            .get("word/styles.xml")
            .map_or_else(HashMap::new, |s| {
                s.kids
                    .iter()
                    .filter_map(|k| Some((k.attr("w:styleId")?, k.attr("w:type")?)))
                    .collect()
            });
    let lists: HashSet<&str> = package
        .ids("word/numbering.xml", "w:num", "w:numId")
        .into_iter()
        .collect();
    let notes = |kind: &str| -> HashSet<&str> {
        package
            .ids(&format!("word/{kind}s.xml"), &format!("w:{kind}"), "w:id")
            .into_iter()
            .collect()
    };
    let (footnotes, endnotes, comments) = (notes("footnote"), notes("endnote"), notes("comment"));
    let mut open: [HashMap<&str, usize>; 2] = Default::default();
    root.walk(&mut |e| {
        for (name, value) in &e.attrs {
            if name.starts_with("r:") && !value.is_empty() && !rels.contains(value.as_str()) {
                say(format!("{} names no relationship: {value}", e.name));
            }
        }
        let val = e.attr("w:val").unwrap_or_default();
        let id = e.attr("w:id").unwrap_or_default();
        match e.name.as_str() {
            "w:pStyle" | "w:rStyle" | "w:tblStyle" if part != "word/styles.xml" => {
                let kind = match e.name.as_str() {
                    "w:pStyle" => "paragraph",
                    "w:rStyle" => "character",
                    _ => "table",
                };
                if styles.get(val).is_some_and(|k| *k != kind) {
                    say(format!("{} names a style of another kind: {val}", e.name));
                }
            }
            "w:numId" if val != "0" && !lists.contains(val) => {
                say(format!("no list {val}"));
            }
            "w:footnoteReference" if !footnotes.contains(id) => say(format!("no footnote {id}")),
            "w:endnoteReference" if !endnotes.contains(id) => say(format!("no endnote {id}")),
            "w:commentReference" if !comments.contains(id) => say(format!("no comment {id}")),
            "w:tc" if e.kids.last().is_none_or(|k| k.name != "w:p") => {
                say("a cell does not end with a paragraph".to_owned());
            }
            "w:tbl" => rows(e, &mut say),
            "w:bookmarkStart" | "w:commentRangeStart" => {
                let which = usize::from(e.name == "w:commentRangeStart");
                *open[which].entry(id).or_default() += 1;
            }
            "w:bookmarkEnd" | "w:commentRangeEnd" => {
                let which = usize::from(e.name == "w:commentRangeEnd");
                match open[which].get_mut(id) {
                    Some(n) if *n > 0 => *n -= 1,
                    _ => say(format!("{} {id} without its start", e.name)),
                }
            }
            /* In the settings the same words only name the notes that draw the
             * lines above the notes (§17.11.9). */
            "w:footnote" if part == SETTINGS && !footnotes.contains(id) => {
                say(format!("no footnote {id}"));
            }
            "w:endnote" if part == SETTINGS && !endnotes.contains(id) => {
                say(format!("no endnote {id}"));
            }
            n if part != SETTINGS
                && STORIES.contains(&n)
                && e.kids.last().is_none_or(|k| k.name != "w:p") =>
            {
                say(format!("{n} does not end with a paragraph"));
            }
            _ => {}
        }
    });
    for (which, starts) in open.iter().enumerate() {
        if let Some((id, _)) = starts.iter().find(|(_, n)| **n > 0) {
            let what = ["bookmark", "comment range"][which];
            say(format!("{what} {id} without its end"));
        }
    }
    let mut depth = Vec::new();
    fields(root, &mut depth, &mut say);
    if !depth.is_empty() {
        say("a field without its end".to_owned());
    }
}

/// A table has rows, a row cells, and each row fills the grid.
fn rows(table: &El, say: &mut impl FnMut(String)) {
    let count =
        |e: Option<&El>| -> usize { e.and_then(|e| e.attr("w:val")?.parse().ok()).unwrap_or(0) };
    let grid = table.child("w:tblGrid").map_or(0, |g| g.kids.len());
    let rows: Vec<&El> = table.kids.iter().filter(|k| k.name == "w:tr").collect();
    if rows.is_empty() && table.kids.iter().all(|k| k.name != "w:sdt") {
        say("a table without rows".to_owned());
    }
    for row in rows {
        let props = row.child("w:trPr");
        let cells: Vec<&El> = row.kids.iter().filter(|k| k.name == "w:tc").collect();
        /* A content control around cells is its own business. */
        if row.kids.iter().any(|k| k.name == "w:sdt") {
            continue;
        }
        if cells.is_empty() {
            say("a row without cells".to_owned());
        }
        let skipped = count(props.and_then(|p| p.child("w:gridBefore")))
            + count(props.and_then(|p| p.child("w:gridAfter")));
        let filled: usize = cells
            .iter()
            .map(|c| count(c.child("w:tcPr").and_then(|p| p.child("w:gridSpan"))).max(1))
            .sum();
        if skipped + filled != grid {
            say(format!(
                "a row of {} columns in a grid of {grid}",
                skipped + filled
            ));
        }
    }
}

/// The characters of the fields pair up, each story for itself.
fn fields(e: &El, open: &mut Vec<bool>, say: &mut impl FnMut(String)) {
    for k in &e.kids {
        match k.name.as_str() {
            "mc:Fallback" => continue,
            n if STORIES.contains(&n) => {
                let mut own = Vec::new();
                fields(k, &mut own, say);
                if !own.is_empty() {
                    say(format!("a field without its end in {n}"));
                }
                continue;
            }
            "w:fldChar" => match k.attr("w:fldCharType") {
                Some("begin") => open.push(false),
                Some("separate") => match open.last_mut() {
                    Some(separated @ false) => *separated = true,
                    Some(_) => say("a field with two separators".to_owned()),
                    None => say("a field separator without a field".to_owned()),
                },
                _ => {
                    if open.pop().is_none() {
                        say("a field end without its beginning".to_owned());
                    }
                }
            },
            _ => {}
        }
        fields(k, open, say);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn engine_of(text: &str) -> engine_wasm::Engine {
        engine_wasm::Engine::new_headless(engine::DocumentTree::from_text(text))
    }

    fn saved(text: &str) -> Vec<u8> {
        save(&mut engine_of(text))
    }

    fn save(engine: &mut engine_wasm::Engine) -> Vec<u8> {
        match engine.apply_sync(bridge::Command::SaveDocument {
            format: bridge::DocFormat::Docx,
        }) {
            bridge::Event::DocumentSaved { bytes, .. } => bytes,
            other => panic!("{other:?}"),
        }
    }

    /// `bytes` with the body's XML changed by `change`.
    fn with_body(bytes: &[u8], change: impl Fn(String) -> String) -> Vec<u8> {
        with_part(bytes, "word/document.xml", change)
    }

    /// `bytes` with the XML of `part` changed by `change`.
    fn with_part(bytes: &[u8], part: &str, change: impl Fn(String) -> String) -> Vec<u8> {
        let mut from = zip::ZipArchive::new(std::io::Cursor::new(bytes)).expect("a package");
        let mut to = zip::ZipWriter::new(std::io::Cursor::new(Vec::new()));
        for i in 0..from.len() {
            let mut file = from.by_index(i).expect("an entry");
            let name = file.name().to_owned();
            let mut data = Vec::new();
            file.read_to_end(&mut data).expect("its bytes");
            if name == part {
                data = change(String::from_utf8(data).expect("text")).into_bytes();
            }
            to.start_file(name, zip::write::SimpleFileOptions::default())
                .expect("an entry");
            std::io::Write::write_all(&mut to, &data).expect("its bytes");
        }
        to.finish().expect("a package").into_inner()
    }

    #[test]
    fn a_saved_document_has_no_faults() {
        assert_eq!(package_faults(&saved("one\ntwo")), Vec::<String>::new());
    }

    /// The check sees what it is there for.
    #[test]
    fn each_fault_is_found() {
        let good = saved("one");
        let run = |xml: &str| format!("<w:p><w:r>{xml}</w:r></w:p><w:sectPr");
        for (body, said) in [
            (
                run(r#"<w:fldChar w:fldCharType="begin"/>"#),
                "a field without its end",
            ),
            (
                run(r#"<w:fldChar w:fldCharType="end"/>"#),
                "a field end without its beginning",
            ),
            (run(r#"<w:footnoteReference w:id="7"/>"#), "no footnote 7"),
            (run(r#"<w:commentReference w:id="7"/>"#), "no comment 7"),
            (
                r#"<w:bookmarkStart w:id="3" w:name="a"/><w:sectPr"#.to_owned(),
                "bookmark 3 without its end",
            ),
            (
                "<w:tbl><w:tblGrid><w:gridCol/><w:gridCol/></w:tblGrid><w:tr><w:tc><w:p/></w:tc></w:tr></w:tbl><w:sectPr".to_owned(),
                "a row of 1 columns in a grid of 2",
            ),
            (
                "<w:tbl><w:tblGrid><w:gridCol/></w:tblGrid><w:tr><w:tc><w:tcPr/></w:tc></w:tr></w:tbl><w:sectPr".to_owned(),
                "a cell does not end with a paragraph",
            ),
            (
                r#"<w:p><w:hyperlink r:id="rId99"/></w:p><w:sectPr"#.to_owned(),
                "w:hyperlink names no relationship: rId99",
            ),
        ] {
            let bad = with_body(&good, |xml| xml.replacen("<w:sectPr", &body, 1));
            assert_eq!(package_faults(&bad), [format!("word/document.xml: {said}")]);
        }
    }

    /// The settings name the notes that draw the lines above the notes. They
    /// hold no text there, but the notes have to exist.
    #[test]
    fn a_note_the_settings_name_is_no_story() {
        let mut engine = engine_of("one");
        engine.apply_sync(bridge::Command::InsertFootnote { at: None });
        let good = save(&mut engine);
        assert_eq!(package_faults(&good), Vec::<String>::new());
        let bad = with_part(&good, SETTINGS, |xml| {
            xml.replacen(r#"<w:footnote w:id="0"/>"#, r#"<w:footnote w:id="7"/>"#, 1)
        });
        assert_eq!(package_faults(&bad), ["word/settings.xml: no footnote 7"]);
    }
}
