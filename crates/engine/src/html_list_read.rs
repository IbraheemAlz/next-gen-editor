//! The lists of a pasted or opened HTML fragment (issue #888): which list of
//! the document an item joins, and at which number.
//!
//! HTML counts by ELEMENT: an `<ol>` starts at one (`start`), every `<li>` is
//! one more (`value`), and the next `<ol>` starts again. A document counts by
//! LIST. So the outermost `<ul>` / `<ol>` is a list of its own, the elements
//! inside it are its levels, and where the document's count
//! ([`ListCounter`]) would give an item another number than the page shows,
//! the list is restarted at that number (`<w:startOverride>`).
//!
//! Some sources name the list of an item, and then its element says nothing:
//! our own copy (`data-nge-list`), Word (`mso-list`), Word for the web
//! (`data-listid`: there every item stands in an `<ol>` of its own).

use crate::ListItem;
use crate::html_css::{DRAWN_MARKER, declarations};
use crate::html_list_level::{LevelLook, SheetLevels};
use crate::html_tags::attr;
use crate::numbering::{
    ListCounter, ListSynthesisKind, LvlDef, MAX_LEVEL, NumFmt, NumberingDefinitions, stock_level,
};
use std::collections::HashMap;
use std::sync::Arc;

const LEVELS: usize = MAX_LEVEL as usize + 1;

/// The highest number Word lets a list start at.
const MAX_START: i32 = 32_767;

/// Lists (restarts included) one fragment adds to a document. The items of
/// any further one count on in the last.
const MAX_LISTS: usize = 1_000;

/// Which list of the fragment an item belongs to.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum FragmentList {
    /// The outermost `<ul>` / `<ol>` it is in, counted through the fragment.
    Element(u32),
    /// `data-nge-list`: a numId of the document it was copied from (our
    /// own clipboard) — kept where the target defines it alike.
    Own(u32),
    /// Issue #749 — Word's `mso-list: l<list> … lfo<lfo>`.
    Word { list: u32, lfo: u32 },
    /// Word for the web's `data-listid`.
    Web(u32),
}

/// What stands in front of the items, as the markup says it.
#[derive(Debug, Default)]
struct Markers {
    /// CSS (the last declaration that names one), else the `type` attribute.
    own: Option<Marker>,
    /// What the page puts there itself, in place of a marker or beside it.
    drawn: Option<NumFmt>,
}

#[derive(Clone, Debug, PartialEq)]
enum Marker {
    /// `list-style: none`.
    Nothing,
    /// `Bullet` for a `disc` / `circle` / `square`.
    Format(NumFmt),
}

/// An open list element.
#[derive(Debug)]
pub(crate) enum ListElement {
    List(ListTag),
    Item(ItemTag),
}

/// Whether `name` is an element of a list. (`<menu>` and the old `<dir>` are
/// a `<ul>` by other names.)
pub(crate) fn is_list_element(name: &str) -> bool {
    matches!(name, "ul" | "ol" | "li" | "menu" | "dir")
}

/// Of the open list elements `open`, outermost first, the ones a paragraph
/// is an item of: the innermost list and the `<li>` open in it.
pub(crate) fn innermost_item<'a>(
    open: impl DoubleEndedIterator<Item = &'a mut ListElement>,
) -> Option<(&'a mut ListTag, &'a mut ItemTag)> {
    let mut open = open.rev();
    let Some(ListElement::Item(item)) = open.next() else {
        return None;
    };
    Some((innermost_list(open)?, item))
}

/// The first list among `open`.
pub(crate) fn innermost_list<'a>(
    mut open: impl Iterator<Item = &'a mut ListElement>,
) -> Option<&'a mut ListTag> {
    open.find_map(|element| match element {
        ListElement::List(list) => Some(list),
        ListElement::Item(_) => None,
    })
}

/// An open `<ul>` / `<ol>`.
#[derive(Debug)]
pub(crate) struct ListTag {
    ordered: bool,
    source: Option<u32>,
    root: u32,
    /// How many lists it is in.
    depth: usize,
    markers: Markers,
    look: LevelLook,
    /// The number of its next `<li>`, and whether a `start` says where the
    /// numbers begin.
    next: i32,
    starts: bool,
    /// The list of the fragment its items are in, from the first one on.
    joined: Option<usize>,
}

impl ListTag {
    /// `data-nge-list`: the numId it had where it was copied.
    pub(crate) fn source(&self) -> Option<u32> {
        self.source
    }
}

