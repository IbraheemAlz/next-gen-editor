/**
 * Which engine refusals are shown by the control that asked for them.
 *
 * Every `Event::Error` reaches the File menu's banner, the `ErrorToast` when
 * it has copy, and the shell's screen-reader announcement. A control that
 * shows the refusal itself, where the user is looking (the page box under the
 * page number, the print and export messages), would then say it two or three
 * times. Those commands are listed here, by wire name, and skipped by all
 * three; the Dev HUD's last-error row and telemetry still see every error.
 */
import { errorCommand, type ErrorEventLike } from '@nge/core';

const SHOWN_BY_THEIR_CONTROL: ReadonlySet<string> = new Set([
    /* Issue #850 - `GoToPageBox` says why under the box. */
    'GO_TO_PAGE',
    /* Issues #190 / #849 - a PDF belongs to whoever asked for it, and so
       does its failure: `FileMenu` reads both from the reply. */
    'EXPORT_PDF',
    /* Issue #866 - the dialogs of the References menu say why in the box. */
    'ADD_BOOKMARK',
    'DELETE_BOOKMARK',
    'INSERT_CAPTION',
    'INSERT_TABLE_OF_FIGURES',
    'INSERT_REFERENCE',
    /* Issue #896 - `AltTextDialog` says why under its boxes. */
    'SET_IMAGE_ALT_TEXT',
]);

/** Whether the control that sent the refused command shows the refusal. */
export function isShownByItsControl(error: ErrorEventLike): boolean {
    const command = errorCommand(error);
    return command !== undefined && SHOWN_BY_THEIR_CONTROL.has(command);
}
