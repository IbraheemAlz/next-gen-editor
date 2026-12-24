/**
 * Which engine refusals are shown by the control that asked for them.
 *
 * Every `Event::Error` is shown in one place: by the `ErrorToast` when it has
 * copy for the kind, else by the File menu's banner; the shell's screen-reader
 * announcement says it too. A control that shows the refusal itself, where the
 * user is looking (the page box under the page number, the print and export
 * messages), would then say it two or three times. Those commands are listed
 * here, by wire name, and skipped by all three; the Dev HUD's last-error row
 * and telemetry still see every error.
 */
import { errorCommand, type ErrorEventLike, type ErrorKind } from '@nge/core';

const SHOWN_BY_THEIR_CONTROL: ReadonlySet<string> = new Set([
    /* Issue #850 - `GoToPageBox` says why under the box. */
    'GO_TO_PAGE',
    /* Issues #190 / #849 - a PDF belongs to whoever asked for it, and so
       does its failure: `FileMenu` reads both from the reply. */
    'EXPORT_PDF',
    /* Issue #895 - so does a save: the File menu's banner, or the box that
       asks about unsaved changes. */
    'SAVE_DOCUMENT',
    /* Issue #445 - `FilePasswordDialog` says why in the box. */
    'SET_DOCUMENT_PASSWORD',
    /* Issues #447 / #1343 - `RestrictEditing` does. */
    'STOP_PROTECTION',
    'PROTECT_DOCUMENT',
    /* Issue #866 - the dialogs of the References menu say why in the box. */
    'ADD_BOOKMARK',
    'DELETE_BOOKMARK',
    'INSERT_CAPTION',
    'INSERT_TABLE_OF_FIGURES',
    'INSERT_REFERENCE',
    /* Issue #896 - `AltTextDialog` says why under its boxes. */
    'SET_IMAGE_ALT_TEXT',
    /* Issue #454 - a font the engine cannot read: nobody asked for it by a
       command, and the bar under the ribbon names it (`missingFontNotice`). */
    'LOAD_FONT',
    /* Issue #657 - `ParagraphBordersDialog` says why in the box. */
    'SET_PARAGRAPH_BORDERS',
    /* Issue #920 - `ConvertDialog` says why under its boxes. */
    'CONVERT_TEXT_TO_TABLE',
    'CONVERT_TABLE_TO_TEXT',
    /* Issue #1024 - a click on a picture that is gone by then: the page has
       taken it away, there is nothing to say. */
    'SELECT_OBJECT',
]);

/** The keys of these do nothing in a table cell and say nothing, as in Word
 *  (measured for Ctrl+Enter, issue #1041). The Breaks menu greys its entries
 *  there and says why. */
const QUIET_IN_A_CELL: ReadonlySet<string> = new Set([
    'INSERT_PAGE_BREAK',
    'INSERT_COLUMN_BREAK',
]);

/** Whether the control that sent the refused command shows the refusal. */
export function isShownByItsControl(
    error: ErrorEventLike & { kind?: ErrorKind | undefined },
): boolean {
    const command = errorCommand(error);
    if (command === undefined) return false;
    return (
        SHOWN_BY_THEIR_CONTROL.has(command) ||
        (error.kind === 'InTableCell' && QUIET_IN_A_CELL.has(command))
    );
}
