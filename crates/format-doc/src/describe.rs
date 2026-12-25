//! Test support: a document as lines of text, one per fact, so that two trees
//! can be compared and a difference read. What only says where something came
//! from (source bytes, relationship ids) is left out.

use std::fmt::{Debug, Write};

use engine::drawing::{Drawing, ShapeFill, ShapeGeometry};
use engine::{
    Block, DocumentTree, GrabBag, InlineKind, NoteType, Paragraph, Revision, SectionProps,
    SpanStyle, StyleRun, Table,
};

/// A document imported, saved as a `.docx` and read again says the same.
#[track_caller]
pub(crate) fn assert_survives_a_save(document: &DocumentTree) -> DocumentTree {
    let saved = format_docx::save_docx(document).expect("it saves");
    let again = format_docx::read_docx(&saved).expect("it opens");
    assert!(again.warnings.is_empty(), "{:?}", again.warnings);
    let mut after = again.document;
    /* The writer defines the styles that its own runs name. */
    after
        .char_styles
        .retain(|id, _| document.char_styles.contains_key(id));
    /* It adds the lines over the notes too, and the settings name them. */
    let (was, is) = (&document.settings, &mut after.settings);
    for (was, is) in [
        (&was.footnote_separators, &mut is.footnote_separators),
        (&was.endnote_separators, &mut is.endnote_separators),
    ] {
        is.named.clone_from(&was.named);
    }
    assert_same(document, &after);
    let paragraph = document.styles.values().map(|s| (&s.id, &s.run));
    let character = document.char_styles.values().map(|s| (&s.id, &s.run));
    for (id, run) in paragraph.chain(character) {
        let says = saved_style(&after, id);
        for kept in GrabBag::fragments_of(&run.grab_bag) {
            let kept = String::from_utf8_lossy(kept);
            assert!(says.contains(&*kept), "{id} has lost {kept}: {says}");
        }
    }
    after
}

/// The `<w:style>` of `id` in the package `saved` was read from. What the model
/// has no field for is read from there by nobody, so it is looked up here.
pub(crate) fn saved_style(saved: &DocumentTree, id: &str) -> String {
    let package = saved.source_package.as_deref().expect("a package");
    let part = package.entry("word/styles.xml").expect("styles");
    let part = String::from_utf8_lossy(part);
    let named = format!(" w:styleId=\"{id}\"");
    let at = part.find(&named).unwrap_or_else(|| panic!("no style {id}"));
    let end = part[at..].find("</w:style>").expect("its end");
    part[at..at + end].to_owned()
}

#[track_caller]
pub(crate) fn assert_same(before: &DocumentTree, after: &DocumentTree) {
    let (a, b) = (describe(before), describe(after));
    if a == b {
        return;
    }
    let only = |one: &str, other: &str| -> Vec<String> {
        let mut left: Vec<&str> = other.lines().collect();
        let gone = one.lines().filter(|line| {
            let found = left.iter().position(|l| l == line);
            found.map(|i| left.remove(i)).is_none()
        });
        gone.map(str::to_owned).collect()
    };
    panic!(
        "only before the save:\n{}\nonly after it:\n{}",
        only(&a, &b).join("\n"),
        only(&b, &a).join("\n")
    );
}

