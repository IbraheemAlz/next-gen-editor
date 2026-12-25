//! The document settings, and what a list level says, that a crash-recovery
//! snapshot does not hold.
//!
//! A snapshot records what its build read. A setting that a LATER build
//! learned to read is missing there, and missing does not mean "off": the
//! earlier build carried `settings.xml` and the head of `document.xml`
//! through byte for byte, so the file's own value still stood. Left at its
//! default, such a setting lays the recovered document out by another rule
//! than the file asks for, and where the writer owns the element the next
//! save deletes it: a session recovered after an update lost its page colour
//! (issue #860). The same goes for the levels of its lists, which are compared
//! with the file's too (issues #885 / #886).
//!
//! Both sources of those values come back with the snapshot: the source
//! package, and the kept bytes in front of `<w:body>`.
//!
//! The same holds for a tracked change of a section (issue #967), for its
//! vertical alignment (issue #1080) and for the pattern its notes are numbered
//! by (issue #1339): the bytes of the section kept them, and a model without
//! them means that they were decided, or set to the top, or to 1, 2, 3. And for
//! the gradient or picture over the page colour (issue #935), in the bytes in
//! front of `<w:body>`.
//!
//! So does what a table style says about margins, places and rows (issue
//! #726): without it the text of a recovered session's tables would stand on
//! their lines.
//!
//! And what any other style says about its text (issue #1182): the next change
//! of one style compares them all with the file's.
//!
//! The look of a paragraph's mark is whole since version 10 (issue #372). What
//! an older build had no field for it left in the bytes of the mark. The same
//! goes for what is drawn at letters ([`restored_looks`]).
//!
//! What a COMMAND can take away is asked of the version: a snapshot of a build
//! that knew the value says it, and one without it says that it is gone. Read
//! as "not recorded", a protection somebody had ended was back after a crash,
//! and refused what was typed since the snapshot (issue #1426); letters in the
//! place of bullets got the bullets' Symbol font again (issue #1424).

use crate::media_plan::Package;
use crate::opc::archive::part_media_keys;
use crate::opc::part_names::PartNames;
use crate::page_background;
use crate::parts::document::{parse_recorded_sect_pr, parse_sect_pr_fragment};
use crate::parts::numbering::{link_list_styles, parse_numbering_xml};
use crate::parts::settings::{SettingsPart, parse_settings_xml};
use crate::parts::styles::{StyleDef, StyleKind, StyleTable, parse_styles_xml};
use crate::restored_looks;
use crate::schema::ct_rpr::mark_rpr_style;
use crate::writer::mark_rpr_fragment;
use engine::builtin_table_styles::{builtin_table_style, builtin_table_style_named};
use engine::numbering::{AbstractNum, LvlDef, NumberingDefinitions};
use engine::{
    DocumentSettings, DocumentTree, PageGeometry, Paragraph, RevisionKind, SectionProps, SpanStyle,
};
use std::collections::HashMap;
use std::sync::Arc;

/// The first snapshot format that records the page colour.
const RECORDS_PAGE_COLOR: u8 = 3;

/// The first one that records tracked changes of sections.
const RECORDS_SECTION_CHANGES: u8 = 4;

/// The first one that records where the text of a page stands.
const RECORDS_VERTICAL_ALIGNMENT: u8 = 5;

/// The first one whose note marks look as their runs say.
const RECORDS_NOTE_MARKS: u8 = 6;

/// The first one that records how notes are numbered as this build reads it.
const RECORDS_NOTE_NUMBERING: u8 = 8;

/// The first one that records what lies over the page colour.
const RECORDS_PAGE_FILL: u8 = 9;

/// The first one that records the whole look of the paragraph marks.
const RECORDS_MARK_LOOKS: u8 = 10;

/// The first one that records what is drawn at letters, and every way to fill a
/// line.
const RECORDS_LETTER_LOOKS: u8 = 11;

/// The first one all of whose builds recorded the document's protection.
const RECORDS_PROTECTION: u8 = 3;

/// The first one all of whose builds recorded the levels of the lists and the
/// styles as this build reads them. Commands take from both, so from here on a
/// value that is not there is an answer. One that a later build learns to read
/// needs a version of its own.
const RECORDS_LISTS_AND_STYLES: u8 = 9;

