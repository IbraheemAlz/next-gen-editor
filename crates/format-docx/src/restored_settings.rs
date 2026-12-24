//! The document settings a crash-recovery snapshot does not hold.
//!
//! A snapshot records what its build read. A setting that a LATER build
//! learned to read is missing there, and missing does not mean "off": the
//! earlier build carried `settings.xml` and the head of `document.xml`
//! through byte for byte, so the file's own value still stood. Left at its
//! default, such a setting lays the recovered document out by another rule
//! than the file asks for, and where the writer owns the element the next
//! save deletes it: a session recovered after an update lost its page colour
//! (issue #860).
//!
//! Both sources of those values come back with the snapshot: the source
//! package, and the kept bytes in front of `<w:body>`. The same goes for what
//! a table style says about margins, places and rows (issue #726): without it
//! the text of a recovered session's tables would stand on their lines.

use crate::opc::part_names::PartNames;
use crate::page_background;
use crate::parts::settings::{SettingsPart, parse_settings_xml};
use crate::parts::styles::{StyleTable, parse_styles_xml};
use engine::builtin_table_styles::builtin_table_style;
use engine::{DocumentSettings, DocumentTree};

/// The first snapshot format that records the page colour.
const RECORDS_PAGE_COLOR: u8 = 3;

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
    let knows_color = format >= RECORDS_PAGE_COLOR;
    for doc in history {
        complete_table_styles(doc, &styles);
        if let Some(part) = &part {
            fill_absent(&mut doc.settings, part);
            doc.settings.display_background |= !knows_color && part.display_background;
        }
        if !knows_color && doc.settings.page_color.is_none() {
            doc.settings.page_color =
                page_background::read_color(&doc.document_envelope.root_to_body);
        }
    }
}

/// Every table style as this build reads it: the file's, or Word's own where
/// the editor added it. No command changes one.
fn complete_table_styles(doc: &mut DocumentTree, file: &StyleTable) {
    for (id, style) in &mut doc.table_styles {
        match file.by_id.get(id).and_then(|def| def.table.as_deref()) {
            Some(read) => style.complete_from(read),
            None => {
                if let Some(built_in) = builtin_table_style(id, None) {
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
        do_not_expand_shift_return,
        no_html_auto_spacing,
        gutter_at_top,
        compatibility_mode,
        auto_hyphenation,
        hyphenation_zone,
        consecutive_hyphen_limit,
        do_not_hyphenate_caps,
        protection,
        /* A command, or the review switch, changes these: what the snapshot
        says stands ("off" is an answer). */
        even_and_odd_headers: _,
        track_revisions: _,
        mirror_margins: _,
        display_background: _,
        /* Kept in the model outside `DocumentSettings`. */
        footnote_props: _,
        endnote_props: _,
        theme_font_lang: _,
        clr_scheme_mapping: _,
    } = part;
    let s = settings;
    s.default_tab_stop = s.default_tab_stop.or(*default_tab_stop_twips);
    s.decimal_symbol = s.decimal_symbol.or(*decimal_symbol);
    s.do_not_expand_shift_return |= do_not_expand_shift_return;
    s.no_html_auto_spacing |= no_html_auto_spacing;
    s.gutter_at_top |= gutter_at_top;
    s.compatibility_mode = s.compatibility_mode.or(*compatibility_mode);
    s.auto_hyphenation |= auto_hyphenation;
    s.hyphenation_zone = s.hyphenation_zone.or(*hyphenation_zone);
    s.consecutive_hyphen_limit = s.consecutive_hyphen_limit.or(*consecutive_hyphen_limit);
    s.do_not_hyphenate_caps |= do_not_hyphenate_caps;
    if s.protection.is_none() {
        s.protection.clone_from(protection);
    }
}

#[cfg(test)]
#[path = "restored_settings_tests.rs"]
mod tests;
