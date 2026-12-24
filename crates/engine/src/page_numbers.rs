//! Issue #863 — page numbers: Word's Insert > Page Numbers. A `PAGE` field,
//! or "Page 1 of 5" with a `NUMPAGES` one, in a paragraph of its own at the
//! top of the header or footer of a section.
//!
//! The parts a section shares with the ones before it ("Link to Previous")
//! are edited where they stand, so the number shows in all of them. The page
//! a title page has for itself (`<w:titlePg/>`) gets none, as in Word: that
//! is what "Different first page" is for.

use crate::fields::TypedField;
use crate::{
    Alignment, Block, BlockPath, BodyFragment, BodyPassthrough, DocumentTree, HeaderFooterRole,
    LogicalPos, Paragraph, TextDirection, resolve_hf_inheritance,
};

/// The side of the PAGE the number stands on, whatever the text's direction.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PageSide {
    Left,
    Center,
    Right,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PageNumbers {
    /// In the header, else in the footer.
    pub top: bool,
    pub side: PageSide,
    /// "Page 1 of 5" instead of "1".
    pub total: bool,
    /// The paragraph reads from right to left, its words too.
    pub rtl: bool,
}

/// What stands before the number and between it and the count.
struct Words {
    page: &'static str,
    of: &'static str,
}

const ENGLISH: Words = Words {
    page: "Page ",
    of: " of ",
};
const ARABIC: Words = Words {
    page: "صفحة ",
    of: " من ",
};
/// A right-to-left language the editor has no words for.
const NO_WORDS: Words = Words {
    page: "",
    of: " / ",
};

/// The page numbers of `p`, from their first word to their last digit: one
/// word or sign between the number and the count ("3 of 9", "3 / 9", "3 sur
/// 9") is part of them, a word in front only when it is one of ours.
fn numbers_in(p: &Paragraph) -> Vec<(u32, u32)> {
    let mut found: Vec<(u32, u32)> = Vec::new();
    for (i, f) in p.fields.iter().enumerate() {
        if f.typed() != TypedField::Page || found.last().is_some_and(|(_, hi)| f.start < *hi) {
            continue;
        }
        let count = p.fields.get(i + 1).filter(|g| {
            let between = p.text.get(f.end as usize..g.start as usize);
            g.typed() == TypedField::NumPages
                && between.is_some_and(|t| !t.contains('\t') && t.split_whitespace().count() <= 1)
        });
        let before = p.text.get(..f.start as usize).unwrap_or_default();
        let word = [ENGLISH.page, ARABIC.page]
            .iter()
            .find(|word| before.ends_with(**word))
            .map_or(0, |word| word.len() as u32);
        found.push((f.start - word, count.map_or(f.end, |g| g.end)));
    }
    found
}

/// Take the page numbers out of `p`. Whether they were all it held, dashes
/// around them included.
fn take_numbers(p: &mut Paragraph) -> bool {
    let numbers = numbers_in(p);
    if numbers.is_empty() {
        return false;
    }
    for (lo, hi) in numbers.into_iter().rev() {
        *p = p.delete_text(lo, hi);
    }
    let bare = !p.text.contains(char::is_alphanumeric) && p.inline_objects.is_empty();
    if bare {
        *p = p.delete_text(0, p.text.len() as u32);
    }
    bare
}