/// Give every entry of a restored undo history, its source package attached,
/// the settings its snapshot lacks. `format` is the version the snapshot was
/// written with (`engine::snapshot::Decoded::version`).
pub fn complete_restored_settings(history: &mut [DocumentTree], format: u8) {
    /* The entries share one package: its parts are read once. */
    let package = history.iter().find_map(|d| d.source_package.clone());
    let get = |name: &str| package.as_deref().and_then(|p| p.entry(name));
    let part = get(&PartNames::settings_name(&get)).and_then(|xml| parse_settings_xml(xml).ok());
    let styles = get(&PartNames::styles_name(&get))
        .and_then(|xml| parse_styles_xml(xml).ok())
        .unwrap_or_default();
    let lists = get(&PartNames::numbering_name(&get))
        .and_then(|xml| parse_numbering_xml(xml).ok())
        .map(|mut lists| {
            let mut definitions = lists.abstract_nums.values();
            if definitions.any(|definition| definition.num_style_link.is_some()) {
                link_list_styles(&mut lists, &styles);
            }
            lists
        });
    let knows_lists_and_styles = format >= RECORDS_LISTS_AND_STYLES;
    if let Some(lists) = lists.as_ref().filter(|_| format < RECORDS_LETTER_LOOKS) {
        complete_lists(history, lists, knows_lists_and_styles);
    }
    let knows_color = format >= RECORDS_PAGE_COLOR;
    let pictures = match package.as_deref() {
        Some(source) if format < RECORDS_PAGE_FILL => {
            let parts = source.entries.iter();
            let parts = Package::new(parts.map(|e| (e.name.as_str(), e.data.as_slice())));
            part_media_keys(&parts, &PartNames::main_name(&get))
        }
        _ => HashMap::new(),
    };
    for doc in history {
        complete_table_styles(doc, &styles);
        if !knows_lists_and_styles {
            complete_text_styles(doc, &styles);
            doc.complete_style_tab_stops(|id| match id {
                None => styles.defaults.para.tab_stops.clone(),
                Some(id) => {
                    let file = styles.by_id.get(id);
                    file.map_or_else(Vec::new, |def| def.para.tab_stops.clone())
                }
            });
        }
        if let Some(part) = &part {
            fill_absent(&mut doc.settings, part);
            if format < RECORDS_PROTECTION && doc.settings.protection.is_none() {
                doc.settings.protection.clone_from(&part.protection);
            }
            /* A build of that time knew no command for hyphenation either. */
            doc.settings.display_background |= !knows_color && part.display_background;
            doc.settings.auto_hyphenation |= !knows_color && part.auto_hyphenation;
            if format < RECORDS_NOTE_NUMBERING {
                doc.footnote_props = part.footnote_props.clone();
                doc.endnote_props = part.endnote_props.clone();
            }
        }
        if !knows_color && doc.settings.page_color.is_none() {
            doc.settings.page_color =
                page_background::read_color(&doc.document_envelope.root_to_body);
        }
        if format < RECORDS_PAGE_FILL {
            doc.settings.page_fill = page_background::restored_fill(doc, &pictures);
        }
        let page = doc.settings.default_page_size.geometry();
        doc.complete_sections(|section| complete_section(section, page, format));
        if format < RECORDS_NOTE_MARKS {
            doc.complete_note_marks();
        }
        if format < RECORDS_LETTER_LOOKS {
            restored_looks::complete_styles(doc, &styles);
            *doc = doc.map_paragraphs(&|p| {
                let whole = if format < RECORDS_MARK_LOOKS {
                    complete_mark(p)
                } else {
                    p.clone()
                };
                restored_looks::complete_paragraph(whole)
            });
        }
        doc.note_bound_controls();
    }
}

/// What the bytes of a section say and a snapshot of `format` does not. No
/// command of such a build changed any of it.
fn complete_section(section: &mut SectionProps, page: PageGeometry, format: u8) {
    let complete = |s: &mut SectionProps| {
        let Some(xml) = s.source_xml.as_deref() else {
            return;
        };
        let read = parse_recorded_sect_pr(xml, page);
        /* No command of such a build changed the alignment. */
        if format < RECORDS_VERTICAL_ALIGNMENT {
            s.v_align = read.v_align;
        }
        if format < RECORDS_NOTE_NUMBERING {
            s.footnote_props = read.footnote_props;
            s.endnote_props = read.endnote_props;
        }
        /* Issue #929 — no command changes the columns of the footnotes. */
        s.note_columns = read.note_columns;
    };
    complete(section);
    if format < RECORDS_SECTION_CHANGES && section.change.is_none() {
        let xml = section.source_xml.as_deref().unwrap_or_default();
        section.change = parse_sect_pr_fragment(xml, page).change;
    }
    if let Some(change) = section.change.as_deref_mut() {
        complete(&mut change.before);
    }
}

