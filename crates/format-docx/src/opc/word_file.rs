//! Issue #1193 - the four kinds of Word file. They are one format; what a
//! file is says the content type of its main part, and Word refuses a file
//! whose ending names another kind. A document or a template without macros
//! may not hold a macro project either.

use crate::error::DocxError;
use crate::opc::content_types::parse_content_types;
use crate::opc::part_names::{rels_entry_name, target_candidates};
use crate::opc::relationships::{TargetMode, parse_relationships};
use crate::opc::row_edit::{Fate, edit_rows};
use crate::opc::rows::{CONTENT_TYPES_PART, NewType, add_content_types};
use std::collections::HashSet;

/// What a Word file is.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum WordFile {
    /// `.docx`
    Document,
    /// `.dotx`
    Template,
    /// `.docm`
    MacroDocument,
    /// `.dotm`
    MacroTemplate,
}

const VBA_PROJECT: &str = "application/vnd.ms-office.vbaProject";
const VBA_PROJECT_REL: &str = "http://schemas.microsoft.com/office/2006/relationships/vbaProject";

impl WordFile {
    pub const ALL: [Self; 4] = [
        Self::Document,
        Self::Template,
        Self::MacroDocument,
        Self::MacroTemplate,
    ];

    /// The content type of the main part of such a file.
    pub const fn content_type(self) -> &'static str {
        match self {
            Self::Document => {
                "application/vnd.openxmlformats-officedocument.wordprocessingml.document.main+xml"
            }
            Self::Template => {
                "application/vnd.openxmlformats-officedocument.wordprocessingml.template.main+xml"
            }
            Self::MacroDocument => "application/vnd.ms-word.document.macroEnabled.main+xml",
            Self::MacroTemplate => "application/vnd.ms-word.template.macroEnabledTemplate.main+xml",
        }
    }

    /// Whether such a file may hold a macro project.
    pub const fn keeps_macros(self) -> bool {
        matches!(self, Self::MacroDocument | Self::MacroTemplate)
    }
}

type Entries = [(String, Vec<u8>)];

fn entry<'e>(entries: &'e Entries, name: &str) -> Option<&'e [u8]> {
    let found = entries.iter().find(|(n, _)| n == name)?;
    Some(&found.1)
}

/// What the package whose main part is `main` is; `None` when its type is
/// none of Word's.
pub(crate) fn kind_of(entries: &Entries, main: &str) -> Option<WordFile> {
    let types = parse_content_types(entry(entries, CONTENT_TYPES_PART)?).ok()?;
    let own = types
        .overrides
        .iter()
        .find(|o| same_part(&o.part_name, main));
    /* Issue #1437 - a part without a row of its own has the type of its ending
    (ECMA-376 Part 2, 10.1.2.2): .NET's packaging writes the first part of a
    file so. */
    let content_type = match own {
        Some(row) => &row.content_type,
        None => {
            let ending = main.rsplit('.').next()?;
            let mut all = types.defaults.iter();
            let of = all.find(|d| d.extension.eq_ignore_ascii_case(ending))?;
            &of.content_type
        }
    };
    WordFile::ALL
        .into_iter()
        .find(|k| content_type.eq_ignore_ascii_case(k.content_type()))
}

/// Part names compare without case (ECMA-376 Part 2, 9.1.1); a row's starts
/// with a `/`.
pub(crate) fn same_part(row: &str, entry: &str) -> bool {
    row.strip_prefix('/')
        .is_some_and(|name| name.eq_ignore_ascii_case(entry))
}

/// Make the package a `kind`: its main part's type, and no macro project
/// where such a file may not hold one. A package that is one already, or whose
/// main part is of no type of Word's, stays as it is. Whether macros were left
/// out.
pub(crate) fn make(
    entries: &mut Vec<(String, Vec<u8>)>,
    main: &str,
    kind: WordFile,
) -> Result<bool, DocxError> {
    match kind_of(entries, main) {
        Some(is) if is != kind => {}
        _ => return Ok(false),
    }
    let macros = match kind.keeps_macros() {
        true => HashSet::new(),
        false => macro_parts(entries),
    };
    set_type(entries, main, kind.content_type())?;
    without_parts(entries, &macros, &[VBA_PROJECT])?;
    Ok(!macros.is_empty())
}

fn set_type(entries: &mut Entries, main: &str, content_type: &str) -> Result<(), DocxError> {
    let Some((name, types)) = entries.iter_mut().find(|(n, _)| n == CONTENT_TYPES_PART) else {
        return Ok(());
    };
    let mut named = false;
    let mut edited = edit_rows(name, types, |row| match row.attr("PartName") {
        Some(part) if row.is("Override") && same_part(&part, main) => {
            named = true;
            Fate::Set("ContentType", content_type)
        }
        _ => Fate::Keep,
    })?
    .into_owned();
    /* Issue #1437 - it had the type of its ending, which other parts may have
    too: it gets a row of its own. */
    if !named {
        let row = NewType::Override {
            part: main.into(),
            content_type,
        };
        edited = add_content_types(&edited, &[row])?.into_owned();
    }
    *types = edited;
    Ok(())
}

