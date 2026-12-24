use super::*;
use crate::test_fixtures::bound::{
    APP, CORE, COVER, FORM, FORM_PART, FORM_XML, bound_controls_docx,
};
use engine::data_binding::Binding;

/// The place a path of the form names.
fn form(path: &str) -> BoundPlace {
    place(FORM, "urn:nge:form", path)
}

/// `/row[2]/name[1]`, `/@kind`: below the root element `form` (or the one of
/// the store's own part), all in `namespace`.
fn place(store: &str, namespace: &str, path: &str) -> BoundPlace {
    let mut attribute = None;
    let mut steps = Vec::new();
    for step in path.split('/').skip(1) {
        if let Some(name) = step.strip_prefix('@') {
            attribute = Some((String::new(), name.to_owned()));
            continue;
        }
        let (name, index) = step.split_once('[').unwrap_or((step, "1]"));
        steps.push(BoundStep {
            namespace: namespace.to_owned(),
            name: name.to_owned(),
            index: index.trim_end_matches(']').parse().expect("a number"),
        });
    }
    BoundPlace {
        store: store.to_owned(),
        steps,
        attribute,
    }
}

fn package() -> SourcePackage {
    let archive = crate::read_docx(&bound_controls_docx()).expect("the fixture");
    archive
        .document
        .source_package
        .as_deref()
        .expect("its package")
        .clone()
}

fn value(text: &str) -> Stored {
    Stored::Value(text.to_owned())
}

const DC: &str = "http://purl.org/dc/elements/1.1/";
const CP: &str = "http://schemas.openxmlformats.org/package/2006/metadata/core-properties";

/// `dc:<name>` or `cp:<name>` of the core properties.
fn core(namespace: &str, name: &str) -> BoundPlace {
    let mut place = place(CORE, namespace, &format!("/coreProperties/{name}"));
    place.steps[0].namespace = CP.to_owned();
    place
}

#[test]
fn a_value_is_found_by_the_id_of_its_part_and_its_path() {
    let package = package();
    let is = |place: &BoundPlace| stored(Some(&package), place);
    assert_eq!(is(&core(DC, "title")), value("Annual report"));
    assert_eq!(is(&core(CP, "keywords")), Stored::Missing);
    let app = "http://schemas.openxmlformats.org/officeDocument/2006/extended-properties";
    assert_eq!(
        is(&place(APP, app, "/Properties/Company")),
        value("Acme Ltd")
    );
    assert_eq!(is(&place(APP, app, "/Properties/Manager")), Stored::Missing);
    let cover = "http://schemas.microsoft.com/office/2006/coverPageProps";
    let cover = |name: &str| place(COVER, cover, &format!("/CoverPageProperties/{name}"));
    assert_eq!(is(&cover("PublishDate")), value("2026-12-24T00:00:00"));
    assert_eq!(is(&cover("Abstract")), value(""));
    assert_eq!(is(&cover("CompanyFax")), Stored::Nowhere);
    assert_eq!(is(&form("/form/row/name")), value("First & last"));
    assert_eq!(is(&form("/form/row[2]/name")), value("Second"));
    assert_eq!(is(&form("/form/row[2]/agree")), value("false"));
    assert_eq!(is(&form("/form/row[3]/name")), Stored::Nowhere);
    assert_eq!(is(&form("/form/row/agree")), Stored::Nowhere);
    assert_eq!(is(&form("/form/notes")), value("One\nTwo"));
    assert_eq!(is(&form("/form/@kind")), value("offer"));
    assert_eq!(is(&form("/form/@other")), Stored::Nowhere);
    assert_eq!(is(&form("/form/row")), Stored::Unusable, "elements inside");
    let other = place("{00000000-0000-0000-0000-000000000000}", "", "/form/row");
    assert_eq!(is(&other), Stored::Nowhere);
    assert_eq!(stored(None, &other), Stored::Nowhere);
    assert_eq!(stored(None, &core(DC, "title")), Stored::Unusable);
}

#[test]
fn every_binding_of_the_fixture_leads_to_its_controls_words() {
    let bytes = bound_controls_docx();
    let doc = crate::read_docx(&bytes).expect("the fixture").document;
    let package = doc.source_package.clone().expect("its package");
    assert!(doc.settings.bound.any);
    let mut seen = Vec::new();
    for c in doc.bound_controls() {
        let id = c.control.control.id.expect("an id");
        let says = match &c.binding {
            Binding::Place(place) => match stored(Some(&package), place) {
                Stored::Value(text) => text,
                other => format!("{other:?}"),
            },
            Binding::Other(_) => "?".to_owned(),
        };
        seen.push((id, says));
    }
    let seen: Vec<(i64, &str)> = seen.iter().map(|(id, s)| (*id, s.as_str())).collect();
    assert_eq!(
        seen,
        [
            (101, "Annual report"),
            (102, "Acme Ltd"),
            (103, "2026-12-24T00:00:00"),
            (104, "Second"),
            (105, "false"),
            (106, "N"),
            (107, "Small"),
            (108, "One\nTwo"),
            (109, ""),
            (110, "offer"),
            (111, "2026-12-24"),
            (112, "?"),
            (113, "?"),
            (114, "Nowhere"),
            (201, "Annual report"),
            (202, "Test Author"),
        ]
    );
}

