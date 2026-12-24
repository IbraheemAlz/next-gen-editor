//! Issue #893 — the address a person has just finished typing.
//!
//! Word makes a typed web or mail address a link when a space, Enter or a sign
//! that cannot go on with it follows. What counts as one is decided here, on
//! the text in front of the caret alone, so that a replay of the event log
//! makes the same links; [`openable_url`] has the last word.
//!
//! An address stands on its own: only opening brackets and quotation marks may
//! be in front of it (in a list of mail addresses also the comma), and what
//! RFC 3986 allows in no address ends the search. So `href="https://…"`,
//! `[text](https://…)`, `https://host/{id}` and `git@host:path` stay text. The
//! full stop, comma or bracket of the sentence around it is no part of it.

use crate::links::{LinkScope, openable_url};
use crate::{DocumentTree, LogicalPos, Paragraph, RevisionKind};

/// The longest address looked for (Internet Explorer's old limit, Word's too).
const MAX_ADDRESS: usize = 2_083;

/// The schemes an address is recognised by. `tel:` is no typed address in Word.
const WEB: [&str; 3] = ["https://", "http://", "ftp://"];

/// What stands between two mail addresses.
const LISTS: [char; 4] = [',', ';', '،', '؛'];

/// An address in the text of a paragraph.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TypedAddress {
    pub lo: u32,
    pub hi: u32,
    /// What it links to: `www.` and mail addresses get their scheme.
    pub url: String,
}

/// Whether typing `c` behind `address` ends it at once. White space always
/// does; most signs may still go on with it, and then the next space decides.
fn ends(c: char, address: &str) -> bool {
    let mail = !address.contains("://") && address.contains('@');
    match c {
        ')' => address.matches('(').count() == address.matches(')').count(),
        '"' | '”' | '»' | '>' | '،' | '؛' | '؟' => true,
        ',' | ';' | '!' | '?' => mail,
        _ => c.is_whitespace(),
    }
}

/// What may stand between the start of a word and the address in it.
fn opens(c: char) -> bool {
    matches!(
        c,
        '(' | '[' | '<' | '"' | '\'' | '“' | '”' | '‘' | '„' | '«' | '»'
    )
}

/// The signs of the sentence behind an address.
fn closes(c: char) -> bool {
    let quote = matches!(c, '"' | '\'' | '”' | '’' | '“' | '»' | '«');
    quote
        || matches!(
            c,
            '.' | ',' | ';' | ':' | '!' | '?' | '…' | ')' | ']' | '>' | '،' | '؛' | '؟' | '。'
        )
}

/// `text` without the signs of the sentence behind it. A bracket the address
/// opened itself is its own (`…/wiki/Rust_(language)`).
fn trimmed(mut text: &str) -> &str {
    while let Some(c) = text.chars().next_back().filter(|c| closes(*c)) {
        if c == ')' && text.matches('(').count() >= text.matches(')').count() {
            break;
        }
        text = &text[..text.len() - c.len_utf8()];
    }
    text
}

/// A character RFC 3986 has in no address, or one nobody sees.
fn foreign(c: char) -> bool {
    let unseen = matches!(c, '\u{061C}' | '\u{200B}'..='\u{200F}' | '\u{202A}'..='\u{202E}' | '\u{2060}'..='\u{206F}' | '\u{FEFF}');
    unseen || c.is_control() || matches!(c, '<' | '>' | '"' | '`' | '\\' | '{' | '}' | '|' | '^')
}

/// Whether `host` is the name of a computer; `public`: one with a domain, as an
/// address without a scheme needs.
fn is_host(host: &str, public: bool) -> bool {
    let labels: Vec<&str> = host.split('.').collect();
    let named = |l: &&str| {
        !l.is_empty()
            && !l.starts_with('-')
            && !l.ends_with('-')
            && l.chars()
                .all(|c| c.is_alphanumeric() || c == '-' || c == '_')
    };
    let top = labels.last().is_some_and(|l| {
        l.starts_with("xn--") || l.len() >= 2 && l.chars().all(|c| c.is_ascii_alphabetic())
    });
    labels.iter().all(|l| named(&l)) && (!public || labels.len() >= 2 && top)
}

fn is_mail(text: &str) -> bool {
    let Some((name, host)) = text.split_once('@') else {
        return false;
    };
    let named = |l: &str| {
        !l.is_empty()
            && l.chars()
                .all(|c| c.is_ascii_alphanumeric() || matches!(c, '_' | '+' | '-' | '\''))
    };
    name.split('.').all(named) && is_host(host, true)
}

