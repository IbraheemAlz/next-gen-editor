//! Issue #933 — the parts a piece of a document names, for the package the
//! piece is cut into: the chart and its workbook, the pictures of a group,
//! the four parts of a SmartArt graphic, an embedded object.
//!
//! What an object names it names by a relationship id, in bytes nobody but
//! its writer understands. A copy is cut from ONE story, so all its ids are of
//! one part ([`Source`]): the row of each is taken over under the same id, and
//! the bytes stay as they are.

use crate::error::DocxError;
use crate::media_plan::{Package, StoryPart, is_linked_picture, target_from};
use crate::opc::content_types::{ContentTypes, DefaultType, OverrideType, parse_content_types};
use crate::opc::part_names::{PartNames, rels_entry_name};
use crate::opc::relationships::Relationship;
use crate::opc::rows::{CONTENT_TYPES_PART, NewRel, NewType, add_content_types, add_relationships};
use crate::parts::textbox::markup_kept;
use crate::schema::picture_swap::markup_to_write;
use engine::{Block, DocumentTree, InlineKind, NoteAnchor, NoteKind, SourcePackage};
use std::cell::OnceCell;
use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};

/// The end of the type of a relationship to the data of a SmartArt graphic.
const DIAGRAM: &str = "/diagramData";

/// A package, seen from the story part a piece is cut from.
pub(crate) struct Source<'a> {
    pub(crate) package: Package<'a>,
    pub(crate) names: PartNames,
    rows: Vec<(Relationship, Option<String>)>,
    types: ContentTypes,
    /// The type of a relationship that leads to a part, by its name.
    leads_to: OnceCell<HashMap<String, String>>,
    /// The pictures that are only linked ([`Package::linked_pictures`]).
    linked: OnceCell<BTreeMap<String, Relationship>>,
}

impl<'a> Source<'a> {
    pub(crate) fn new(package: Option<&'a SourcePackage>, from: &StoryPart) -> Self {
        let parts = package.into_iter().flat_map(|p| &p.entries);
        let package = Package::new(parts.map(|e| (e.name.as_str(), e.data.as_slice())));
        let names = PartNames::discover_by(&|n| package.part(n), &|_| true, &mut Vec::new())
            .unwrap_or_default();
        let main_rows = package.rows_of(&names.main);
        let rows = match from.entry(&names, &main_rows) {
            Some(part) if part != names.main => package.rows_of(&part),
            Some(_) => main_rows,
            None => Vec::new(),
        };
        let types = package
            .part(CONTENT_TYPES_PART)
            .and_then(|b| parse_content_types(b).ok())
            .unwrap_or_default();
        Source {
            package,
            names,
            rows,
            types,
            leads_to: OnceCell::new(),
            linked: OnceCell::new(),
        }
    }

    fn linked(&self) -> &BTreeMap<String, Relationship> {
        self.linked.get_or_init(|| self.package.linked_pictures())
    }

    /// Issue #1236 — the row of the picture that is only linked behind `id`, a
    /// relationship of the part or a name pasted markup has.
    pub(crate) fn linked_picture(&self, id: &str) -> Option<&Relationship> {
        match id.strip_prefix('/') {
            Some(name) => self.linked().get(name),
            None => {
                let (row, _) = self.row(id)?;
                is_linked_picture(row).then_some(row)
            }
        }
    }

    /// The name of a row of the package that links to the picture at
    /// `address`.
    pub(crate) fn link_to(&self, address: &str) -> Option<&str> {
        let mut rows = self.linked().iter();
        let (name, _) = rows.find(|(_, row)| row.target == address)?;
        Some(name)
    }

    /// The relationship `id`, and the part it leads to.
    pub(crate) fn row(&self, id: &str) -> Option<(&Relationship, Option<&str>)> {
        let (row, entry) = self.rows.iter().find(|(r, _)| r.id == id)?;
        Some((row, entry.as_deref()))
    }

    /// The type of the relationships to the part `entry`.
    pub(crate) fn type_leading_to(&self, entry: &str) -> Option<&str> {
        let all = self.leads_to.get_or_init(|| self.package.leads_to());
        all.get(entry).map(String::as_str)
    }

    /// The relationships an object needs beside the ones it names: the data of
    /// a diagram names the drawing Word saved for it by an id of the part the
    /// diagram is in.
    pub(crate) fn leads_on(rel_type: &str, bytes: &[u8]) -> Option<String> {
        rel_type
            .ends_with(DIAGRAM)
            .then(|| crate::parts::shape::diagram_drawing(bytes))
            .flatten()
    }