/// Take block `i` out of a band. What stood around it in the file and is not
/// its own (half of a content control, a bookmark) goes to its neighbours.
fn remove_block(blocks: &mut Vec<Block>, i: usize) {
    let Some(BodyPassthrough { before, after }) =
        blocks.remove(i).body_xml_mut().take().map(|m| *m)
    else {
        return;
    };
    /* A content control around this block alone (Word wraps the numbers it
    puts in) goes with it. */
    let opened: Vec<u32> = before
        .iter()
        .filter_map(|f| match f {
            BodyFragment::Open { id, .. } => Some(*id),
            _ => None,
        })
        .collect();
    let closed: Vec<u32> = after
        .iter()
        .filter_map(|f| match f {
            BodyFragment::Close { id } => Some(*id),
            _ => None,
        })
        .collect();
    let stays = |f: &BodyFragment| match f {
        BodyFragment::Open { id, .. } => !closed.contains(id),
        BodyFragment::Close { id } => !opened.contains(id),
        BodyFragment::Verbatim { xml } => !xml.iter().all(u8::is_ascii_whitespace),
    };
    let mut before: Vec<BodyFragment> = before.into_iter().filter(stays).collect();
    let mut after: Vec<BodyFragment> = after.into_iter().filter(stays).collect();
    match blocks.get_mut(i) {
        Some(next) if !before.is_empty() => {
            let markup = next.body_xml_mut().get_or_insert_default();
            before.append(&mut markup.before);
            markup.before = before;
        }
        Some(_) => {}
        None => {
            before.append(&mut after);
            after = before;
        }
    }
    if let Some(previous) = i.checked_sub(1).and_then(|i| blocks.get_mut(i))
        && !after.is_empty()
    {
        let markup = previous.body_xml_mut().get_or_insert_default();
        markup.after.append(&mut after);
    }
}

/// Take every page number out of a band. A paragraph that was nothing else
/// goes too, unless its container would be left without one.
fn clear_numbers(blocks: &mut Vec<Block>) {
    let mut i = 0;
    while i < blocks.len() {
        let bare = match &mut blocks[i] {
            Block::Paragraph(p) => take_numbers(p),
            Block::Table(t) => {
                for cell in t.rows.iter_mut().flat_map(|r| &mut r.cells) {
                    let had = shown(&cell.blocks);
                    clear_numbers(&mut cell.blocks);
                    t.dirty |= had != shown(&cell.blocks);
                }
                false
            }
        };
        /* A table needs a paragraph behind it. */
        let another = i + 1 < blocks.len() || i > 0 && blocks[i - 1].as_paragraph().is_some();
        if bare && another {
            remove_block(blocks, i);
        } else {
            i += 1;
        }
    }
}

/// What a band shows, paragraph by paragraph: two bands that show the same
/// need no undo step between them.
fn shown(blocks: &[Block]) -> Vec<String> {
    let mut out = Vec::new();
    for block in blocks {
        match block {
            Block::Paragraph(p) => out.push(format!(
                "{:?} {:?} {} {}",
                p.props.alignment,
                p.props.direction,
                p.fields.len(),
                p.text
            )),
            Block::Table(t) => {
                for cell in t.rows.iter().flat_map(|r| &r.cells) {
                    out.push("cell".to_owned());
                    out.append(&mut shown(&cell.blocks));
                }
            }
        }
    }
    out
}

impl DocumentTree {
    /// Put page numbers into the section that holds top-level block `block`,
    /// or (`None`) take the ones it shows away. Numbers already in the same
    /// band are replaced. `None` when nothing changes.
    pub fn try_set_page_numbers(&self, block: u32, numbers: Option<PageNumbers>) -> Option<Self> {
        let sections = self.effective_sections();
        let at = sections
            .iter()
            .position(|s| (s.start_block..s.end_block).contains(&block))
            .unwrap_or(sections.len().saturating_sub(1));
        let mut next = self.clone();
        let mut changed = false;
        let Some(numbers) = numbers else {
            let (headers, footers) = resolve_hf_inheritance(&sections).into_iter().nth(at)?;
            for (top, refs) in [(true, headers), (false, footers)] {
                for rid in [refs.default, refs.first, refs.even].into_iter().flatten() {
                    changed |= next.edit_band(top, &rid, |_, mut blocks| {
                        clear_numbers(&mut blocks);
                        blocks
                    });
                }
            }
            return changed.then_some(next);
        };
        let mut roles = vec![HeaderFooterRole::Default];
        if self.settings.even_and_odd_headers {
            roles.push(HeaderFooterRole::Even);
        }
        for role in roles {
            let (headers, footers) = resolve_hf_inheritance(&next.effective_sections())
                .into_iter()
                .nth(at)?;
            let refs = if numbers.top { headers } else { footers };
            let rid = match refs.resolve(role) {
                Some(rid) => rid.to_owned(),
                /* Nothing up to here: all these sections are linked, and the
                first of them is where Word keeps what they share. */
                None => {
                    let rid = next.fresh_hf_rid();
                    let start = LogicalPos::new(BlockPath::top(sections.first()?.start_block), 0);
                    let seed = vec![Block::Paragraph(next.new_paragraph())];
                    next = next
                        .with_band(numbers.top, &rid, seed)
                        .set_section_hf_ref_at(start, numbers.top, role, Some(&rid));
                    rid
                }
            };
            changed |= next.edit_band(numbers.top, &rid, |doc, mut blocks| {
                clear_numbers(&mut blocks);
                doc.with_number(blocks, numbers)
            });
        }
        changed.then_some(next)
    }

