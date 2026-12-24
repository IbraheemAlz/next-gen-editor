/**
 * numberKeys - an Arabic or Persian keyboard in a number box. The browser's
 * box takes Western digits only and drops every other key without a word, so
 * they go in as the digits it takes. `Dialog` and `Ribbon` hear it for all of
 * their boxes; a box of text reads such digits itself (`typedDecimal`).
 */
import { plainNumber } from './typedNumber';

export function numberKeys(e: InputEvent): void {
    const box = e.target;
    if (!(box instanceof HTMLInputElement) || box.type !== 'number') return;
    /* A box of a dialog is heard twice: the dialog hangs from the ribbon. */
    if (e.defaultPrevented || !e.cancelable || !e.data) return;
    const plain = plainNumber(e.data);
    if (plain === e.data) return;
    e.preventDefault();
    /* The browser's own way in: the box keeps its undo and says `input`. */
    document.execCommand('insertText', false, plain);
}
