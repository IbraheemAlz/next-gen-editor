//! What a character of a formula is to its neighbours: the classes of Knuth,
//! *The TeXbook*, chapter 17. The page sets the space between two of them
//! (`layout::math::atoms`), and the editor takes a typed space away where the
//! page sets one (`math_build`).

/// What a character or an object is to its neighbours.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum MathClass {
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

pub fn class_of(c: char) -> MathClass {
    use MathClass::*;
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

/// The character a formula draws for a typed one.
pub fn drawn(c: char) -> char {
    match c {
        '-' => '−',
        '*' => '∗',
        '\'' => '′',
        c => c,
    }
}
