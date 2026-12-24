/**
 * cardFocus — somebody works through the cards beside the page with the
 * keyboard.
 */
import { focusEditorInput } from './focus';

/** Which of `count` cards a key goes to from card `at` (-1: from the head of
 *  the column). `undefined`: the key is none of the cards'. */
export function cardAt(key: string, at: number, count: number): number | undefined {
    if (count === 0) return undefined;
    if (key === 'Home') return 0;
    if (key === 'End') return count - 1;
    if (key === 'ArrowDown') return Math.min(at + 1, count - 1);
    if (key === 'ArrowUp') return Math.max(at - 1, 0);
    return undefined;
}

const cardsOf = (list: Element | undefined): Element[] =>
    list?.isConnected ? [...list.children] : [];

/**
 * The button they press takes its card away, and the focus would go with it
 * (issue #1168). Call this before the command, and what it returns once the
 * list is the new one. The focus is on the same button of the card that stands
 * there now then, of the last card behind the end of the list, and in the
 * document when no card is left.
 *
 * A press with the mouse has given the focus to the document already: then
 * nothing is held, and neither when the user has gone elsewhere meanwhile.
 */
export function holdPlace(list: () => Element | undefined): () => void {
    const button = document.activeElement;
    const at = cardsOf(list()).findIndex((card) => card.contains(button));
    if (!(button instanceof HTMLElement) || at < 0) return () => {};
    return () => {
        const now = document.activeElement;
        if (now !== document.body && now !== button) return;
        if (button.isConnected) return button.focus();
        const cards = cardsOf(list());
        const card = cards[Math.min(at, cards.length - 1)];
        const same = card?.getElementsByClassName(button.className)[0];
        if (same instanceof HTMLElement) same.focus();
        else focusEditorInput();
    };
}