    fn with_band(&self, top: bool, rid: &str, blocks: Vec<Block>) -> Self {
        if top {
            self.with_updated_header_part(rid, blocks)
        } else {
            self.with_updated_footer_part(rid, blocks)
        }
    }

    /// Whether the band shows something else after `edit`.
    fn edit_band(
        &mut self,
        top: bool,
        rid: &str,
        edit: impl FnOnce(&Self, Vec<Block>) -> Vec<Block>,
    ) -> bool {
        let parts = if top { &self.headers } else { &self.footers };
        let Some(old) = parts.get(rid) else {
            return false;
        };
        let new = edit(self, old.clone());
        if shown(&new) == shown(old) {
            return false;
        }
        *self = self.with_band(top, rid, new);
        true
    }

    /// `blocks` with the number in its first paragraph: the empty one that
    /// stands there, else a new one like the band's first.
    fn with_number(&self, mut blocks: Vec<Block>, numbers: PageNumbers) -> Vec<Block> {
        let first = blocks.first().and_then(Block::as_paragraph);
        if first.is_none_or(|p| !p.text.is_empty()) {
            let style = first.and_then(|p| p.style_id.clone());
            blocks.insert(0, Block::Paragraph(self.new_paragraph_in_style(style)));
        }
        let mut band = self.with_blocks(blocks.into_iter().collect());
        let at = |offset: u32| LogicalPos::new(BlockPath::top(0), offset);
        let mut end = 0;
        let mut put = |text: &str, instruction: Option<&str>| {
            band = match instruction {
                Some(instruction) => band.insert_field_at(at(end), instruction, text),
                None => band.insert_text(at(end), text),
            };
            end += text.len() as u32;
        };
        let words = match (numbers.rtl, self.is_arabic()) {
            (false, _) => &ENGLISH,
            (true, true) => &ARABIC,
            (true, false) => &NO_WORDS,
        };
        if numbers.total {
            put(words.page, None);
        }
        put("1", Some("PAGE"));
        if numbers.total {
            put(words.of, None);
            put("1", Some("NUMPAGES"));
        }
        /* The direction is said only where it is not the paragraph's own. */
        let reads_rtl = band
            .paragraph_at_path(&BlockPath::top(0))
            .is_some_and(|p| p.props.direction == Some(TextDirection::Rtl));
        if reads_rtl != numbers.rtl {
            let direction = if numbers.rtl {
                TextDirection::Rtl
            } else {
                TextDirection::Ltr
            };
            band = band.set_direction(at(0), at(0), direction);
        }
        let align = match (numbers.side, numbers.rtl) {
            (PageSide::Center, _) => Alignment::Center,
            (PageSide::Left, false) | (PageSide::Right, true) => Alignment::Start,
            (PageSide::Right, false) | (PageSide::Left, true) => Alignment::End,
        };
        band.set_alignment(at(0), at(0), align)
            .blocks
            .into_iter()
            .collect()
    }

    /// Whether right-to-left text of this document is Arabic: what the
    /// defaults say, and Word's own complex-script default when they do not.
    fn is_arabic(&self) -> bool {
        let lang = self.style_run_defaults.lang.as_ref();
        lang.and_then(|l| l.bidi.as_deref())
            .or_else(|| self.theme.as_deref()?.font_lang.bidi.as_deref())
            .is_none_or(|tag| tag.split(['-', '_']).next() == Some("ar"))
    }
}

#[cfg(test)]
#[path = "page_numbers_tests.rs"]
mod tests;