fn without_prefix<'a>(text: &'a str, prefix: &str) -> Option<&'a str> {
    let head = text.get(..prefix.len())?;
    head.eq_ignore_ascii_case(prefix)
        .then(|| &text[prefix.len()..])
}

/// What `text` links to when all of it is an address.
fn target(text: &str) -> Option<String> {
    if text.chars().any(foreign) {
        return None;
    }
    let host = |rest: &str| -> Option<(String, bool)> {
        let name = rest.split(['/', '?', '#']).next()?;
        let (name, port) = match name.split_once(':') {
            Some((name, port)) => (name, port),
            None => (name, "0"),
        };
        let port = !port.is_empty() && port.bytes().all(|b| b.is_ascii_digit());
        Some((name.to_owned(), port))
    };
    let url = if let Some(rest) = WEB.iter().find_map(|s| without_prefix(text, s)) {
        let (name, port) = host(rest)?;
        (port && is_host(&name, false)).then(|| text.to_owned())
    } else if let Some(rest) = without_prefix(text, "www.") {
        let (name, port) = host(rest)?;
        (port && is_host(&name, true)).then(|| format!("https://{text}"))
    } else if let Some(rest) = without_prefix(text, "mailto:") {
        is_mail(rest).then(|| text.to_owned())
    } else {
        is_mail(text).then(|| format!("mailto:{text}"))
    }?;
    openable_url(&url).map(str::to_owned)
}

impl Paragraph {
    /// The address the character `typed` ends when it is put in at byte `at`.
    fn address_ended(&self, at: u32, typed: char) -> Option<TypedAddress> {
        if typed.is_alphanumeric() {
            return None;
        }
        let before = self.text.get(..at as usize)?;
        let word = before
            .char_indices()
            .rev()
            .take_while(|(_, c)| !c.is_whitespace() && !c.is_control() && *c != '\u{FFFC}')
            .take(MAX_ADDRESS + 1)
            .last()
            .map(|(i, _)| &before[i..])
            .filter(|w| w.len() <= MAX_ADDRESS)?;
        let web = word.contains("://") || word.contains("www.") || word.contains("WWW.");
        /* Mail addresses come in lists. */
        let part = match word.trim_end_matches(LISTS).rfind(LISTS) {
            Some(i) if !web => word[i..].trim_start_matches(LISTS),
            _ => word,
        };
        let part = part.trim_start_matches(opens);
        let address = trimmed(part);
        if !ends(typed, address) {
            return None;
        }
        let url = target(address)?;
        let lo = at - part.len() as u32;
        Some(TypedAddress {
            lo,
            hi: lo + address.len() as u32,
            url,
        })
    }
}

