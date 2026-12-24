/**
 * numberKeys - what the browser's number box drops without a word: it takes
 * Western digits and a point. `Dialog` and `Ribbon` hear the keys for all of
 * their boxes.
 *
 * The digits of an Arabic or Persian keyboard go in as the digits it takes.
 * "2 cm" and "1,5" go in as they are typed where the owner of the box reads
 * them (`data-nge-typed`): the box is one of text until its entry is read
 * (`showNumber`). A box of text reads all of it itself (`typedDecimal`).
 */
import { plainNumber } from './typedNumber';

const NO_NUMBER = /[^\d.eE+-]/;

export function numberKeys(e: InputEvent): void {
    const box = e.target;
    if (!(box instanceof HTMLInputElement) || box.type !== 'number') return;
    /* A box of a dialog is heard twice: the dialog hangs from the ribbon. */
    if (e.defaultPrevented || !e.cancelable || !e.data) return;
    const plain = plainNumber(e.data);
    const words = NO_NUMBER.test(plain) && box.dataset['ngeTyped'] !== undefined;
    if (plain === e.data && !words) return;
    e.preventDefault();
    if (words) takeText(box);
    /* The browser's own way in: the box keeps its undo and says `input`. */
    document.execCommand('insertText', false, plain);
}

/** Make a number box one of text, its caret where it was. */
function takeText(box: HTMLInputElement): void {
    const [before, behind] = aroundCaret(box);
    box.type = 'text';
    box.value = before + behind;
    box.setSelectionRange(before.length, before.length);
    /* To the browser the entry begins here: one that ends as it stands now
       ("2", an "m" too much, taken back) would be no change to it. In front of
       what the box itself does when it is left. */
    const read = () => {
        if (box.type === 'text') box.dispatchEvent(new Event('change', { bubbles: true }));
    };
    box.addEventListener('blur', read, { once: true, capture: true });
    box.form?.addEventListener('submit', read, { once: true, capture: true });
}

/** The text on both sides of what is marked. A number box tells neither its
 *  caret nor half a number ("-"); the selection of the page has both. */
function aroundCaret(box: HTMLInputElement): [string, string] {
    const at = document.getSelection();
    if (at) {
        const marked = at.toString().length;
        if (marked > 0) at.modify('move', 'backward', 'character');
        at.modify('extend', 'backward', 'lineboundary');
        const before = at.toString();
        at.modify('extend', 'forward', 'lineboundary');
        const behind = at.toString();
        const all = before + behind;
        if (!NO_NUMBER.test(all) && all.includes(box.value)) return [before, behind.slice(marked)];
    }
    /* A browser whose boxes have a selection of their own. */
    return [box.value, ''];
}

/** The value in a box whose entry was read: a number box again. */
export function showNumber(box: HTMLInputElement, text: string): void {
    box.type = 'number';
    box.value = text;
}