/// An open `<li>`.
#[derive(Debug)]
pub(crate) struct ItemTag {
    /// The number the page shows, and whether the markup itself says it.
    number: i32,
    said: bool,
    markers: Markers,
    look: LevelLook,
    /// Word for the web: its list, and how many are around it there.
    web: Option<u32>,
    depth: usize,
    /// What its first paragraph became: an item, or (no marker) text.
    placed: Option<Option<ListItem>>,
}

/// Where a paragraph of an `<li>` goes.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum InItem {
    /// The item itself, still to be given its list.
    First,
    /// Text further down in the item, which has no number of its own.
    Under(ListItem),
    /// Text of an item nothing stands in front of.
    Text,
}

impl ItemTag {
    /// The `<li>` that `body`, declaring `css`, opens in `list`.
    pub(crate) fn open(body: &str, css: &str, list: Option<&mut ListTag>) -> Self {
        let value = integer(body, "value");
        let mut number = value.unwrap_or(1);
        let mut said = value.is_some();
        if let Some(list) = list {
            number = value.unwrap_or(list.next);
            said |= list.starts;
            list.next = number.saturating_add(1);
        }
        let level = integer(body, "data-aria-level").unwrap_or(1);
        ItemTag {
            number,
            said,
            markers: declared_marker(body, css),
            look: LevelLook::of_tag(body),
            web: attr(body, "data-listid").and_then(|id| id.trim().parse().ok()),
            depth: level.clamp(1, LEVELS as i32) as usize - 1,
            placed: None,
        }
    }

    pub(crate) fn place(&self) -> InItem {
        match self.placed {
            None => InItem::First,
            Some(Some(item)) => InItem::Under(item),
            Some(None) => InItem::Text,
        }
    }

    pub(crate) fn placed(&mut self, item: Option<ListItem>) {
        self.placed = Some(item);
    }
}

/// A `start` / `value`: a whole number, held to what Word can start at.
fn integer(body: &str, name: &str) -> Option<i32> {
    let n: i64 = attr(body, name)?.trim().parse().ok()?;
    Some(n.clamp(0, MAX_START.into()) as i32)
}

/// What a `<ul>` / `<ol>` / `<li>` that declares `css` says of its marker.
fn declared_marker(body: &str, css: &str) -> Markers {
    let mut markers = Markers::default();
    for (name, value) in declarations(css) {
        let mut words = value.split_ascii_whitespace();
        let named = match name.as_ref() {
            DRAWN_MARKER => {
                markers.drawn = drawn_marker(value);
                continue;
            }
            "list-style-type" => counter_style(value),
            "list-style" => words.find_map(counter_style),
            _ => continue,
        };
        markers.own = named.or(markers.own);
    }
    markers.own = markers.own.or_else(|| {
        let kind = attr(body, "type")?;
        let format = match kind.trim() {
            "1" => NumFmt::Decimal,
            "a" => NumFmt::LowerLetter,
            "A" => NumFmt::UpperLetter,
            "i" => NumFmt::LowerRoman,
            "I" => NumFmt::UpperRoman,
            other => return counter_style(other),
        };
        Some(Marker::Format(format))
    });
    markers
}

/// The marker a page draws as `content`: a counter in its style, else text or
/// a picture, which is a bullet. `None` when nothing shows.
fn drawn_marker(content: &str) -> Option<NumFmt> {
    if let Some((_, counter)) = content.split_once("counter") {
        let arguments = counter.split(')').next().unwrap_or_default();
        let style = arguments.rsplit(',').next().unwrap_or_default().trim();
        return match counter_style(style) {
            Some(Marker::Nothing) => None,
            Some(Marker::Format(format)) => Some(format),
            None => Some(NumFmt::Decimal),
        };
    }
    let shown = content.replace(['"', '\''], "");
    (!matches!(shown.trim(), "" | "none" | "normal")).then_some(NumFmt::Bullet)
}

/// A counter style of CSS ([Counter Styles Level 3](https://www.w3.org/TR/css-counter-styles-3/#predefined-counters))
/// as Word's number format; `None` for one Word has no format for (its
/// numbers are decimal then, as CSS falls back too) and for any other word.
fn counter_style(name: &str) -> Option<Marker> {
    let token = match name.to_ascii_lowercase().as_str() {
        "none" => return Some(Marker::Nothing),
        "disc" | "circle" | "square" => "bullet",
        "decimal" => "decimal",
        "decimal-leading-zero" => "decimalZero",
        "lower-alpha" | "lower-latin" => "lowerLetter",
        "upper-alpha" | "upper-latin" => "upperLetter",
        "lower-roman" => "lowerRoman",
        "upper-roman" => "upperRoman",
        "hebrew" => "hebrew1",
        "devanagari" => "hindiNumbers",
        "thai" => "thaiNumbers",
        "katakana" => "aiueoFullWidth",
        "katakana-iroha" => "irohaFullWidth",
        "cjk-heavenly-stem" => "ideographTraditional",
        "cjk-earthly-branch" => "ideographZodiac",
        _ => return None,
    };
    Some(Marker::Format(NumFmt::from_token(token)))
}

