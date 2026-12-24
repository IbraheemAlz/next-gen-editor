/**
 * leaveOnPress — a press outside a toolbar box leaves the box first.
 *
 * A box applies its text when the focus leaves it, and the command acts on the
 * engine's own selection. By itself the browser moves the focus only after
 * everybody has seen the `pointerdown`, the page too, which has moved the caret
 * by then: 30 typed for one paragraph went to the paragraph the user clicked.
 *
 * The capture phase comes before the page's own handler. The box is left here,
 * and its command sent, while the selection is still the one the text was typed
 * for, in whatever story that is. There is one `change` in all: the focus is
 * gone already when the browser comes to move it.
 */
import { onCleanup, onMount } from 'solid-js';

/** For the component that owns `box`. A press is left alone unless the box
 *  holds the user's text (`editing`). */
export function leaveOnPress(
    box: () => HTMLInputElement | undefined,
    editing: () => boolean,
): void {
    const onPointerDown = (e: PointerEvent) => {
        const el = box();
        if (el && e.target !== el && editing()) el.blur();
    };
    onMount(() => document.addEventListener('pointerdown', onPointerDown, true));
    onCleanup(() => document.removeEventListener('pointerdown', onPointerDown, true));
}