impl DocumentTree {
    /// The address `typed` ends at `at`, and the text it is. `None` where a link
    /// would do harm: inside a link, a field or a content control, over hidden
    /// or deleted text, and in review mode (`reviewer`) over text that is not
    /// this reviewer's own insertion.
    pub fn address_ended_at(
        &self,
        at: &LogicalPos,
        typed: char,
        reviewer: Option<&str>,
    ) -> Option<(LinkScope, TypedAddress)> {
        let p = self.paragraph_at_path(&at.path)?;
        let found = p.address_ended(at.offset, typed)?;
        let (lo, hi) = (found.lo, found.hi);
        let in_field = p.fields.iter().any(|f| f.start < hi && lo < f.end);
        let in_link = p.links().iter().any(|l| l.start < hi && lo < l.end);
        let own = |name: &str| {
            p.revisions.iter().any(|r| {
                r.kind == RevisionKind::Insert && r.author == name && r.start <= lo && hi <= r.end
            })
        };
        if in_field
            || in_link
            || p.live_ranges(lo, hi) != [(lo, hi)]
            || self.hides_some_of(&at.path, p, lo, hi)
            || reviewer.is_some_and(|name| !own(name))
        {
            return None;
        }
        let ends = [lo, hi].map(|offset| LogicalPos::new(at.path.clone(), offset));
        if !self.content_controls_at(&ends[0], &ends[1]).is_empty() {
            return None;
        }
        let path = at.path.clone();
        Some((LinkScope::Text { path, lo, hi }, found))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::BlockPath;

    /// What becomes of `text` when a space follows it.
    fn linked(text: &str) -> Option<(String, String)> {
        ended(text, ' ')
    }

    fn ended(text: &str, typed: char) -> Option<(String, String)> {
        let p = Paragraph {
            text: text.into(),
            ..Default::default()
        };
        let a = p.address_ended(text.len() as u32, typed)?;
        Some((text[a.lo as usize..a.hi as usize].to_owned(), a.url))
    }

    fn same(text: &str) -> Option<(String, String)> {
        Some((text.to_owned(), text.to_owned()))
    }

    #[test]
    fn a_web_or_mail_address_is_one() {
        for text in [
            "https://example.com",
            "HTTP://Example.com/a?b=c&d=e#f",
            "ftp://files.example.com/pub",
            "http://localhost:3000/",
            "https://ar.wikipedia.org/wiki/مصر",
            "https://en.wikipedia.org/wiki/Rust_(programming_language)",
            "https://example.com/a,b;c",
            "mailto:me@example.com",
        ] {
            assert_eq!(linked(text), same(text), "{text}");
        }
        let with = |text: &str, scheme: &str| Some((text.to_owned(), format!("{scheme}{text}")));
        assert_eq!(
            linked("www.example.com/a"),
            with("www.example.com/a", "https://")
        );
        let mail = "first.last+tag@mail.example.com";
        assert_eq!(linked(mail), with(mail, "mailto:"));
    }

    #[test]
    fn the_sentence_around_it_is_no_part_of_it() {
        let site = same("https://example.com");
        for text in [
            "see https://example.com.",
            "(https://example.com)",
            "“https://example.com”,",
            "<https://example.com>",
            "انظر https://example.com؟",
            "https://example.com...",
        ] {
            assert_eq!(linked(text), site, "{text}");
        }
        let two = linked("a@example.com,b@example.com;").expect("the second");
        assert_eq!(two.0, "b@example.com");
    }

    #[test]
    fn a_sign_ends_it_only_when_it_cannot_go_on() {
        let site = "https://example.com";
        for sign in [' ', '\t', '\u{2028}', '"', '»', '>', '؟', '،'] {
            assert_eq!(ended(site, sign), same(site), "{sign:?}");
        }
        for sign in ['.', ',', '/', '?', '!', 'a', '-'] {
            assert_eq!(ended(site, sign), None, "{sign:?}");
        }
        assert_eq!(ended("(https://example.com", ')'), same(site));
        assert_eq!(ended("https://example.com/a_(b", ')'), None);
        assert!(ended("me@example.com", ',').is_some());
        assert!(ended("me@example.com", '.').is_none());
    }

    #[test]
    fn text_that_only_looks_like_one_stays_text() {
        let long = format!("https://example.com/{}", "a".repeat(MAX_ADDRESS));
        for text in [
            "",
            "https://",
            "https://.com",
            "example.com",
            "www.example",
            "www.",
            "me@example",
            "me@10.2.0",
            "@me",
            "a@b@c.de",
            "git@example.com:org/repo.git",
            "href=\"https://example.com\"",
            "[text](https://example.com)",
            "`https://example.com`",
            "https://example.com/{id}",
            "https://user:secret@example.com/",
            "https://example.com/\u{202E}moc",
            "javascript:alert(1)",
            "javascript://example.com/%0aalert(1)",
            "file:///etc/passwd",
            "data:text/html,x",
            "std::io",
            long.as_str(),
        ] {
            assert_eq!(linked(text), None, "{text}");
        }
    }

    #[test]
    fn never_in_a_field_a_link_or_someone_elses_text() {
        let text = "https://example.com";
        let len = text.len() as u32;
        let at = LogicalPos::new(BlockPath::top(0), len);
        let doc = |p: Paragraph| DocumentTree::from_blocks(vec![crate::Block::Paragraph(p)]);
        let plain = Paragraph {
            text: text.into(),
            ..Default::default()
        };
        let found = |p: Paragraph, by| doc(p).address_ended_at(&at, ' ', by).is_some();
        assert!(found(plain.clone(), None));
        let field = crate::Field {
            end: len,
            instruction: "QUOTE x".into(),
            start: 0,
            span: None,
            source: None,
        };
        let in_field = Paragraph {
            fields: vec![field],
            ..plain.clone()
        };
        assert!(!found(in_field, None));
        assert!(
            !found(plain.clone(), Some("Reviewer")),
            "accepted text in review mode"
        );
        let typed = doc(Paragraph::default()).tracked_insert_text(
            LogicalPos::new(BlockPath::top(0), 0),
            text,
            "Reviewer".into(),
            "2026-12-24T00:00:00Z".into(),
        );
        assert!(typed.address_ended_at(&at, ' ', Some("Reviewer")).is_some());
        assert!(
            typed
                .address_ended_at(&at, ' ', Some("Someone else"))
                .is_none()
        );
        let hidden = plain.set_style(
            8,
            12,
            crate::SpanStyle {
                vanish: Some(true),
                ..Default::default()
            },
        );
        assert!(!found(hidden, None));
    }
}