/// What an item asks of the list it goes into.
#[derive(Clone, Debug)]
pub(crate) struct Wanted {
    pub(crate) source: FragmentList,
    pub(crate) ordered: bool,
    pub(crate) level: u8,
    /// The number format its source shows; `None`: the source does not say,
    /// and the level keeps the one of a new list.
    pub(crate) format: Option<NumFmt>,
    /// What else its source shows in front of it (issue #1063).
    pub(crate) look: LevelLook,
    pub(crate) number: Option<i32>,
}

impl Wanted {
    /// The item that `item` opens in `list`; `None` when nothing stands in
    /// front of it.
    pub(crate) fn of(list: &ListTag, item: &ItemTag) -> Option<Self> {
        let format = match item.markers.own.as_ref().or(list.markers.own.as_ref()) {
            Some(Marker::Nothing) => {
                let drawn = item.markers.drawn.as_ref().or(list.markers.drawn.as_ref());
                Some(drawn?.clone())
            }
            Some(Marker::Format(format)) => Some(format.clone()),
            None => None,
        };
        let ordered = format
            .as_ref()
            .map_or(list.ordered, |f| *f != NumFmt::Bullet);
        let source = match (list.source, item.web) {
            (Some(id), _) => FragmentList::Own(id),
            (None, Some(id)) => FragmentList::Web(id),
            (None, None) => FragmentList::Element(list.root),
        };
        let level = list.depth.max(item.depth).min(LEVELS - 1) as u8;
        let look = item.look.within(&list.look);
        Some(Wanted {
            source,
            ordered,
            level,
            /* An `<ol>` that says nothing is decimal at every depth. */
            format: match source {
                FragmentList::Web(_) => format,
                _ => format.or(Some(NumFmt::Decimal)),
            }
            .filter(|_| ordered),
            look: match source {
                FragmentList::Web(_) => look.of_web_level(level),
                _ => look,
            },
            number: match source {
                FragmentList::Element(_) => Some(item.number),
                FragmentList::Web(_) => item.said.then_some(item.number),
                /* The copy brings the list, not the place in it: its items
                count from one, as in Word. */
                _ => None,
            }
            .filter(|_| ordered),
        })
    }
}

/// One list of the fragment, as the document has it.
struct Joined {
    source: FragmentList,
    ordered: bool,
    /// Added for the fragment: its levels are formatted and numbered as the
    /// fragment shows them. A list the document had stays as it is.
    added: bool,
    /// The num the items of each level take: the list's, or its last restart.
    nums: [u32; LEVELS],
    /// The number format of each level that has an item.
    formats: [Option<NumFmt>; LEVELS],
}

impl Joined {
    fn takes(&self, want: &Wanted) -> bool {
        self.source == want.source
            /* Word's list may count on one level and not on another: the
            sheet says all of them. */
            && (self.ordered == want.ordered || matches!(want.source, FragmentList::Word { .. }))
            && (want.format.is_none()
                || self.formats[usize::from(want.level)]
                    .as_ref()
                    .is_none_or(|f| Some(f) == want.format.as_ref()))
    }
}

/// The lists of one fragment.
#[derive(Default)]
pub(crate) struct FragmentLists {
    roots: u32,
    joined: Vec<Joined>,
    counter: ListCounter,
    added: usize,
    /// Issue #970 — the numIds the fragment says how to recognise: is it
    /// this document's list of that number? One the fragment only numbers
    /// (an older copy) is taken as before.
    pub(crate) own: HashMap<u32, bool>,
    /// The levels of Word's lists.
    pub(crate) sheet: SheetLevels,
}

impl FragmentLists {
    /// The list element that `<ul` / `<ol` + `body`, declaring `css`, opens
    /// inside `outer`.
    pub(crate) fn open(
        &mut self,
        name: &str,
        body: &str,
        css: &str,
        outer: Option<&ListTag>,
    ) -> ListTag {
        let start = integer(body, "start");
        ListTag {
            ordered: name == "ol",
            source: attr(body, "data-nge-list").and_then(|v| v.trim().parse().ok()),
            root: outer.map_or_else(
                || {
                    self.roots += 1;
                    self.roots
                },
                |outer| outer.root,
            ),
            depth: outer.map_or(0, |outer| outer.depth + 1),
            markers: declared_marker(body, css),
            look: LevelLook::of_tag(body),
            next: start.unwrap_or(1),
            starts: start.is_some(),
            joined: None,
        }
    }