pub(crate) fn describe(d: &DocumentTree) -> String {
    let mut out = String::new();
    line(&mut out, 0, "settings", &d.settings);
    line(&mut out, 0, "footnotes", &d.footnote_props);
    line(&mut out, 0, "endnotes", &d.endnote_props);
    let body: Vec<Block> = d.blocks.iter().cloned().collect();
    blocks(&mut out, 0, &body);
    section(&mut out, 0, &d.body_section);
    for (what, stories) in [("header", &d.headers), ("footer", &d.footers)] {
        let mut rids: Vec<_> = stories.keys().collect();
        engine::sort::natural(&mut rids);
        for (i, rid) in rids.into_iter().enumerate() {
            line(&mut out, 0, what, &i);
            blocks(&mut out, 1, &stories[rid]);
        }
    }
    for stories in [&d.footnote_stories, &d.endnote_stories] {
        let of_text = |n: &&engine::NoteStory| n.note_type == NoteType::Normal;
        let mut notes: Vec<_> = stories.values().filter(of_text).collect();
        engine::sort::by_key(&mut notes, |n| n.id);
        for n in notes {
            line(&mut out, 0, "note", &(n.kind, n.id));
            blocks(&mut out, 1, &n.body);
        }
    }
    let mut comments: Vec<_> = d.comment_defs.iter().collect();
    engine::sort::by_key(&mut comments, |(id, _)| **id);
    for (id, c) in comments {
        let said = (id, &c.author, &c.date, &c.paragraphs, c.parent_id);
        line(&mut out, 0, "comment", &said);
    }
    for r in &d.comment_ranges {
        line(&mut out, 0, "commented", r);
    }
    let mut styles: Vec<_> = d.styles.values().collect();
    engine::sort::by_key(&mut styles, |s| s.id.clone());
    for s in styles {
        let links = (&s.id, &s.name, &s.based_on, &s.next, &s.link, s.is_default);
        line(&mut out, 0, "style", &links);
        line(&mut out, 1, "gallery", &s.gallery);
        line(&mut out, 1, "para", &bare(&s.para));
        line(&mut out, 1, "run", &bagless(&s.run));
    }
    let mut styles: Vec<_> = d.char_styles.values().collect();
    engine::sort::by_key(&mut styles, |s| s.id.clone());
    for s in styles {
        let run = bagless(&s.run);
        line(
            &mut out,
            0,
            "character style",
            &engine::CharacterStyle { run, ..s.clone() },
        );
    }
    line(&mut out, 0, "paragraph defaults", &bare(&d.style_defaults));
    line(&mut out, 0, "run defaults", &d.style_run_defaults);
    let mut lists: Vec<_> = d.numbering.abstract_nums.values().collect();
    engine::sort::by_key(&mut lists, |a| a.id);
    for list in lists {
        for level in &list.levels {
            line(&mut out, 0, "level", &(list.id, level));
        }
    }
    let mut nums: Vec<_> = d.numbering.num_instances.values().collect();
    engine::sort::by_key(&mut nums, |n| n.num_id);
    for n in nums {
        line(&mut out, 0, "list", n);
    }
    let blob = |b: &engine::ImageBlob| {
        let sum = b
            .data
            .iter()
            .fold(0u32, |s, &v| s.wrapping_mul(31).wrapping_add(u32::from(v)));
        format!("{} of {} bytes, {sum:x}", b.content_type, b.data.len())
    };
    let mut media: Vec<_> = d.media.values().map(blob).collect();
    engine::sort::natural(&mut media);
    for picture in media {
        line(&mut out, 0, "media", &picture);
    }
    out
}

/// One line: `what` and those fields of `value` that say something.
fn line(out: &mut String, depth: usize, what: &str, value: &impl Debug) {
    let mut said = format!("{value:?}");
    for nothing in [": None", ": false", ": 0", ": {}", ": []", ": NoRevisions"] {
        let mut from = 0;
        while let Some(i) = said[from..].find(nothing).map(|i| i + from) {
            let end = i + nothing.len();
            let name = said[..i].rfind([' ', '{', '(']).map_or(0, |x| x + 1);
            match said.as_bytes().get(end) {
                Some(b',') => said.replace_range(name..(end + 2).min(said.len()), ""),
                Some(b' ' | b'}') => said.replace_range(name..end, ""),
                _ => {
                    from = end;
                    continue;
                }
            }
            from = name;
        }
    }
    let _ = writeln!(out, "{}{what} {said}", "  ".repeat(depth));
}

/// `p` without the XML it carries along, and without its tracked change,
/// which has a line of its own.
fn bare(p: &engine::ParaProperties) -> engine::ParaProperties {
    let mut p = p.clone();
    (p.grab_bag, p.change) = (None, None);
    p
}