    /// What `blocks`, cut from the story part, name in it, with everything
    /// that leads to.
    pub(crate) fn along<'b>(&self, blocks: impl IntoIterator<Item = &'b Block>) -> Brought {
        let mut out = Brought::default();
        let own = |rel_id: &str, part: &str| {
            let row = self.row(rel_id);
            row.is_some_and(|(_, entry)| entry == Some(part))
        };
        let mut ids: Vec<String> = named_ids(blocks, &own).into_iter().collect();
        while let Some(id) = ids.pop() {
            let Some((row, entry)) = self.row(&id) else {
                continue;
            };
            if out.rows.iter().any(|r| r.id == id) {
                continue;
            }
            if let Some(entry) = entry {
                let Some(bytes) = self.package.part(entry) else {
                    continue;
                };
                ids.extend(Self::leads_on(&row.rel_type, bytes));
                self.add_with_all(entry, &mut out);
            }
            out.rows.push(Row {
                id,
                rel_type: row.rel_type.clone(),
                entry: entry.map(str::to_owned),
                address: row.target.clone(),
            });
        }
        engine::sort::by(&mut out.rows, |a, b| a.id.cmp(&b.id));
        out
    }

    /// Put the part `entry` and everything it leads to into `out`.
    pub(crate) fn add_with_all(&self, entry: &str, out: &mut Brought) {
        /* Parts every package has of its own. */
        let own = [
            &self.names.main,
            &self.names.styles,
            &self.names.numbering,
            &self.names.settings,
            &self.names.footnotes,
            &self.names.endnotes,
            &self.names.comments,
            &self.names.theme,
        ];
        let mut open = vec![entry.to_string()];
        while let Some(entry) = open.pop() {
            if own.contains(&&entry) || out.entries.contains_key(&entry) {
                continue;
            }
            let Some(bytes) = self.package.part(&entry) else {
                continue;
            };
            out.add(&entry, bytes.to_vec(), self.content_type(&entry));
            let rels = rels_entry_name(&entry);
            if let Some(bytes) = self.package.part(&rels) {
                out.entries.insert(rels, bytes.to_vec());
                let rows = self.package.rows_of(&entry);
                open.extend(rows.into_iter().filter_map(|(_, entry)| entry));
            }
        }
    }

    /// The content type of the part `entry`.
    pub(crate) fn content_type(&self, entry: &str) -> Option<&str> {
        self.types.lookup(&format!("/{entry}"))
    }
}

/// One relationship of the main part of the new package.
#[derive(Debug, Clone)]
pub(crate) struct Row {
    pub id: String,
    pub rel_type: String,
    /// The part it leads to, else an address outside of the package.
    pub entry: Option<String>,
    pub address: String,
}

/// What a piece of a document takes along from its package.
#[derive(Debug, Default)]
pub(crate) struct Brought {
    pub rows: Vec<Row>,
    entries: BTreeMap<String, Vec<u8>>,
    types: ContentTypes,
}

/// The values of the prefixed attributes in `xml` (`r:id`, `r:embed`).
fn prefixed_values(xml: &[u8]) -> impl Iterator<Item = &str> {
    let mut from = 0;
    std::iter::from_fn(move || {
        loop {
            let rest = &xml[from..];
            let equals = from + rest.windows(2).position(|w| w == b"=\"")?;
            let start = equals + 2;
            let end = start + xml[start..].iter().position(|b| *b == b'"')?;
            from = end + 1;
            let before = &xml[equals.saturating_sub(24)..equals];
            let name = before.rsplit(u8::is_ascii_whitespace).next();
            if name.is_some_and(|n| n.contains(&b':'))
                && let Ok(value) = std::str::from_utf8(&xml[start..end])
            {
                return Some(value);
            }
        }
    })
}

/// Every id the objects of `blocks` name in the markup a save writes for them;
/// those of a picture (its id and its part) when `own` says it is one of the
/// part it is in.
fn named_ids<'a>(
    blocks: impl IntoIterator<Item = &'a Block>,
    own: &dyn Fn(&str, &str) -> bool,
) -> BTreeSet<String> {
    let mut found = BTreeSet::new();
    let mut open: Vec<&Block> = blocks.into_iter().collect();
    while let Some(b) = open.pop() {
        match b {
            Block::Paragraph(p) => {
                for io in &p.inline_objects {
                    match &io.kind {
                        InlineKind::Image {
                            rel_id, media_key, ..
                        } if !rel_id.is_empty() => {
                            if !media_key.as_ref().is_some_and(|part| own(rel_id, part)) {
                                continue;
                            }
                            /* And what stands behind it: the drawing a bitmap
                            was made of, an effect's file. */
                            found.insert(rel_id.clone());
                        }
                        InlineKind::TextBox { story, .. } => {
                            for xml in markup_kept(story) {
                                found.extend(prefixed_values(xml.as_bytes()).map(str::to_owned));
                            }
                            open.extend(&story.body);
                        }
                        _ => {}
                    }
                    found.extend(prefixed_values(&markup_to_write(io)).map(str::to_owned));
                }
            }
            Block::Table(t) => {
                let cells = t.rows.iter().flat_map(|r| &r.cells);
                open.extend(cells.flat_map(|c| &c.blocks));
            }
        }
    }
    found
}

