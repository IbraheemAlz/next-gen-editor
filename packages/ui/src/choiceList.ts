/**
 * choiceList — what a `<select>` in the ribbon or the status bar needs so that
 * one types on in the document after choosing (issue #1155). Spread the answer
 * onto it; `choose` gets the new value, and whether a key only stepped to it.
 *
 * A list that was opened is done when it closes: by a choice, by the same one
 * again (no `change`; Chrome tells it with a click nobody made) or by Escape.
 * On a closed list every arrow key and every letter is a choice of its own, so
 * there the keys stay in it until Enter or Escape.
 */
import { onApple } from '@nge/core';
import { focusEditorInput } from './focus';

/** Whether the key opens a closed list; every other one steps in it. */
const opens = (e: KeyboardEvent): boolean =>
    e.key === ' ' || e.key === 'F4' || (e.key.startsWith('Arrow') && (e.altKey || onApple()));
const ends = (e: KeyboardEvent): boolean => e.key === 'Enter' || e.key === 'Escape';

export function choiceList(choose: (value: string, stepping: boolean) => void) {
    let stepping = false;
    return {
        onPointerDown: () => {
            stepping = false;
        },
        onKeyDown: (e: KeyboardEvent) => {
            stepping = !opens(e);
            if (!ends(e)) return;
            /* Else Enter opens the list. Escape means something to the ribbon
               too. */
            if (e.key === 'Enter') e.preventDefault();
            focusEditorInput();
        },
        onChange: (e: { currentTarget: HTMLSelectElement }) => {
            choose(e.currentTarget.value, stepping);
            if (!stepping) focusEditorInput();
        },
        onClick: (e: MouseEvent) => {
            if (e.detail === 0) focusEditorInput();
        },
        /* The open list had the key itself. */
        onKeyUp: (e: KeyboardEvent) => {
            if (ends(e)) focusEditorInput();
        },
    };
}