/// The formatting of a style without the XML it carries along ([`saved_style`]).
fn bagless(run: &SpanStyle) -> SpanStyle {
    SpanStyle {
        grab_bag: None,
        ..run.clone()
    }
}

/// `style` without the `<w:rPrChange>` it was read with, which its record says,
/// and the `<w:kern>`, which its typography says (issue #912).
fn unrecorded(style: &SpanStyle) -> SpanStyle {
    let mut style = style.clone();
    if let Some(bag) = &mut style.grab_bag {
        let said = [&b"<w:rPrChange"[..], b"<w:kern"];
        bag.fragments
            .retain(|f| !said.iter().any(|name| f.starts_with(name)));
        if bag.fragments.is_empty() {
            style.grab_bag = None;
        }
    }
    style
}

/// The formatting of `spans`; a record in the XML of one no longer cuts it.
fn runs(spans: &[StyleRun]) -> Vec<StyleRun> {
    let mut out: Vec<StyleRun> = Vec::new();
    for s in spans {
        let style = unrecorded(&s.style);
        match out.last_mut() {
            Some(last) if last.end == s.start && last.style == style => last.end = s.end,
            _ if style == SpanStyle::default() => {}
            _ => out.push(StyleRun { style, ..s.clone() }),
        }
    }
    out
}

/// Tracked changes: a line for each, without the number a file gives it. Those
/// of one kind that touch are one, however many elements spell it.
fn changes(out: &mut String, depth: usize, what: &str, revisions: &[Revision]) {
    let mut all: Vec<Revision> = Vec::new();
    let mut sorted = revisions.to_vec();
    engine::sort::by_key(&mut sorted, |r| (format!("{:?}", r.kind), r.start));
    for mut r in sorted {
        r.id = None;
        r.prev_attrs = r
            .prev_attrs
            .map(|style| unrecorded(&style))
            .filter(|style| *style != SpanStyle::default());
        match all.last_mut() {
            Some(last)
                if last.end == r.start
                    && r.start < r.end
                    && (last.kind, &last.author, &last.date) == (r.kind, &r.author, &r.date)
                    && last.prev_attrs == r.prev_attrs =>
            {
                last.end = r.end;
            }
            _ => all.push(r),
        }
    }
    for r in all {
        line(out, depth, what, &r);
    }
}

fn section(out: &mut String, depth: usize, s: &SectionProps) {
    let mut s = s.clone();
    s.source_xml = None;
    /* Which story each slot names is a matter of order, not of ids. */
    for refs in [&mut s.header_refs, &mut s.footer_refs] {
        for slot in [&mut refs.default, &mut refs.first, &mut refs.even] {
            *slot = slot.take().map(|_| "a story of its own".into());
        }
    }
    let change = s.change.take();
    line(out, depth, "section", &s);
    if let Some(change) = change {
        changes(out, depth + 1, "section changed", &[change.revision]);
        section(out, depth + 1, &change.before);
    }
}

fn blocks(out: &mut String, depth: usize, blocks: &[Block]) {
    for block in blocks {
        match block {
            Block::Paragraph(p) => paragraph(out, depth, p),
            Block::Table(t) => table(out, depth, t),
        }
    }
}

fn table(out: &mut String, depth: usize, t: &Table) {
    let mut props = t.props.clone();
    props.grab_bag = None;
    line(out, depth, "table", &(&t.grid, props));
    for row in &t.rows {
        let mut props = row.props.clone();
        props.grab_bag = None;
        let revisions = std::mem::take(&mut props.revisions);
        line(out, depth + 1, "row", &props);
        changes(out, depth + 2, "row changed", &revisions);
        for cell in &row.cells {
            let mut props = cell.props.clone();
            props.grab_bag = None;
            props.grid_span = props.grid_span.max(1);
            line(out, depth + 2, "cell", &props);
            self::blocks(out, depth + 3, &cell.blocks);
        }
    }
}