/// `p` with the whole look of its mark. A change of the look recorded here (one
/// from the file, with an id, holds its own) says what it was then: no command
/// changed the part the model had no field for.
fn complete_mark(p: &Paragraph) -> Paragraph {
    let mut p = p.clone();
    let spelled = mark_rpr_fragment(&p.props).map(mark_rpr_style);
    let Some(beyond) = spelled.and_then(|look| look.grab_bag) else {
        return p;
    };
    if let Some(look) = p.mark_style.as_deref_mut() {
        look.grab_bag.get_or_insert_with(|| beyond.clone());
    }
    for change in &mut p.mark_revisions {
        if change.kind == RevisionKind::FormatChange && change.id.is_none() {
            let was = change.prev_attrs.get_or_insert_default();
            was.grab_bag.get_or_insert_with(|| beyond.clone());
        }
    }
    p
}

/// What the paragraph and character styles, and the document defaults, say
/// about text. A style the session made itself is not in the file.
fn complete_text_styles(doc: &mut DocumentTree, file: &StyleTable) {
    let of = |id: &String, kind: StyleKind| file.by_id.get(id).filter(|def| def.kind == kind);
    complete_run(&mut doc.style_run_defaults, &file.defaults.run);
    for (id, style) in doc.styles.iter_mut() {
        let Some(StyleDef {
            next, link, run, ..
        }) = of(id, StyleKind::Paragraph)
        else {
            continue;
        };
        style.next = style.next.take().or_else(|| next.clone());
        style.link = style.link.take().or_else(|| link.clone());
        complete_run(&mut style.run, run);
    }
    if doc.char_styles.is_empty() {
        doc.char_styles = file.character_styles().into();
    }
    for (id, style) in doc.char_styles.iter_mut() {
        if let Some(def) = of(id, StyleKind::Character) {
            style.link = style.link.take().or_else(|| def.link.clone());
            complete_run(&mut style.run, &def.run);
        }
    }
}

/// `run` over what the `file` says. A change of a style is folded over it and
/// takes nothing out, so what it does not say was not read.
fn complete_run(run: &mut SpanStyle, file: &SpanStyle) {
    let mut own = std::mem::take(run);
    /* Builds before issue #1026 had one field for both colours. */
    if own.highlight.is_none() && file.highlight.is_some() && own.bg_color == file.highlight {
        own.bg_color = None;
    }
    *run = file.clone().merged_with(own);
}

/// Every table style as this build reads it: the file's, or Word's own where
/// the editor added it. No command changes one.
fn complete_table_styles(doc: &mut DocumentTree, file: &StyleTable) {
    for (id, style) in &mut doc.table_styles {
        match file.by_id.get(id).and_then(|def| def.table.as_deref()) {
            Some(read) => style.complete_from(read),
            None => {
                let id = builtin_table_style_named(&style.name).unwrap_or_else(|| id.clone());
                if let Some(built_in) = builtin_table_style(&id, None) {
                    style.complete_from(&built_in);
                }
            }
        }
    }
}

/// The settings no command changes, taken from `part` where `settings` has
/// none: a build that knew them recorded the same value, so an absent one is
/// a value the snapshot's build did not know.
fn fill_absent(settings: &mut DocumentSettings, part: &SettingsPart) {
    /* Exhaustive: whoever teaches the reader a setting decides here what an
    older snapshot without it means. */
    let SettingsPart {
        default_tab_stop_twips,
        decimal_symbol,
        ul_trail_space,
        do_not_expand_shift_return,
        no_html_auto_spacing,
        gutter_at_top,
        compatibility_mode,
        hyphenation_zone,
        consecutive_hyphen_limit,
        do_not_hyphenate_caps,
        footnote_separators,
        endnote_separators,
        /* A command, or the review switch, changes these: what the snapshot
        says stands ("off" is an answer). */
        protection: _,
        even_and_odd_headers: _,
        track_revisions: _,
        mirror_margins: _,
        display_background: _,
        auto_hyphenation: _,
        /* Kept in the model outside `DocumentSettings`. */
        footnote_props: _,
        endnote_props: _,
        theme_font_lang: _,
        clr_scheme_mapping: _,
        /* A save reads these in the file's own part. */
        remove_personal_information: _,
        remove_date_and_time: _,
    } = part;
    let s = settings;
    s.default_tab_stop = s.default_tab_stop.or(*default_tab_stop_twips);
    s.decimal_symbol = s.decimal_symbol.or(*decimal_symbol);
    s.ul_trail_space |= ul_trail_space;
    s.do_not_expand_shift_return |= do_not_expand_shift_return;
    s.no_html_auto_spacing |= no_html_auto_spacing;
    s.gutter_at_top |= gutter_at_top;
    s.compatibility_mode = s.compatibility_mode.or(*compatibility_mode);
    s.hyphenation_zone = s.hyphenation_zone.or(*hyphenation_zone);
    s.consecutive_hyphen_limit = s.consecutive_hyphen_limit.or(*consecutive_hyphen_limit);
    s.do_not_hyphenate_caps |= do_not_hyphenate_caps;
    s.footnote_separators.named.clone_from(footnote_separators);
    s.endnote_separators.named.clone_from(endnote_separators);
}