/// The form after `changes`.
fn written(changes: &[(&str, &str)]) -> String {
    let mut entries: Vec<(String, Vec<u8>)> = package()
        .entries
        .iter()
        .map(|e| (e.name.to_string(), e.data.to_vec()))
        .collect();
    let before = entries.clone();
    let changes: Vec<BoundValue> = changes
        .iter()
        .map(|(path, value)| BoundValue {
            place: form(path),
            value: (*value).to_owned(),
        })
        .collect();
    write_into(&mut entries, &changes);
    let mut form = String::new();
    for ((name, now), (_, was)) in entries.iter().zip(&before) {
        if name == FORM_PART {
            form = String::from_utf8(now.clone()).expect("utf-8");
        } else {
            assert_eq!(now, was, "{name}");
        }
    }
    form
}

#[test]
fn a_new_value_changes_its_own_bytes_alone() {
    let one = |path: &str, new: &str, from: &str, to: &str| {
        assert_eq!(FORM_XML.matches(from).count(), 1, "{from}");
        assert_eq!(
            written(&[(path, new)]),
            FORM_XML.replace(from, to),
            "{path}"
        );
    };
    one(
        "/form/row[2]/name",
        "A < B & C",
        ">Second<",
        ">A &lt; B &amp; C<",
    );
    one("/form/row[2]/agree", "true", ">false<", ">true<");
    one("/form/notes", "Three\nfour", "One\nTwo", "Three\nfour");
    one(
        "/form/@kind",
        "it's \"new\"",
        "'offer'",
        "'it&apos;s &quot;new&quot;'",
    );
    one(
        "/form/empty",
        "Full",
        "<f:empty/>",
        "<f:empty>Full</f:empty>",
    );
    one("/form/region", "", ">N<", "><");
    /* What is there already, or nowhere, writes nothing. */
    assert_eq!(
        written(&[("/form/region", "N"), ("/form/row[3]/name", "x")]),
        FORM_XML
    );
    let both = written(&[("/form/region", "S"), ("/form/size", "Large")]);
    let expected = FORM_XML.replace(">N<", ">S<").replace(">Small<", ">Large<");
    assert_eq!(both, expected);
}

/// The save writes the values an edit gave, and nothing without one.
#[test]
fn a_save_writes_the_changed_values() {
    let bytes = bound_controls_docx();
    let mut doc = crate::read_docx(&bytes).expect("the fixture").document;
    let mut data = engine::data_binding::BoundData::default();
    data.set(&form("/form/size"), "Large".to_owned());
    data.set(&core(DC, "title"), "R&D".to_owned());
    doc.settings.bound = data.into();
    let saved = crate::save_docx(&doc).expect("saved");
    let read = |bytes: &[u8], name: &str| {
        let mut zip = zip::ZipArchive::new(std::io::Cursor::new(bytes)).expect("a package");
        let mut part = zip.by_name(name).expect("the part");
        let mut text = String::new();
        std::io::Read::read_to_string(&mut part, &mut text).expect("utf-8");
        text
    };
    assert_eq!(
        read(&saved, FORM_PART),
        FORM_XML.replace(">Small<", ">Large<")
    );
    assert_eq!(
        read(&saved, "docProps/core.xml"),
        read(&bytes, "docProps/core.xml").replace("Annual report", "R&amp;D")
    );
    for same in ["word/document.xml", "word/header1.xml", "docProps/app.xml"] {
        assert_eq!(read(&saved, same), read(&bytes, same), "{same}");
    }
}

#[test]
fn a_property_that_was_never_set_is_made() {
    let own = "<?xml version=\"1.0\"?><cp:coreProperties xmlns:cp=\"C\" xmlns:dc=\"D\"><dc:creator>A</dc:creator></cp:coreProperties>";
    let own = own
        .replace("\"C\"", &format!("\"{CP}\""))
        .replace("\"D\"", &format!("\"{DC}\""));
    let with = |xml: &str, place: &BoundPlace, value: &str| {
        let new = with_value(xml.as_bytes(), place, value)?;
        Some(String::from_utf8(new).expect("utf-8"))
    };
    let title = core(DC, "title");
    let end = "</cp:coreProperties>";
    assert_eq!(
        with(&own, &title, "New").as_deref(),
        Some(&*own.replace(end, &format!("<dc:title>New</dc:title>{end}")))
    );
    assert_eq!(with(&own, &title, ""), None, "nothing to say");
    /* Without a prefix for it the element brings its own. */
    let bare = own
        .replace(&format!(" xmlns:dc=\"{DC}\""), "")
        .replace("dc:creator", "cp:category");
    let made = format!("<ns0:title xmlns:ns0=\"{DC}\">New</ns0:title>{end}");
    assert_eq!(
        with(&bare, &title, "New").as_deref(),
        Some(&*bare.replace(end, &made))
    );
}

