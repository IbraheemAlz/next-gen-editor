//! Issue #445 — the password of the open document's file.
//!
//! A document opened with a password is saved with it again, until
//! `Command::SetDocumentPassword` names another one or none. It belongs to
//! the FILE: no undo step, gone with the document, and a snapshot says only
//! that there is one. A session brought back from storage therefore knows
//! that its file is protected and not with what; it refuses to write the
//! file until it is told, because the other way out (a file everybody can
//! read) is the one thing its owner did not ask for.

use bridge::{ErrorKind, Event, FilePasswordState, Password};
use format_docx::DocxError;

use super::Engine;

/// `Engine::file_password`.
#[derive(Default, PartialEq)]
pub(crate) enum FilePassword {
    #[default]
    None,
    Known(Password),
    /// See [`FilePasswordState::Forgotten`].
    Forgotten,
}

impl FilePassword {
    /// Of a file that opened with `password`; `needed`: it was protected.
    pub(crate) fn of_opened(password: Option<&str>, needed: bool) -> Self {
        match password {
            Some(password) if needed => Self::Known(password.into()),
            _ => Self::None,
        }
    }

    /// Of a snapshot, which never holds the password itself.
    pub(crate) fn of_snapshot(protected: bool) -> Self {
        if protected {
            Self::Forgotten
        } else {
            Self::None
        }
    }

    pub(crate) fn state(&self) -> FilePasswordState {
        match self {
            Self::None => FilePasswordState::None,
            Self::Known(_) => FilePasswordState::Set,
            Self::Forgotten => FilePasswordState::Forgotten,
        }
    }

    /// The file as it is written: `package` itself, or encrypted.
    pub(crate) fn seal(&self, package: Vec<u8>) -> Result<Vec<u8>, DocxError> {
        match self {
            Self::None => Ok(package),
            Self::Known(password) => format_docx::encrypt_package(&package, password.as_str()),
            Self::Forgotten => Err(DocxError::Encrypted),
        }
    }
}

impl Engine {
    /// The `Event::DocumentPassword` of the open document.
    pub(crate) fn password_state_event(&self) -> Event {
        Event::DocumentPassword {
            state: self.file_password.state(),
        }
    }

    /// The refusal of a save that would write a protected document without
    /// its password; asked before anything is written.
    pub(crate) fn refuse_unprotected_save(&self, origin: &str) -> Option<Event> {
        (self.file_password == FilePassword::Forgotten).then(|| {
            Event::error_kind(
                ErrorKind::EncryptedDocument,
                format!("{origin}: the file has a password that is not known here any more"),
            )
        })
    }

    pub(crate) fn do_set_document_password(
        &mut self,
        password: Option<Password>,
        withheld: bool,
    ) -> Event {
        let password = password.filter(|p| !p.as_str().is_empty());
        let next = match password {
            _ if withheld => FilePassword::Forgotten,
            Some(p) if p.as_str().encode_utf16().count() > Password::MAX_UNITS => {
                return Event::error_kind(
                    ErrorKind::OutOfRange,
                    format!(
                        "SetDocumentPassword: a password has at most {} characters",
                        Password::MAX_UNITS
                    ),
                );
            }
            Some(p) => FilePassword::Known(p),
            None => FilePassword::None,
        };
        if self.file_password != next {
            self.file_password = next;
            /* The file on the disk is another one now: unsaved changes, as
            for the Track Changes switch (issue #742). */
            self.mutation_seq += 1;
        }
        self.password_state_event()
    }
}
