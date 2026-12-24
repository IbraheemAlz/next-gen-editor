//! Issue #445 — the password of the open document's file.

use serde::{Deserialize, Serialize};
use tsify_next::Tsify;

/// A password on its way to the engine: a string on the wire, and a type of
/// its own so that no `{:?}` of a command (a log, an error text, the output of
/// a test) can show it.
#[derive(Serialize, Deserialize, Tsify, Clone, PartialEq, Eq)]
#[cfg_attr(feature = "arbitrary", derive(arbitrary::Arbitrary))]
#[serde(transparent)]
pub struct Password(String);

impl Password {
    /// The most characters (UTF-16 units) a password has ([MS-OFFCRYPTO]
    /// 2.3.5.2).
    pub const MAX_UNITS: usize = 255;

    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl From<&str> for Password {
    fn from(text: &str) -> Self {
        Password(text.to_owned())
    }
}

impl std::fmt::Debug for Password {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Password(…)")
    }
}

/// What the engine knows of that password ([`crate::Event::DocumentPassword`]).
#[derive(Serialize, Deserialize, Tsify, Clone, Copy, Debug, Default, PartialEq, Eq)]
#[tsify(into_wasm_abi)]
pub enum FilePasswordState {
    /// The file has none: everybody can read it.
    #[default]
    None,
    /// The file has one, and the next save writes it with it again.
    Set,
    /// The file has one that is not known any more: a crash or a page loaded
    /// anew brought the document back without it, because it is stored
    /// nowhere. A save is refused (`ErrorKind::EncryptedDocument`) until
    /// `SetDocumentPassword` says it.
    Forgotten,
}

/// Issue #447 — what a file and the journal hold of the password of a
/// protected document ([`crate::Command::ProtectDocument`]): a hash of
/// SHA-512, made as Word makes it.
#[derive(Serialize, Deserialize, Tsify, Clone, Debug, PartialEq, Eq)]
#[cfg_attr(feature = "arbitrary", derive(arbitrary::Arbitrary))]
pub struct ProtectionSeal {
    #[serde(with = "serde_bytes")]
    #[tsify(type = "Uint8Array")]
    pub hash: Vec<u8>,
    #[serde(with = "serde_bytes")]
    #[tsify(type = "Uint8Array")]
    pub salt: Vec<u8>,
    pub rounds: u32,
}

#[cfg(test)]
mod tests {
    use crate::Command;

    #[test]
    fn no_debug_text_of_a_command_shows_a_password() {
        for wire in [
            serde_json::json!({ "type": "SET_DOCUMENT_PASSWORD", "password": "open sesame" }),
            serde_json::json!({ "type": "STOP_PROTECTION", "password": "open sesame" }),
            serde_json::json!({
                "type": "PROTECT_DOCUMENT", "mode": "forms", "password": "open sesame",
            }),
            serde_json::json!({
                "type": "OPEN_DOCUMENT", "bytes": [1], "format": "docx", "password": "open sesame",
            }),
        ] {
            let cmd: Command = serde_json::from_value(wire.clone()).expect("decodes");
            let shown = format!("{cmd:?} {cmd:#?}");
            assert!(!shown.contains("sesame"), "{shown}");
            let back = serde_json::to_value(&cmd).expect("encodes");
            assert_eq!(
                back["password"], wire["password"],
                "a plain string on the wire"
            );
        }
    }

    /// What stands in the journal says that there is a password, and not which.
    #[test]
    fn a_withheld_password_and_a_removed_one_are_two_commands() {
        let decode = |wire| serde_json::from_value::<Command>(wire).expect("decodes");
        let withheld = decode(serde_json::json!({
            "type": "SET_DOCUMENT_PASSWORD", "withheld": true,
        }));
        assert!(matches!(
            withheld,
            Command::SetDocumentPassword {
                password: None,
                withheld: true
            }
        ));
        let removed = decode(serde_json::json!({ "type": "SET_DOCUMENT_PASSWORD" }));
        assert!(matches!(
            removed,
            Command::SetDocumentPassword {
                password: None,
                withheld: false
            }
        ));
    }
}