/// The macro projects of a package and what belongs to them alone: the parts
/// their own relationships name (the macro data, the project's signatures).
fn macro_parts(entries: &Entries) -> HashSet<String> {
    let types = entry(entries, CONTENT_TYPES_PART).and_then(|xml| parse_content_types(xml).ok());
    let is_project = |name: &str| {
        let part = format!("/{name}");
        let of = types.as_ref().and_then(|t| t.lookup(&part));
        of.is_some_and(|t| t.eq_ignore_ascii_case(VBA_PROJECT))
    };
    let to_project = |rel_type: &str| rel_type.eq_ignore_ascii_case(VBA_PROJECT_REL);
    let mut found: Vec<String> = entries
        .iter()
        .map(|(name, _)| name.clone())
        .filter(|name| is_project(name))
        .collect();
    for (name, rels) in entries.iter().filter(|(n, _)| n.ends_with(".rels")) {
        found.extend(targets(entries, name, rels, &to_project));
    }
    named_with(entries, found, &|_| true)
}

/// Whether the package holds a macro project.
pub(crate) fn has_macros(entries: &Entries) -> bool {
    !macro_parts(entries).is_empty()
}

/// The parts `found` with the ones they name by relationships of the type
/// `wanted` tells, and so on, and the relationship parts of them all.
pub(crate) fn named_with(
    entries: &Entries,
    mut found: Vec<String>,
    wanted: &dyn Fn(&str) -> bool,
) -> HashSet<String> {
    let mut all = HashSet::new();
    while let Some(part) = found.pop() {
        let rels = rels_entry_name(&part);
        if !all.insert(part) {
            continue;
        }
        if let Some(xml) = entry(entries, &rels) {
            found.extend(targets(entries, &rels, xml, wanted));
            all.insert(rels);
        }
    }
    all
}

/// The parts of the package that the relationships part `rels` names by the
/// types `wanted` tells.
pub(crate) fn targets(
    entries: &Entries,
    rels: &str,
    xml: &[u8],
    wanted: &dyn Fn(&str) -> bool,
) -> Vec<String> {
    let Ok(all) = parse_relationships(xml) else {
        return Vec::new();
    };
    all.items
        .iter()
        .filter(|r| r.target_mode == TargetMode::Internal)
        .filter(|r| wanted(&r.rel_type))
        .filter_map(|r| target_candidates(&source_of(rels), &r.target).ok())
        .filter_map(|names| names.into_iter().find(|n| entry(entries, n).is_some()))
        .collect()
}

/// `word/_rels/document.xml.rels` is about `word/document.xml`, `_rels/.rels`
/// about the package.
pub(crate) fn source_of(rels: &str) -> String {
    let (dir, name) = rels.rsplit_once('/').unwrap_or(("", rels));
    let name = name.strip_suffix(".rels").unwrap_or(name);
    let dir = dir.strip_suffix("_rels").unwrap_or(dir);
    format!("{dir}{name}")
}

/// Take the parts `gone` out of a package, with every row that names one, and
/// the default types `types`, which nothing that stays has.
pub(crate) fn without_parts(
    entries: &mut Vec<(String, Vec<u8>)>,
    gone: &HashSet<String>,
    types: &[&str],
) -> Result<(), DocxError> {
    if gone.is_empty() {
        return Ok(());
    }
    entries.retain(|(name, _)| !gone.contains(name));
    for (name, xml) in entries.iter_mut() {
        let edited = if name == CONTENT_TYPES_PART {
            edit_rows(name, xml, |row| {
                let of = |attr: &str| row.attr(attr).unwrap_or_default();
                let part = of("PartName");
                let left_out = match row.is("Override") {
                    true => gone.iter().any(|g| same_part(&part, g)),
                    false => types
                        .iter()
                        .any(|t| of("ContentType").eq_ignore_ascii_case(t)),
                };
                match left_out {
                    true => Fate::Drop,
                    false => Fate::Keep,
                }
            })?
        } else if name.ends_with(".rels") {
            let source = source_of(name);
            edit_rows(name, xml, |row| {
                let internal = row.attr("TargetMode").as_deref() != Some("External");
                let target = row.attr("Target").filter(|_| internal);
                let parts = target.and_then(|t| target_candidates(&source, &t).ok());
                match parts.is_some_and(|all| all.iter().any(|p| gone.contains(p))) {
                    true => Fate::Drop,
                    false => Fate::Keep,
                }
            })?
        } else {
            continue;
        };
        if let std::borrow::Cow::Owned(edited) = edited {
            *xml = edited;
        }
    }
    Ok(())
}