#[test]
fn a_value_ends_an_element_that_says_it_has_none() {
    let xml = "<r xmlns:xsi=\"http://www.w3.org/2001/XMLSchema-instance\"><a xsi:nil=\"true\" b='1'/><c\n xsi:nil='1'></c></r>";
    let with = |path: &str, value: &str| {
        let new = with_value(xml.as_bytes(), &place(FORM, "", path), value)?;
        Some(String::from_utf8(new).expect("utf-8"))
    };
    assert_eq!(with("/r/a", ""), None);
    assert_eq!(
        with("/r/a", "x").as_deref(),
        Some(&*xml.replace("<a xsi:nil=\"true\" b='1'/>", "<a b='1'>x</a>"))
    );
    assert_eq!(
        with("/r/c", "x").as_deref(),
        Some(&*xml.replace("<c\n xsi:nil='1'></c>", "<c>x</c>"))
    );
}

#[test]
fn a_part_that_is_no_plain_xml_is_left_alone() {
    let place = place(FORM, "", "/r/a");
    let with = |xml: &[u8]| with_value(xml, &place, "x");
    assert!(with(b"\xEF\xBB\xBF<r><a>1</a></r>").is_some());
    assert_eq!(
        with(b"<!DOCTYPE r [<!ENTITY e \"1\">]><r><a>&e;</a></r>"),
        None
    );
    assert_eq!(with(b"<r><a>&e;</a></r>"), None);
    assert_eq!(
        with(b"<?xml version=\"1.0\" encoding=\"windows-1256\"?><r><a>1</a></r>"),
        None
    );
    assert_eq!(with(b"\xFF\xFE<\0r\0/\0>\0"), None);
    assert_eq!(with(b"<r><a>1</b></r>"), None);
    assert_eq!(with(b""), None);
}

/// Issue #1393 — data are somebody's own document, which nobody measures when
/// the file is opened: a tag and a nesting without end stop their reader.
#[test]
fn data_past_the_limits_of_a_part_are_not_read() {
    let read = |attributes: usize, depth: usize| {
        let mut package = package();
        let entry = (package.entries.iter_mut()).find(|e| e.name == FORM_PART);
        let many: String = (0..attributes).map(|i| format!(" a{i}=''")).collect();
        let (open, close) = ("<b>".repeat(depth), "</b>".repeat(depth));
        let xml =
            format!("<form xmlns='urn:nge:form'><x{many}/>{open}{close}<notes>n</notes></form>");
        entry.expect("the form").data = xml.into_bytes().into();
        let notes = form("/form/notes");
        let says = stored(Some(&package), &notes);
        /* A file that is opened asks for all of its places at once. */
        let at_once = stored_at(Some(&package), &[&notes]);
        assert_eq!(
            at_once,
            std::slice::from_ref(&says),
            "{attributes}, {depth}"
        );
        says
    };
    assert_eq!(read(500, 200), value("n"));
    assert_eq!(read(600, 0), Stored::Unusable);
    assert_eq!(read(0, 300), Stored::Unusable);
}

/// Issue #1416 — a form with many fields reads its part once, and each field
/// gets what it gets on its own.
#[test]
fn many_places_are_answered_in_one_reading() {
    let mut package = package();
    let rows: String = (1..=300)
        .map(|i| format!("<row kind=\"k{i}\"><name>v{i}</name><empty/><deep><x/></deep></row>"))
        .collect();
    let form = format!("<form xmlns=\"urn:nge:form\">{rows}</form>");
    let entry = package.entries.iter_mut().find(|e| e.name == FORM_PART);
    entry.expect("the part of the form").data = form.into_bytes().into();
    let paths = (1..=300).flat_map(|i| {
        ["name", "empty", "deep", "deep/x", "gone", "@kind"]
            .map(|last| self::form(&format!("/form/row[{i}]/{last}")))
    });
    let mut places: Vec<BoundPlace> = paths.collect();
    places.push(self::form("/form/row[301]/name"));
    places.push(self::form("/other/row/name"));
    places.push(place("{0}", "urn:nge:form", "/form/row/name"));
    places.push(core(DC, "title"));
    places.push(core(CP, "keywords"));
    let asked: Vec<&BoundPlace> = places.iter().collect();
    EVENTS.with(|n| n.set(0));
    let all = stored_at(Some(&package), &asked);
    let read = EVENTS.with(|n| n.get());
    /* A row is 9 pieces. Read once for each field they would be millions. */
    assert!(read < 4_000, "{read} pieces of XML read");
    for (place, says) in places.iter().zip(&all) {
        assert_eq!(*says, stored(Some(&package), place), "{place:?}");
    }
    assert_eq!(all[0], value("v1"));
    assert_eq!(all[1], value(""));
    assert_eq!(all[2], Stored::Unusable);
}
