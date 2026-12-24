/**
 * caretReading — screen reader support (issue #1322), the switch Google Docs
 * has for it: on, the engine says what the caret meets, letter by letter, word
 * by word, line by line, and what was selected. The keys go into an empty
 * field, so a screen reader finds nothing to read there by itself.
 *
 * Off until somebody turns it on (Settings, or its key); this browser keeps it.
 */
import { createEffect, createMemo, createSignal, type Accessor, type Component } from 'solid-js';
import { createEditorCommands, createEditorState, onApple, type KeyChord } from '@nge/core';
import { keep, kept } from './browserStore';

const KEY = 'nge.screen-reader';
const ON = 'on';

/** As in Google Docs. */
export const CARET_READING_KEY: KeyChord = ['ctrl-alt', 'KeyZ'];

const [on, setOn] = createSignal(kept('local', KEY) === ON);

export const caretReading: Accessor<boolean> = on;

export function switchCaretReading(): void {
    const next = !on();
    setOn(next);
    keep('local', KEY, next ? ON : undefined);
}

/* Switched in another tab. */
globalThis.window?.addEventListener('storage', (e) => {
    if (e.key === KEY) setOn(e.newValue === ON);
});

/** Tells the engine. An engine starts without it, a recovered one too, so while
 *  it is off nothing is sent. */
export const CaretReading: Component = () => {
    const cmd = createEditorCommands();
    const state = createEditorState();
    const wanted = createMemo(() => caretReading() && state.selection() !== undefined);
    createEffect(
        (told: { readonly engine: unknown; readonly reads: boolean }) => {
            const engine = state.lastRecovery();
            const reads = wanted();
            if (reads !== (told.engine === engine && told.reads)) {
                cmd.setCaretReading(reads, onApple()).catch((e: unknown) => {
                    console.error('setCaretReading failed', e);
                });
            }
            return { engine, reads };
        },
        { engine: state.lastRecovery(), reads: false },
    );
    return null;
};
