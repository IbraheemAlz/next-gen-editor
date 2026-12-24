//! Captions (issue #866): what a caption made now would stand beside, and
//! the two commands around `engine::captions`.

use super::*;
use bridge::{CaptionNumber, CaptionSubject, ErrorKind};
use engine::{Caption, ChapterSeparator, InChapter, PageNumFormat};

const NUMBERS: [CaptionNumber; 7] = [
    CaptionNumber::Arabic,
    CaptionNumber::LowerLetter,
    CaptionNumber::UpperLetter,
    CaptionNumber::LowerRoman,
    CaptionNumber::UpperRoman,
    CaptionNumber::ArabicAlpha,
    CaptionNumber::ArabicAbjad,
];

fn number_format(number: CaptionNumber) -> PageNumFormat {
    match number {
        CaptionNumber::Arabic => PageNumFormat::Decimal,
        CaptionNumber::LowerLetter => PageNumFormat::LowerLetter,
        CaptionNumber::UpperLetter => PageNumFormat::UpperLetter,
        CaptionNumber::LowerRoman => PageNumFormat::LowerRoman,
        CaptionNumber::UpperRoman => PageNumFormat::UpperRoman,
        CaptionNumber::ArabicAlpha => PageNumFormat::ArabicAlpha,
        CaptionNumber::ArabicAbjad => PageNumFormat::ArabicAbjad,
    }
}

/// What a caption is made beside.
struct Subject {
    kind: CaptionSubject,
    /// The block the caption goes above or below.
    beside: EngineBlockPath,
    /// The text there runs right to left.
    rtl: bool,
}

impl Engine {
    /// The picture at `picture`, or the one the selection covers; else the
    /// innermost table the caret is in; else the caret's paragraph.
    fn caption_subject(
        &self,
        what: &str,
        picture: Option<BridgeLogicalPos>,
    ) -> Result<Subject, Box<Event>> {
        let refuse = |kind, why: &str| Box::new(Event::error_kind(kind, format!("{what}: {why}")));
        if self.story_active() {
            return Err(refuse(
                ErrorKind::InStory,
                "a caption belongs in the body of the document",
            ));
        }
        let doc = self.undo.current();
        let is_picture = |at: &EnginePos| {
            doc.paragraph_at_path(&at.path).is_some_and(|p| {
                p.inline_objects.iter().any(|io| {
                    io.at == at.offset && matches!(io.kind, engine::InlineKind::Image { .. })
                })
            })
        };
        let picture = match picture.map(to_engine_pos) {
            Some(at) if !is_picture(&at) => {
                return Err(refuse(ErrorKind::OutOfRange, "no picture at that place"));
            }
            Some(at) => Some(at),
            None => self.selection.as_ref().and_then(|s| {
                let (start, end) = ordered(s.anchor.clone(), s.caret.clone());
                let start = to_engine_pos(start);
                (end.path == to_bridge_pos(start.clone()).path
                    && end.offset == start.offset + "\u{FFFC}".len() as u32
                    && is_picture(&start))
                .then_some(start)
            }),
        };
        let right_to_left = |path: &EngineBlockPath| {
            self.paragraph_direction_at(&to_bridge_pos(EnginePos::new(path.clone(), 0)).path)
                == ShapingDirection::Rtl
        };
        if let Some(at) = picture {
            return Ok(Subject {
                kind: CaptionSubject::Picture,
                rtl: right_to_left(&at.path),
                beside: at.path,
            });
        }
        let Some(caret) = self
            .selection
            .as_ref()
            .map(|s| to_engine_pos(s.caret.clone()).path)
        else {
            return Err(refuse(
                ErrorKind::NoSelection,
                "no caret (set a selection first)",
            ));
        };
        let rtl = right_to_left(&caret);
        Ok(match caret.steps.as_slice() {
            [
                table @ ..,
                engine::PathStep::Cell { .. },
                engine::PathStep::Block(_),
            ] => Subject {
                kind: CaptionSubject::Table,
                beside: EngineBlockPath {
                    steps: table.to_vec(),
                },
                rtl,
            },
            _ => Subject {
                kind: CaptionSubject::Text,
                beside: caret,
                rtl,
            },
        })
    }

    /// `Command::GetCaptionContext`.
    pub(crate) fn do_get_caption_context(
        &self,
        picture: Option<BridgeLogicalPos>,
        chapter: Option<u8>,
    ) -> Event {
        let subject = match self.caption_subject("GetCaptionContext", picture) {
            Ok(s) => s,
            Err(e) => return *e,
        };
        let doc = self.undo.current();
        let labels = doc.caption_labels(&subject.beside, chapter);
        let chapter = chapter.and_then(|level| {
            let number = |above| doc.caption_chapter(&subject.beside, above, level);
            Some(bridge::ChapterNumber {
                above: number(true)?,
                below: number(false)?,
            })
        });
        let language = doc.text_language();
        let spelled = |n: u32| -> Vec<String> {
            NUMBERS
                .iter()
                .map(|f| number_format(*f).render(n, language))
                .collect()
        };
        Event::CaptionContext {
            subject: subject.kind,
            rtl: subject.rtl,
            labels: labels
                .into_iter()
                .map(|l| bridge::CaptionLabel {
                    label: l.label,
                    above: spelled(l.above),
                    below: spelled(l.below),
                })
                .collect(),
            chapter,
        }
    }

