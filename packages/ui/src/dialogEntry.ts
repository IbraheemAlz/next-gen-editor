/**
 * dialogEntry — whether a press in a dialog's body chooses something (issue
 * #1164): a swatch, an edge of the borders, a new row. Those are buttons, which
 * send no `input` event. A tab shows another part of the dialog, and a button
 * that opens a list or a box has chosen nothing yet.
 */
const CHOICE = 'button, [role="option"], [role="radio"]';
const ONLY_SHOWS = '[role="tab"], [aria-haspopup], [aria-expanded]';

/** As much of an element as is asked. */
export interface Pressed {
    closest(selector: string): unknown;
}

export const choosesSomething = (pressed: Pressed): boolean =>
    pressed.closest(CHOICE) !== null && pressed.closest(ONLY_SHOWS) === null;
