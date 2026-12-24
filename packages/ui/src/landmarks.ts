/**
 * landmarks — Ctrl+F6 goes round the parts of the window, as in Word: the text,
 * the ribbon, the column beside the page, the text again. With Shift it goes
 * the other way. The key itself is read in `Ribbon.tsx`.
 */
import { onCleanup } from 'solid-js';
import { focusEditorInput } from './focus';

export interface Landmark {
    root(): Element | undefined;
    /** Take the focus. `false`: closed, so it is passed over. */
    enter(): boolean;
}

const landmarks: Landmark[] = [];

/** A part of the window, in the order they are mounted in. */
export function addLandmark(mark: Landmark): void {
    landmarks.push(mark);
    onCleanup(() => landmarks.splice(landmarks.indexOf(mark), 1));
}

/** From where the focus is to the next part that takes it, else to the text. */
export function goRound(back: boolean): void {
    const at = landmarks.findIndex((mark) => mark.root()?.contains(document.activeElement));
    const ahead = back
        ? landmarks.slice(0, at < 0 ? undefined : at).reverse()
        : landmarks.slice(at + 1);
    if (!ahead.some((mark) => mark.enter())) focusEditorInput();
}