    /// Did the fragment add a list to the document?
    pub(crate) fn grew(&self) -> bool {
        self.added > 0
    }

    /// The numId of the document's own list `source` names.
    pub(crate) fn known(&self, source: FragmentList) -> Option<u32> {
        match source {
            FragmentList::Own(id) if self.own.get(&id).copied().unwrap_or(true) => Some(id),
            _ => None,
        }
    }

    /// The item of `numbering` for `want`, an item of the open element
    /// `list` (`None`: Word's markup has no list elements).
    pub(crate) fn join(
        &mut self,
        numbering: &mut Arc<NumberingDefinitions>,
        want: &Wanted,
        list: Option<&mut ListTag>,
    ) -> ListItem {
        let ilvl = want.level;
        let level = usize::from(ilvl);
        let at = list
            .as_ref()
            .and_then(|l| l.joined)
            .filter(|&at| self.joined[at].ordered == want.ordered)
            .or_else(|| self.joined.iter().position(|j| j.takes(want)))
            .unwrap_or_else(|| self.add(numbering, want));
        if let Some(list) = list {
            list.joined = Some(at);
        }
        let joined = &mut self.joined[at];
        let item = |num_id| ListItem { num_id, ilvl };
        if !joined.added {
            return item(joined.nums[level]);
        }
        if joined.formats[level].is_none() {
            let known = numbering.level_for(joined.nums[level], ilvl).cloned();
            let mut wanted = known.clone();
            if let Some(level) = &mut wanted {
                level.num_fmt = want.format.clone().unwrap_or(level.num_fmt.clone());
            }
            let wanted = wanted.map(|level| want.look.on(level));
            joined.formats[level] = wanted.as_ref().map(|l| l.num_fmt.clone());
            if let Some(wanted) = wanted.filter(|w| known.as_ref() != Some(w)) {
                Arc::make_mut(numbering).set_level(joined.nums[level], wanted);
            }
        }
        if !want.ordered {
            return item(joined.nums[level]);
        }
        let shown = self
            .counter
            .count(numbering, item(joined.nums[level]))
            .and_then(|numbers| numbers.get(level).copied().flatten());
        /* Only an element's own numbers are certain for every item. */
        if let FragmentList::Element(_) = want.source
            && let Some(first) = want.number.filter(|&n| shown != Some(n))
            && self.added < MAX_LISTS
            && let Some(restarted) =
                Arc::make_mut(numbering).restart_list_at(joined.nums[level], ilvl, first)
        {
            self.added += 1;
            joined.nums[level] = restarted;
            self.counter.count(numbering, item(restarted));
        }
        let num_id = joined.nums[level];
        joined.nums[level..].fill(num_id);
        item(num_id)
    }

    /// The list of `want`: the document's own, else a new one.
    fn add(&mut self, numbering: &mut Arc<NumberingDefinitions>, want: &Wanted) -> usize {
        let own = self
            .known(want.source)
            .filter(|&id| numbering.is_numbered(id, want.level) == Some(want.ordered));
        if own.is_none()
            && self.added >= MAX_LISTS
            && let Some(last) = self
                .joined
                .iter()
                .rposition(|j| j.added && j.ordered == want.ordered)
        {
            return last;
        }
        let num_id = own.unwrap_or_else(|| {
            self.added += 1;
            let numbering = Arc::make_mut(numbering);
            let id = numbering.start_list_of(self.levels(want));
            if let Some(first) = want.number.filter(|&n| n != 1) {
                numbering.start_list_at(id, want.level, first);
            }
            id
        });
        self.joined.push(Joined {
            source: want.source,
            ordered: want.ordered,
            added: own.is_none(),
            nums: [num_id; LEVELS],
            formats: Default::default(),
        });
        self.joined.len() - 1
    }

    /// The levels of a new list for `want`: Word's, as its sheet has them,
    /// else those of a new list, the item's own in the look of its source.
    fn levels(&self, want: &Wanted) -> Vec<LvlDef> {
        let level = |ilvl| match want.source {
            FragmentList::Word { list, .. } => {
                let look = self.sheet.get(&(list, ilvl + 1)).cloned();
                look.unwrap_or_default()
                    .level(ilvl, ListSynthesisKind::Number)
            }
            _ => {
                let kind = match want.ordered {
                    true => ListSynthesisKind::Number,
                    false => ListSynthesisKind::Bullet,
                };
                match ilvl == want.level {
                    true => want.look.level(ilvl, kind),
                    false => stock_level(kind, ilvl),
                }
            }
        };
        (0..=MAX_LEVEL).map(level).collect()
    }
}

#[cfg(test)]
#[path = "html_list_read_tests.rs"]
mod tests;
