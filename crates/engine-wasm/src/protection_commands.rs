//! Issues #447 / #1343 — a document gets a protection, and loses it again.
//!
//! The protection belongs to the FILE, like its password
//! ([`crate::file_password`]): neither command is an undo step, and every
//! state of the history has the protection or none has it. A protection also
//! ends the history that was there, or Undo would change a document that takes
//! no changes.
//!
//! The password goes no further than this module. An error does not repeat
//! it, and the journal keeps what became of it
//! ([`Engine::protection_journal_entry`]): that it was right, which only a
//! replay is believed (a command that says so itself would open every
//! document), or the hash that is in the file as well.

use bridge::{Command, ErrorKind, Event, Password, ProtectionMode, ProtectionSeal};
use engine::{DocumentProtection, ProtectionEdit};
use format_docx::Uncheckable;

use super::{AnnouncementPriority, Engine};

/// The bytes of a SHA-512 hash, and the most of a salt.
const HASH: usize = 64;

fn edit_of(mode: ProtectionMode) -> ProtectionEdit {
    match mode {
        ProtectionMode::ReadOnly => ProtectionEdit::ReadOnly,
        ProtectionMode::Comments => ProtectionEdit::Comments,
        ProtectionMode::TrackedChanges => ProtectionEdit::TrackedChanges,
        ProtectionMode::Forms => ProtectionEdit::Forms,
    }
}

/// Why `password` does not end `protection`.
fn refused(protection: &DocumentProtection, password: Option<&Password>) -> Option<Event> {
    let typed = password.map_or("", Password::as_str);
    let (kind, why) = match format_docx::opens_protection(protection, typed) {
        Ok(true) => return None,
        Ok(false) if typed.is_empty() => {
            (ErrorKind::WrongPassword, "the protection has a password")
        }
        Ok(false) => (ErrorKind::WrongPassword, "the password is incorrect"),
        Err(Uncheckable::Method) => (
            ErrorKind::UnsupportedHere,
            "the password of this document is stored in a way that cannot be checked here",
        ),
        Err(Uncheckable::Rounds) => (
            ErrorKind::UnsupportedHere,
            "checking the password of this document would take too long",
        ),
    };
    Some(Event::error_kind(kind, format!("StopProtection: {why}")))
}

/// The protection a journal says there was; none that nobody could end.
fn sealed(edit: ProtectionEdit, seal: &ProtectionSeal) -> Option<DocumentProtection> {
    let fits = seal.hash.len() == HASH
        && seal.salt.len() <= HASH
        && seal.rounds <= format_docx::MAX_PROTECTION_ROUNDS;
    fits.then(|| DocumentProtection {
        edit: Some(edit),
        enforcement: true,
        hash: Some(engine::base64::encode(&seal.hash)),
        salt: Some(engine::base64::encode(&seal.salt)),
        spin_count: Some(seal.rounds),
        algorithm: Some("SHA-512".into()),
    })
}

impl Engine {
    pub(crate) fn do_stop_protection(&mut self, password: Option<Password>, proven: bool) -> Event {
        let protection = self.undo.stored().settings.protection.as_ref();
        let Some(protection) = protection.filter(|p| p.enforced_mode().is_some()) else {
            return self.selection_changed();
        };
        let known = proven && self.replaying;
        if protection.has_password()
            && !known
            && let Some(refused) = refused(protection, password.as_ref())
        {
            return refused;
        }
        self.undo
            .change_every_step(|doc| doc.settings.protection = None);
        self.announce(
            AnnouncementPriority::Polite,
            "This document is not protected any more.",
        );
        self.selection_changed()
    }

    /// The gate refuses it while the document is protected.
    pub(crate) fn do_protect_document(
        &mut self,
        mode: ProtectionMode,
        password: Option<Password>,
        seal: Option<ProtectionSeal>,
        withheld: bool,
    ) -> Event {
        let refuse = |kind, why: &str| Event::error_kind(kind, format!("ProtectDocument: {why}"));
        let typed = password.as_ref().map(Password::as_str);
        if withheld && seal.is_none() {
            return refuse(
                ErrorKind::InvalidArgument,
                "the password is not known any more",
            );
        }
        if typed.is_some_and(|p| p.encode_utf16().count() > Password::MAX_UNITS) {
            let why = format!("a password has at most {} characters", Password::MAX_UNITS);
            return refuse(ErrorKind::OutOfRange, &why);
        }
        let edit = edit_of(mode);
        let protection = match &seal {
            Some(seal) => sealed(edit, seal),
            None => format_docx::new_protection(edit, typed).ok(),
        };
        let Some(protection) = protection else {
            return match seal {
                Some(_) => refuse(ErrorKind::InvalidArgument, "that is no hash of a password"),
                None => refuse(
                    ErrorKind::UnsupportedHere,
                    "this browser gives no random numbers, and without them there is no password",
                ),
            };
        };
        self.undo.forget_history();
        self.undo
            .change_every_step(|doc| doc.settings.protection = Some(protection.clone()));
        /* As when such a document is opened. */
        self.tracking_changes |= mode == ProtectionMode::TrackedChanges;
        self.announce(
            AnnouncementPriority::Polite,
            "This document is protected now.",
        );
        self.selection_changed()
    }

    /// What the journal keeps of the two commands (`ok`: the engine took it).
    pub(crate) fn protection_journal_entry(&self, cmd: &Command, ok: bool) -> Option<Command> {
        match cmd {
            Command::StopProtection { .. } => Some(Command::StopProtection {
                password: None,
                proven: ok,
            }),
            Command::ProtectDocument { mode, password, .. } => {
                let stored = self.undo.stored().settings.protection.as_ref();
                let seal = stored.filter(|p| ok && p.has_password()).and_then(|p| {
                    let bytes = |text: &Option<String>| engine::base64::decode(text.as_deref()?);
                    Some(ProtectionSeal {
                        hash: bytes(&p.hash)?,
                        salt: bytes(&p.salt)?,
                        rounds: p.spin_count?,
                    })
                });
                let named = password.as_ref().is_some_and(|p| !p.as_str().is_empty());
                Some(Command::ProtectDocument {
                    mode: *mode,
                    password: None,
                    withheld: !ok || (named && seal.is_none()),
                    seal,
                })
            }
            _ => None,
        }
    }
}