/// What an older build did not read of a list definition and its levels, taken
/// from the file's `lists` where the history has none: of one that `knows` the
/// levels, only how their numbers look. The entries that shared one set of
/// definitions share one again.
fn complete_lists(history: &mut [DocumentTree], lists: &NumberingDefinitions, knows: bool) {
    let mut done: Vec<(Arc<NumberingDefinitions>, Arc<NumberingDefinitions>)> = Vec::new();
    for doc in history {
        let known = done
            .iter()
            .find(|(before, _)| Arc::ptr_eq(before, &doc.numbering) || **before == *doc.numbering);
        let completed = known.map_or_else(
            || {
                let mut own = NumberingDefinitions::clone(&doc.numbering);
                complete_definitions(&mut own, lists, knows);
                Arc::new(own)
            },
            |(_, completed)| completed.clone(),
        );
        if known.is_none() {
            done.push((doc.numbering.clone(), completed.clone()));
        }
        let changed = doc.numbering != completed;
        doc.numbering = completed;
        if changed {
            doc.restamp_lists();
        }
    }
}

fn complete_definitions(own: &mut NumberingDefinitions, lists: &NumberingDefinitions, knows: bool) {
    let complete = |level: &mut LvlDef, source: &LvlDef| {
        if !knows {
            fill_level(level, source);
        }
        restored_looks::complete_level(level, source);
    };
    if own.style_nums.is_empty() && !knows {
        own.style_nums.clone_from(&lists.style_nums);
    }
    for (id, abs) in &mut own.abstract_nums {
        let Some(source) = lists.abstract_nums.get(id) else {
            continue;
        };
        let AbstractNum {
            id: _,
            levels: _,
            style_link,
            num_style_link,
        } = source;
        if abs.style_link.is_none() && !knows {
            abs.style_link.clone_from(style_link);
        }
        if abs.num_style_link.is_none() && !knows {
            abs.num_style_link.clone_from(num_style_link);
        }
        for level in &mut abs.levels {
            if let Some(source) = source.level(level.ilvl) {
                complete(level, source);
            }
        }
    }
    for (id, num) in &mut own.num_instances {
        for o in &mut num.overrides {
            /* A level of its own is the file's under the same num, or a copy
            of the one it was made from (`LvlOverride::lvl_from`). */
            let source = [Some(*id), o.lvl_from]
                .into_iter()
                .flatten()
                .find_map(|id| {
                    let num = lists.num_instances.get(&id)?;
                    num.lvl_override(o.ilvl)?.lvl.as_ref()
                })
                .or_else(|| {
                    let abs = lists.abstract_nums.get(&num.abstract_num_id)?;
                    abs.level(o.ilvl)
                });
            if let (Some(level), Some(source)) = (o.lvl.as_mut(), source) {
                complete(level, source);
            }
        }
    }
}

fn fill_level(level: &mut LvlDef, source: &LvlDef) {
    /* Exhaustive, like `fill_absent`; commands change all of it. */
    let LvlDef {
        suffix,
        align,
        tab_stops,
        marker_style,
        style,
        /* Known to every snapshot that holds lists. */
        ilvl: _,
        start: _,
        num_fmt: _,
        lvl_text: _,
        lvl_restart: _,
        is_legal: _,
        indent: _,
        marker_font: _,
    } = source;
    if level.suffix.is_default() {
        level.suffix = *suffix;
    }
    if level.align.is_default() {
        level.align = *align;
    }
    if level.tab_stops.is_empty() {
        level.tab_stops.clone_from(tab_stops);
    }
    if level.marker_style.is_none() {
        level.marker_style.clone_from(marker_style);
    }
    /* One a command took off comes back with it: the style that names no list
    any more is what counts. */
    if level.style.is_none() {
        level.style.clone_from(style);
    }
}

#[cfg(test)]
#[path = "restored_settings_tests.rs"]
mod tests;
