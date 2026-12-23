/**
 * Issue #846 — whether the link dialog is open, one signal per engine: the
 * toolbar button, Ctrl/Cmd+K (the host's key handler) and the link card all
 * open the same dialog.
 */
import { createRoot, createSignal, type Accessor } from 'solid-js';
import type { EngineHandle } from '@nge/core';

export interface LinkDialogState {
    open: Accessor<boolean>;
    show(): void;
    hide(): void;
}

const states = new WeakMap<object, LinkDialogState>();

export function linkDialogFor(engine: EngineHandle): LinkDialogState {
    const existing = states.get(engine);
    if (existing) return existing;
    const state = createRoot(() => {
        const [open, setOpen] = createSignal(false);
        return { open, show: () => setOpen(true), hide: () => setOpen(false) };
    });
    states.set(engine, state);
    return state;
}
