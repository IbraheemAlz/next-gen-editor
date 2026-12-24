/**
 * Issue #491 - the File menu's banner text for a refused open, as a pure
 * function (no DOM, no Solid) so a unit test can pin the copy.
 *
 * These kinds are `'own'` in `ERROR_KIND_PRESENTATION` (ErrorToast.tsx): the
 * File menu's `.nge-fm__error` banner shows them, never the toast.
 */
import { tEngine, tError, type ErrorKind } from '@nge/core';
import { t } from './language';

/** `OpenDocument: word/document.xml: …` -> `word/document.xml: …`. The
 *  engine prefixes every refusal with the command name. */
export function stripCommandPrefix(message: string): string {
    return message.replace(/^[A-Za-z][A-Za-z0-9]*: /, '');
}

/** The banner text for an engine `ERROR`: typed refusals (issues #348 /
 *  #345 / #491) get a plain-language lead, everything else shows the
 *  engine's own message.
 *
 *  `DocumentUnreadable` (#491): the engine's message already names the part
 *  and the offset and carries no document bytes (`engine-wasm`
 *  `open_error::scrub_detail`), so the banner shows it after the lead. */
export function openErrorMessage(kind: ErrorKind | undefined, message: string): string {
    const lead = (text: string) => `${text} ${tError(message)}`;
    switch (kind) {
        case 'PackageTooLarge':
            return lead(t('This document is too large or too deeply nested to open safely.'));
        case 'EncryptedDocument':
            return lead(
                t(
                    'This document is encrypted with a password. Open it from the File menu to enter the password.',
                ),
            );
        case 'WrongPassword':
            return lead(t('The password does not open this document.'));
        case 'DocumentUnreadable':
            return t('This document is damaged and cannot be opened: {why}', {
                why: tEngine(stripCommandPrefix(message)),
            });
        default:
            return tError(message);
    }
}