impl Brought {
    /// Put the part `entry` in. Whatever is not known to be a picture gets a
    /// row of its own.
    pub(crate) fn add(&mut self, entry: &str, bytes: Vec<u8>, content_type: Option<&str>) {
        if self.entries.insert(entry.to_string(), bytes).is_some() {
            return;
        }
        let Some(content_type) = content_type else {
            return;
        };
        let content_type = content_type.to_string();
        match entry.rsplit_once('.') {
            Some((_, extension)) if content_type.starts_with("image/") => {
                self.types.defaults.push(DefaultType {
                    extension: extension.to_string(),
                    content_type,
                });
            }
            _ => self.types.overrides.push(OverrideType {
                part_name: entry.to_string(),
                content_type,
            }),
        }
    }

    /// Whether the piece names something by `id`.
    pub(crate) fn has_id(&self, id: &str) -> bool {
        self.rows.iter().any(|r| r.id == id)
    }

    /// The bytes of its parts, together.
    pub(crate) fn size(&self) -> usize {
        self.entries.values().map(Vec::len).sum()
    }

    /// Add everything to `entries`, a package whose main part has the rels
    /// `main_rels`.
    pub(crate) fn put_into(
        &self,
        entries: &mut Vec<(String, Vec<u8>)>,
        main_rels: &str,
    ) -> Result<(), DocxError> {
        let rows: Vec<NewRel<'_>> = self
            .rows
            .iter()
            .map(|r| NewRel {
                id: r.id.as_str().into(),
                rel_type: r.rel_type.as_str().into(),
                target: match &r.entry {
                    Some(entry) => format!("/{}", target_from("", entry)).into(),
                    None => r.address.as_str().into(),
                },
                external: r.entry.is_none(),
                named: true,
            })
            .collect();
        let defaults = self.types.defaults.iter().map(|d| NewType::Default {
            extension: &d.extension,
            content_type: &d.content_type,
        });
        let overrides = self.types.overrides.iter().map(|o| NewType::Override {
            part: o.part_name.as_str().into(),
            content_type: &o.content_type,
        });
        let types: Vec<NewType<'_>> = defaults.chain(overrides).collect();
        for (name, data) in entries.iter_mut() {
            if name == CONTENT_TYPES_PART {
                *data = add_content_types(data, &types)?.into_owned();
            } else if name == main_rels {
                *data = add_relationships(name, data, &rows)?.into_owned();
            }
        }
        let new = self
            .entries
            .iter()
            .filter(|(name, _)| !entries.iter().any(|(n, _)| n == *name))
            .map(|(name, bytes)| (name.clone(), bytes.clone()))
            .collect::<Vec<_>>();
        entries.extend(new);
        Ok(())
    }
}

/// The parts the objects of `doc` show, by name: the ones a second object
/// must not name (a chart and a diagram have theirs for themselves).
pub(crate) fn parts_shown(doc: &DocumentTree) -> HashSet<String> {
    let package = doc.source_package.as_deref();
    let mut found = HashSet::new();
    let mut story = |from: StoryPart, named: BTreeSet<String>| {
        if named.is_empty() {
            return;
        }
        let source = Source::new(package, &from);
        for id in named {
            let entry = match id.strip_prefix('/') {
                Some(name) => Some(name),
                None => source.row(&id).and_then(|(_, entry)| entry),
            };
            found.extend(entry.map(str::to_owned));
        }
    };
    story(StoryPart::Body, named_ids(&doc.blocks, &|_, _| false));
    doc.for_each_referenced_story(&mut |header, rid, blocks| {
        let rid = rid.to_string();
        let part = if header {
            StoryPart::Header(rid)
        } else {
            StoryPart::Footer(rid)
        };
        story(part, named_ids(blocks, &|_, _| false));
    });
    for (part, kind) in [
        (StoryPart::Footnotes, NoteKind::Footnote),
        (StoryPart::Endnotes, NoteKind::Endnote),
    ] {
        /* Issue #1340 — a converted note names the rows it was read with. */
        let kinds = [kind, kind.other()].into_iter();
        let notes = kinds.flat_map(|kind| doc.note_stories(kind).values());
        let notes = notes.filter(|s| doc.note_rows(NoteAnchor::to_note(s.kind, s.id)) == kind);
        story(part, named_ids(notes.flat_map(|s| &s.body), &|_, _| false));
    }
    found
}
