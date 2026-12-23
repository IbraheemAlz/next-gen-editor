//! Issue #858 — the classes of characters and the space between them (Knuth,
//! *The TeXbook*, chapter 18).

/// What a character or an object is to its neighbours.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub(super) enum Class {
    #[default]
    Ord,
    Op,
    Bin,
    Rel,
    Open,
    Close,
    Punct,
    Inner,
}

/// The space between a left (row) and a right (column) class, in eighteenths
/// of an em; negative: only in text and display style. A binary operator
/// never stands where the table says 0 for it (see [`settle_binary`]).
const SPACES: [[i8; 8]; 8] = [
    [0, 3, -4, -5, 0, 0, 0, -3],
    [3, 3, 0, -5, 0, 0, 0, -3],
    [-4, -4, 0, 0, -4, 0, 0, -4],
    [-5, -5, 0, 0, -5, 0, 0, -5],
    [0, 0, 0, 0, 0, 0, 0, 0],
    [0, 3, -4, -5, 0, 0, 0, -3],
    [-3, -3, 0, -3, -3, -3, -3, -3],
    [-3, 3, -4, -5, -3, 0, -3, -3],
];

/// The space in em.
pub(super) fn space_between(left: Class, right: Class, script: bool) -> f32 {
    let space = SPACES[left as usize][right as usize];
    if script && space < 0 {
        return 0.0;
    }
    f32::from(space.unsigned_abs()) / 18.0
}

/// A `+` with nothing on one side of it is a sign, not an operator.
pub(super) fn settle_binary(classes: &mut [(Class, Class)]) {
    use Class::*;
    for i in 0..classes.len() {
        if classes[i].0 != Bin {
            continue;
        }
        let before = i.checked_sub(1).map(|p| classes[p].1);
        let after = classes.get(i + 1).map(|c| c.0);
        if matches!(before, None | Some(Bin | Op | Rel | Open | Punct))
            || matches!(after, None | Some(Rel | Close | Punct))
        {
            classes[i] = (Ord, Ord);
        }
    }
}

pub(super) fn class_of(c: char) -> Class {
    use Class::*;
    match c {
        '(' | '[' | '{' | '⌈' | '⌊' | '⟨' | '⟦' | '⟪' | '⟮' | '⟬' | '〈' => Open,
        ')' | ']' | '}' | '⌉' | '⌋' | '⟩' | '⟧' | '⟫' | '⟯' | '⟭' | '〉' | '!' | '?' => {
            Close
        }
        ',' | ';' | '،' | '؛' => Punct,
        '…' | '⋯' | '⋮' | '⋰' | '⋱' => Inner,
        '+' | '−' | '±' | '∓' | '×' | '÷' | '·' | '•' | '∗' | '†' | '‡' => Bin,
        '=' | '<' | '>' | ':' => Rel,
        /* Letters and constants among the operators. */
        '∀'..='∇' | '∎' | '∞' | '∟'..='∢' | '⊤' | '⊿' => Ord,
        '∏'..='∑' | '∫'..='∳' | '⋀'..='⋃' | '⨀'..='⨜' => Op,
        '∓'..='∙'
        | '∧'..='∪'
        | '∸'
        | '≀'
        | '⊌'..='⊎'
        | '⊓'..='⊡'
        | '⊹'..='⊽'
        | '⋄'..='⋇'
        | '⋉'..='⋌'
        | '⋎'
        | '⋏'
        | '⋒'
        | '⋓'
        | '⨝'..='⩥' => Bin,
        '←'..='⇿' | '∈'..='∍' | '∝' | '∣'..='∦' | '∴'..='⋿' | '⟰'..='⟿' | '⤀'..='⥿' => {
            Rel
        }
        '⩦'..='⫿' => Rel,
        _ => Ord,
    }
}

/// Operators whose limits stand beside them in a display formula too.
pub(super) fn is_integral(c: char) -> bool {
    matches!(c, '∫'..='∳' | '⨋'..='⨜')
}

/// The character a formula draws for a typed one.
pub(super) fn drawn(c: char) -> char {
    match c {
        '-' => '−',
        '*' => '∗',
        '\'' => '′',
        c => c,
    }
}

/// The width of a space, in em; `None` for a character that is none (or an
/// ordinary space: as wide as the font's).
pub(super) fn space_width(c: char) -> Option<f32> {
    Some(match c {
        '\u{2002}' => 0.5,
        '\u{2003}' => 1.0,
        '\u{2004}' => 1.0 / 3.0,
        '\u{2005}' => 0.25,
        '\u{2006}' | '\u{2009}' => 1.0 / 6.0,
        '\u{200A}' => 1.0 / 18.0,
        '\u{205F}' => 4.0 / 18.0,
        _ => return None,
    })
}

/// The combining form of an accent a file may write as a letter of its own.
pub(super) fn combining(mark: char) -> char {
    match mark {
        '^' | 'ˆ' => '\u{302}',
        '~' | '˜' => '\u{303}',
        '¯' | 'ˉ' => '\u{305}',
        '˙' => '\u{307}',
        '¨' => '\u{308}',
        '´' => '\u{301}',
        '`' => '\u{300}',
        '˘' => '\u{306}',
        'ˇ' => '\u{30C}',
        '→' => '\u{20D7}',
        '←' => '\u{20D6}',
        '↔' => '\u{20E1}',
        c => c,
    }
}
