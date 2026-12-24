//! Issue #805 — an opened page says which of its pictures the document lacks.

use super::*;
use bridge::ReadWarningKind;

fn opened(page: &str) -> (Engine, Vec<bridge::ReadWarning>) {
    let mut e = Engine::new_headless(DocumentTree::default());
    let evt = e.apply_sync(Command::OpenDocument {
        bytes: page.as_bytes().to_vec(),
        format: DocFormat::Html,
        name: Some("page.html".into()),
        defaults: None,
        limits: None,
        password: None,
    });
    let Event::DocumentLoaded { warnings, .. } = evt else {
        panic!("{evt:?}");
    };
    (e, warnings)
}

#[test]
fn an_opened_page_names_the_pictures_it_only_links_to() {
    let pixel = "data:image/gif;base64,R0lGODlhAQABAIAAAAAAAP///yH5BAEAAAAALAAAAAABAAEAAAIBRAA7";
    let page = format!(
        "<html><body><p>one <img src=\"page_files/a.png\"> two \
         <img src=\"https://example.com/b.png\"><img src=\"page_files/c.png\">\
         <img src=\"{pixel}\"></p></body></html>"
    );
    let (e, warnings) = opened(&page);
    let mut got: Vec<_> = warnings
        .iter()
        .map(|w| (w.detail.as_str(), w.count))
        .collect();
    got.sort_unstable();
    let want = [
        ("only linked to a web address", 1),
        ("only linked to another file", 2),
    ];
    assert_eq!(got, want);
    let loaded = |w: &bridge::ReadWarning| w.kind == ReadWarningKind::PictureNotLoaded;
    assert!(warnings.iter().all(loaded));
    let p = e.undo.current().blocks[0]
        .as_paragraph()
        .expect("the paragraph");
    assert_eq!(p.inline_objects.len(), 1, "the one it has");
    assert_eq!(opened("<p>no picture</p>").1, []);
}
