//! Issue #1479 — the weights of a variable font that have a name of their own.
//!
//! Written with the static files of Cairo, a document says "Cairo SemiBold" or
//! "Cairo Light": Windows and Word list every weight beside plain and bold as a
//! family. In the variable file such a weight is a place on the axes that `fvar`
//! names. Each is a face here as the styles are ([`crate::instance`]), upright
//! and italic, and draws the text that names it and nothing else: it is no
//! script's default, and no letter another font lacks comes from it.
//!
//! Bold on top of one is what every face without a bold has (issue #707): a
//! light or a medium one is thickened, one from 600 on is bold as it is. What
//! Word does there is not measured.

use crate::composite::word;
use crate::fonts::{LoadedFont, listed_family};
use crate::instance::{BOLD_FROM, ITALIC, SLANT, WEIGHT, long};
use crate::substitution::family_key;
use rustybuzz::ttf_parser::Tag;

/// The most named places of a font that are looked at, and the most weights that
/// become faces: a table can name 65 535, a family has nine weights and few have
/// a tenth. Fonts of many axes name some hundred places.
const MAX_PLACES: usize = 1024;
const MAX_WEIGHTS: usize = 12;
/// A longer name is none: Windows cuts the name of a family at 31 characters.
const MAX_NAME_CHARS: usize = 64;

/// A weight and what `fvar` calls it: "SemiBold".
struct NamedWeight {
    name: String,
    weight: f32,
}

impl LoadedFont {
    /// Whether the face was made for the name of one weight.
    pub(crate) fn is_named_weight(&self) -> bool {
        self.place.named.is_some() && self.place.style_of.is_some()
    }

    /// The weights its axis names, as faces for the stack, each upright and
    /// italic where an axis leads there: `cairo:600` and `cairo:600:italic`
    /// answer to "Cairo SemiBold". None for a font without such an axis.
    pub fn named_weights(&self) -> Vec<LoadedFont> {
        let mut faces = Vec::new();
        for NamedWeight { name, weight } in self.weights() {
            for italic in [false, true] {
                let face = self.styled_at(Some(weight), weight >= BOLD_FROM, italic);
                let Some(mut face) = face else { continue };
                let called = |family: &String| format!("{family} {name}");
                face.family_name = self.family_name.as_ref().map(called);
                face.family_names = self.family_names.iter().map(called).collect();
                face.place.style_of = Some(self.id.clone());
                let slant = if italic { ":italic" } else { "" };
                face.id = format!("{}:{weight}{slant}", self.id);
                faces.push(face);
            }
        }
        faces
    }

    /// The weight one of `names` says of this font.
    pub(crate) fn weight_called(&self, names: &[String]) -> Option<f32> {
        let names: Vec<String> = names.iter().map(|name| family_key(name)).collect();
        let called = |family: &String, named: &NamedWeight| {
            names.contains(&family_key(&format!("{family} {}", named.name)))
        };
        let mut weights = self.weights().into_iter();
        let found = weights.find(|named| self.family_names.iter().any(|f| called(f, named)));
        found.map(|named| named.weight)
    }

    /// The weights `fvar` names at places that differ from the font's own in
    /// nothing else, each once.
    fn weights(&self) -> Vec<NamedWeight> {
        let face = self.face_rustybuzz();
        let axes = face.variation_axes();
        let mut found: Vec<NamedWeight> = Vec::new();
        let table = face.raw_face().table(Tag::from_bytes(b"fvar"));
        let Some(table) = table.filter(|_| self.varies) else {
            return found;
        };
        let head = |at| word(table, at).map_or(0, usize::from);
        let (places, size) = (head(4) + usize::from(axes.len()) * head(10), head(14));
        for i in 0..head(12).min(MAX_PLACES) {
            let at = places + i * size;
            let mut weight = None;
            let plain = axes.into_iter().enumerate().all(|(k, axis)| {
                let Some(units) = long(table, at + 4 + 4 * k) else {
                    return false;
                };
                let value = units as u32 as i32 as f32 / 65_536.0;
                match axis.tag {
                    WEIGHT => {
                        weight = Some(value.round());
                        (axis.min_value..=axis.max_value).contains(&value)
                    }
                    ITALIC | SLANT => value == 0.0 || value == axis.def_value,
                    _ => value == axis.def_value,
                }
            });
            let Some(weight) = weight.filter(|_| plain) else {
                continue;
            };
            if found.iter().any(|named| named.weight == weight) {
                continue;
            }
            let Some(name) = word(table, at).and_then(|id| listed_family(face, id)) else {
                continue;
            };
            /* The file of a family's italic calls them "Light Italic". */
            let name = ["Italic", "Oblique"]
                .iter()
                .find_map(|slant| name.strip_suffix(slant))
                .unwrap_or(&name)
                .trim_end();
            if name.is_empty() || name.chars().count() > MAX_NAME_CHARS {
                continue;
            }
            let name = name.to_string();
            found.push(NamedWeight { name, weight });
            if found.len() == MAX_WEIGHTS {
                break;
            }
        }
        found
    }
}

#[cfg(test)]
#[path = "named_weight_tests.rs"]
mod tests;
