/**
 * markOnClick — the click that enters a number box of the ribbon marks the
 * number, so what is typed takes its place. The browser puts the caret behind
 * the 12 that stands there: 20 typed made text of 1220 points.
 *
 * In a box that is in use a click puts the caret where it is, and what a drag
 * marked stays marked.
 */
import { onMount } from 'solid-js';

/** For the component that owns `box`, for as long as the box lives. */
export function markOnClick(box: () => HTMLInputElement | undefined): void {
    onMount(() => {
        const el = box();
        let entering = false;
        el?.addEventListener('pointerdown', () => (entering = document.activeElement !== el));
        el?.addEventListener('click', () => {
            if (entering && !getSelection()?.toString()) el.select();
        });
    });
}