fn paragraph(out: &mut String, depth: usize, p: &Paragraph) {
    line(out, depth, "paragraph", &(&p.text, &p.style_id));
    let depth = depth + 1;
    line(out, depth, "own", &bare(&p.direct_overrides));
    line(out, depth, "shown", &bare(&p.props));
    if p.list_item.is_some() {
        line(out, depth, "item", &(&p.list_item, &p.resolved_marker));
        line(out, depth, "item indent", &p.resolved_list_indent);
    }
    if let Some(change) = p.props_change() {
        changes(
            out,
            depth,
            "paragraph changed",
            std::slice::from_ref(&change.revision),
        );
        let was = (&change.style_id, &change.list_item, bare(&change.props));
        line(out, depth, "it was", &was);
    }
    for s in runs(&p.spans) {
        line(out, depth, "run", &s);
    }
    let mark = p.mark_style.as_deref().map(unrecorded);
    if let Some(mark) = mark.filter(|mark| *mark != SpanStyle::default()) {
        line(out, depth, "mark", &mark);
    }
    changes(out, depth, "changed", &p.revisions);
    changes(out, depth, "mark changed", &p.mark_revisions);
    for o in &p.inline_objects {
        match &o.kind {
            InlineKind::TextBox {
                width_emu,
                height_emu,
                story,
            } => {
                let insets = [
                    story.inset_left_emu,
                    story.inset_top_emu,
                    story.inset_right_emu,
                    story.inset_bottom_emu,
                ];
                let shape = (width_emu, height_emu, story.fill, &story.outline, insets);
                line(out, depth, "box", &(o.at, shape));
                blocks(out, depth + 1, &story.body);
            }
            InlineKind::Image {
                width_emu,
                height_emu,
                framing,
                ..
            } => line(
                out,
                depth,
                "picture",
                &(o.at, width_emu, height_emu, framing, &o.look),
            ),
            kind => line(out, depth, "object", &(o.at, kind)),
        }
        if let Some(anchor) = &o.anchor {
            /* The name and the wrap as the file spells them. */
            let mut anchor = anchor.clone();
            (anchor.wrap_xml, anchor.doc_pr_xml) = (None, None);
            line(out, depth + 1, "anchor", &anchor);
        }
        if let Some(drawing) = &o.drawing {
            /* Neither the names of its pictures nor the bytes of its texts;
            each reader ends the line that closes an outline in its own way. */
            let (mut drawing, mut texts) = (Drawing::clone(drawing), Vec::new());
            for shape in &mut drawing.shapes {
                if let ShapeFill::Picture { key, .. } = &mut shape.fill {
                    *key = "a picture".into();
                }
                if let ShapeGeometry::Custom(path) = &mut shape.geometry {
                    *path = path.replace("Z \n", "Z\n");
                }
                if let Some(text) = &mut shape.text {
                    texts.push(std::mem::take(&mut text.story));
                }
            }
            line(out, depth + 1, "drawing", &drawing);
            for mut story in texts {
                let body = std::mem::take(&mut story.body);
                story.dirty = false;
                line(out, depth + 2, "text", &story);
                blocks(out, depth + 2, &body);
            }
        }
    }
    for f in &p.fields {
        let field = (f.start, f.end, &f.instruction, &f.span, f.is_locked());
        line(out, depth, "field", &field);
    }
    for h in &p.hyperlinks {
        let tip = h.attrs.iter().find(|a| a.name == "w:tooltip");
        let link = (h.start, h.end, &h.target, tip.map(|a| &a.value));
        line(out, depth, "link", &link);
    }
    for b in &p.bookmarks {
        line(out, depth, "bookmark", &b.name);
    }
    let markers = p.source_markup.iter().flat_map(|m| &m.markers);
    for m in markers.filter(|m| m.comment.is_none() && m.toc_bookmark.is_none()) {
        let xml = String::from_utf8_lossy(&m.xml);
        /* The writer's own: the mark a comment stands at, and the run it
        spells an empty paragraph with. */
        if !xml.contains("<w:commentReference")
            && !xml.contains("<w:t xml:space=\"preserve\"></w:t>")
        {
            line(out, depth, "marker", &(m.at, xml));
        }
    }
    if let Some(s) = &p.section_end {
        section(out, depth, s);
    }
}