    /// `Command::InsertCaption`.
    pub(crate) fn do_insert_caption(
        &mut self,
        caption: Caption,
        picture: Option<BridgeLogicalPos>,
    ) -> Event {
        let subject = match self.caption_subject("InsertCaption", picture) {
            Ok(s) => s,
            Err(e) => return *e,
        };
        if let Some(chapter) = caption.chapter {
            let doc = self.undo.current();
            let known = (1..=9)
                .contains(&chapter.level)
                .then(|| doc.caption_chapter(&subject.beside, caption.above, chapter.level));
            if known.flatten().is_none() {
                return Event::error_kind(
                    ErrorKind::UnsupportedHere,
                    format!("InsertCaption: no Heading {} to count from", chapter.level),
                );
            }
        }
        /* A label in Arabic makes its line right-to-left, as typing it would
        (issue #731). */
        let words = format!("{} {}", caption.label, caption.text);
        let rtl = subject.rtl || first_strong_direction(&words) == Some(ShapingDirection::Rtl);
        let tracked = self
            .tracking_changes
            .then(|| (self.review_author.clone(), self.current_review_date()));
        let review = tracked
            .as_ref()
            .map(|(author, date)| engine::ReviewStamp { author, date });
        let Some((doc, caret)) =
            self.undo
                .current()
                .insert_caption(&subject.beside, &caption, rtl, review)
        else {
            return Event::error_kind(ErrorKind::InvalidArgument, "InsertCaption: no label");
        };
        let said = doc
            .paragraph_at_path(&caret.path)
            .map_or_else(String::new, |p| p.text.clone());
        self.invalidate_layout_snapshot();
        self.announce(
            AnnouncementPriority::Polite,
            format!("Caption inserted: {said}"),
        );
        self.commit_edit(doc, to_bridge_pos(caret))
    }
}

impl Engine {
    /// `Command::InsertTableOfFigures`: like a table of contents, at the
    /// caret.
    pub(crate) fn do_insert_table_of_figures(&mut self, label: String, with_number: bool) -> Event {
        let refuse =
            |kind, why: &str| Event::error_kind(kind, format!("InsertTableOfFigures: {why}"));
        if label.trim().is_empty() {
            return refuse(ErrorKind::InvalidArgument, "no label");
        }
        let Some(caret) = self
            .selection
            .as_ref()
            .map(|s| to_engine_pos(s.caret.clone()))
        else {
            return refuse(ErrorKind::NoSelection, "no caret (set a selection first)");
        };
        let sw = engine::TocSwitches::figures(engine::TocCaptions { label, with_number });
        self.insert_toc(&caret, &sw, "Table of figures inserted")
            .unwrap_or_else(|| {
                refuse(
                    ErrorKind::UnsupportedHere,
                    "place the caret in a paragraph outside tables and tables of contents",
                )
            })
    }
}

/// The engine's caption for the wire's, its label left out or not.
pub(crate) fn caption_from_wire(
    (label, without_label): (String, bool),
    text: String,
    number: CaptionNumber,
    above: bool,
    chapter: Option<bridge::CaptionChapter>,
) -> Caption {
    Caption {
        label,
        text,
        format: number_format(number),
        above,
        without_label,
        chapter: chapter.map(chapter_from_wire),
    }
}

pub(crate) fn chapter_from_wire(c: bridge::CaptionChapter) -> InChapter {
    InChapter {
        level: c.level,
        separator: match c.separator {
            bridge::ChapterSeparator::Hyphen => ChapterSeparator::Hyphen,
            bridge::ChapterSeparator::Period => ChapterSeparator::Period,
            bridge::ChapterSeparator::Colon => ChapterSeparator::Colon,
            bridge::ChapterSeparator::EmDash => ChapterSeparator::EmDash,
            bridge::ChapterSeparator::EnDash => ChapterSeparator::EnDash,
        },
    }
}

pub(crate) fn chapter_to_wire(c: InChapter) -> bridge::CaptionChapter {
    bridge::CaptionChapter {
        level: c.level,
        separator: match c.separator {
            ChapterSeparator::Hyphen => bridge::ChapterSeparator::Hyphen,
            ChapterSeparator::Period => bridge::ChapterSeparator::Period,
            ChapterSeparator::Colon => bridge::ChapterSeparator::Colon,
            ChapterSeparator::EmDash => bridge::ChapterSeparator::EmDash,
            ChapterSeparator::EnDash => bridge::ChapterSeparator::EnDash,
        },
    }
}

#[cfg(test)]
#[path = "captions_tests.rs"]
mod tests;
