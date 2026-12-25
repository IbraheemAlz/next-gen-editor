//! Phonetic guides (issue #450): `<w:ruby>` (ECMA-376 §17.3.3.25), small text
//! over a word that says how it is read, as Japanese and Chinese texts have
//! it.
//!
//! Word gives a guide a run of its own, `<w:r><w:ruby>`, which holds how the
//! two texts stand (`<w:rubyPr>`), the small text (`<w:rt>`) and the word
//! itself (`<w:rubyBase>`), both as runs. The word is the paragraph's text;
//! everything in front of its runs and behind them is a wrapper around that
//! text, like a content control's (`MarkupCapture::ruby_start`). The small
//! text is in the bytes of the opener and never in the paragraph's text;
//! whoever draws, copies or reads it out reads it from there
//! (`engine::phonetic_guide`, issue #1189).

use quick_xml::Reader;
use quick_xml::events::Event;

pub use engine::phonetic_guide::CLOSE;

/// The part of a guide the reader is in.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Open {
    /// The guide has its run for itself; the run is the wrapper's.
    Alone,
    /// The same behind `</w:ruby>`: the next `</w:r>` is the wrapper's.
    AloneEnded,
    /// It stands beside other content of its run, as no known producer writes
    /// it: its base is text of that run, `runs` of the base's own being open.
    Beside { runs: usize },
}

/// Whether the `<w:ruby>` whose start tag begins at `start` of `xml` has its
/// run for itself behind the run's properties: a base with content in it comes
/// last, and `</w:r>` follows. What stands in front is the caller's to know.
pub fn is_alone(xml: &[u8], start: usize) -> bool {
    let Some(rest) = xml.get(start..) else {
        return false;
    };
    let mut reader = Reader::from_reader(rest);
    /* `</w:r>` closes what began in front of `rest`. */
    reader.config_mut().allow_unmatched_ends = true;
    let mut buf = Vec::new();
    let mut skip = Vec::new();
    let mut depth = 0;
    let mut bases = 0;
    loop {
        match reader.read_event_into(&mut buf) {
            Ok(Event::Start(e)) if depth == 0 && e.name().as_ref() == b"w:ruby" => depth = 1,
            Ok(Event::Start(e)) if depth == 1 && bases == 0 => {
                bases += usize::from(e.name().as_ref() == b"w:rubyBase");
                let end = e.to_end().into_owned();
                if reader.read_to_end_into(end.name(), &mut skip).is_err() {
                    return false;
                }
                skip.clear();
            }
            Ok(Event::Empty(_)) if depth == 1 && bases == 0 => {}
            Ok(Event::End(_)) if depth == 1 => depth = 2,
            Ok(Event::Text(t)) if depth > 0 && t.iter().all(u8::is_ascii_whitespace) => {}
            Ok(Event::End(e)) if depth == 2 => {
                return bases == 1 && e.name().as_ref() == b"w:r";
            }
            _ => return false,
        }
        buf.clear();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_guide_is_alone_when_the_run_ends_behind_it() {
        let base = "<w:rubyBase><w:r><w:t>b</w:t></w:r></w:rubyBase>";
        let rt = "<w:rt><w:r><w:t>r</w:t></w:r></w:rt>";
        for (xml, alone) in [
            (
                format!("<w:ruby><w:rubyPr/>{rt}{base}</w:ruby></w:r>"),
                true,
            ),
            (
                format!("<w:ruby>{rt}\n {base}\n</w:ruby>\n</w:r><w:r/>"),
                true,
            ),
            (format!("<w:ruby>{base}</w:ruby></w:r>"), true),
            (format!("<w:ruby>{base}{rt}</w:ruby></w:r>"), false),
            (format!("<w:ruby>{base}{base}</w:ruby></w:r>"), false),
            (format!("<w:ruby>{rt}</w:ruby></w:r>"), false),
            (format!("<w:ruby>{rt}<w:rubyBase/></w:ruby></w:r>"), false),
            (
                format!("<w:ruby>{rt}{base}</w:ruby><w:t>x</w:t></w:r>"),
                false,
            ),
            (format!("<w:ruby>{rt}{base}</w:ruby>"), false),
            ("<w:ruby/></w:r>".to_string(), false),
            ("<w:t>x</w:t></w:r>".to_string(), false),
            (String::new(), false),
        ] {
            assert_eq!(is_alone(xml.as_bytes(), 0), alone, "{xml}");
        }
        assert!(!is_alone(b"<w:ruby>", 99));
    }
}
