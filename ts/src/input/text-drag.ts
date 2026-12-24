/* Issue #1239 — is a press the beginning of a drag of the selected text, and
 * what comes of it.
 *
 * A press on the selection decides nothing: moved far enough it takes the text
 * along, let go before that it is a click like any other. A second press in
 * quick succession goes on selecting whole words, and so does a finger, whose
 * long press opens the menu.
 *
 * Pure: `pointer.ts` tells it what the pointer does and sends what it says. */

/** Whether what is selected is text to take along (`dragged_text` in the engine):
 *  no cells, no picture, no part of a formula, and neither the first words nor
 *  the box of a content control. */
export const isText = (
    kind: string,
    control: { placeholder: boolean; kind: { type: string } } | undefined,
): boolean => kind === 'LINEAR' && !control?.placeholder && control?.kind.type !== 'CHECK_BOX';

/** What a press has to be to hold the text. */
export interface PressOnText {
    pointerType: string;
    button: number;
    shiftKey: boolean;
    /** The selection is text (`isText`). */
    text: boolean;
    /** The press is on what is selected. */
    inside: boolean;
    /** The Format Painter's brush is up: it marks text wherever it begins. */
    painting: boolean;
}

export const holdsText = (p: PressOnText): boolean =>
    p.pointerType === 'mouse' && p.button === 0 && !p.shiftKey && p.text && p.inside && !p.painting;

export interface Place {
    x: number;
    y: number;
}

/** `held`: still a click. `dragged`: the text goes along. `over`: another
 *  button came down, or the first one went up where nobody heard it. */
export type DragState = 'held' | 'dragged' | 'over';

export interface TextDrag {
    /** The pointer is there, with these buttons down. */
    move(at: Place, buttons: number): DragState;
    state(): DragState;
    /** Escape, a pointer that is taken away, a window that lost the focus. */
    cancel(): void;
}

export function createTextDrag(press: Place, slop: number): TextDrag {
    let state: DragState = 'held';
    return {
        move: (at, buttons) => {
            if (state === 'over') return state;
            if (buttons !== 1) state = 'over';
            else if (Math.hypot(at.x - press.x, at.y - press.y) > slop) state = 'dragged';
            return state;
        },
        state: () => state,
        cancel: () => {
            state = 'over';
        },
    };
}

/** Whether the text stays where it is too: Ctrl, on a Mac Option. */
export const copies = (e: { ctrlKey: boolean; altKey: boolean }, mac: boolean): boolean =>
    mac ? e.altKey : e.ctrlKey;
