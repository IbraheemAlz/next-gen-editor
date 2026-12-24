//! What the bytes of a note name. The whole way through a file:
//! `writer_note_tests`.

use super::*;

#[test]
fn an_id_is_what_an_attribute_of_another_vocabulary_says() {
    let xml = br#"<w:p w:rsidR="00A1"><!-- <a r:id="no"/> --><c:chart xmlns:c="urn:c"
        r:id = 'rId3'/><a:blip r:embed="rId1" cstate="print" r:link="rId22"/>
        <v:shape id="s" o:spid=">"/><w:t>r:id="text"</w:t><![CDATA[<a r:id="no"/>]]></w:p>"#;
    let found: Vec<String> = ids_in(xml)
        .into_iter()
        .map(|(place, id)| {
            assert_eq!(&xml[place], id.as_bytes());
            id
        })
        .collect();
    assert_eq!(found, ["rId3", "rId1", "rId22", ">"]);
    for broken in ["<", "<a", "<a r:id=\"x", "<!--", "<a \"x\">", "<![CDATA["] {
        assert_eq!(ids_in(broken.as_bytes()), [], "{broken}");
    }
}

#[test]
fn a_new_id_is_as_long_as_the_one_it_stands_for() {
    let row = Relationship {
        id: String::new(),
        rel_type: String::new(),
        target: String::new(),
        target_mode: TargetMode::Internal,
    };
    let mut taken: HashMap<String, Relationship> = HashMap::new();
    taken.insert("aaab".into(), row.clone());
    let mut free = FreeIds::default();
    let next: Vec<_> = (0..3).map(|_| free.next(4, &taken)).collect();
    let want = ["aaaa", "aaac", "aaad"].map(|id| Some(id.to_owned()));
    assert_eq!(next, want);
    for n in 0..26 {
        assert_eq!(free.next(1, &taken).map(|id| id.len()), Some(1), "{n}");
    }
    assert_eq!(
        (free.next(1, &taken), free.next(0, &taken)),
        (None, Some(String::new()))
    );
}
