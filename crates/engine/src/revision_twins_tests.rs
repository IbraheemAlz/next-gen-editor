//! Issue #383 — changes that are alike (the same word put in twice within a
//! second) keep their ids when one of them is decided.

use crate::*;

const WHEN: &str = "2026-12-24T09:00:00Z";

fn at(offset: u32) -> LogicalPos {
    LogicalPos::new(BlockPath::top(0), offset)
}

/// "a b c" with the same word put in behind each letter.
fn three_alike() -> DocumentTree {
    [5, 3, 1]
        .iter()
        .fold(DocumentTree::from_text("a b c"), |doc, offset| {
            doc.tracked_insert_text(at(*offset), " new", "A".into(), WHEN.into())
        })
}

fn ids(doc: &DocumentTree) -> Vec<u32> {
    doc.revision_entries().iter().map(|e| e.id).collect()
}

fn decide(doc: &DocumentTree, id: u32, accept: bool) -> DocumentTree {
    let at = doc.revision_by_id(id).expect("the change is still listed");
    doc.resolve_revision(&at, accept).expect("it is decided")
}

#[test]
fn a_like_keeps_its_id_when_the_first_is_decided() {
    let doc = three_alike();
    let [first, second, third] = ids(&doc)[..] else {
        panic!("three changes");
    };
    let orders = [
        [first, second, third],
        [first, third, second],
        [second, first, third],
        [second, third, first],
        [third, second, first],
        [third, first, second],
    ];
    for order in orders {
        let mut left = vec![first, second, third];
        let mut now = doc.clone();
        for id in order {
            now = decide(&now, id, id != second);
            left.retain(|i| *i != id);
            assert_eq!(ids(&now), left, "{order:?}");
        }
        assert_eq!(now.to_plain_text(), "a new b c new", "{order:?}");
        /* Nothing is kept that no change needs. */
        assert!(now.decided_revision_ids.is_empty());
    }
    /* Undone, a change has the id it had. */
    assert_eq!(ids(&doc), [first, second, third]);
}

#[test]
fn a_document_without_alike_changes_keeps_nothing() {
    let doc = DocumentTree::from_text("a b")
        .tracked_insert_text(at(3), " new", "A".into(), WHEN.into())
        .tracked_insert_text(at(1), " other", "A".into(), WHEN.into());
    let first = ids(&doc)[0];
    let left = decide(&doc, first, true);
    assert!(left.decided_revision_ids.is_empty());
    let mut bytes = Vec::new();
    msgpack::encode_named(&left, &mut bytes).expect("a tree is written down");
    let name = b"decided_revision_ids";
    assert!(!bytes.windows(name.len()).any(|w| w == name));
}
