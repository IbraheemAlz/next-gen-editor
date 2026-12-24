/**
 * Issue #387 — the comment the user is looking at, shared between the
 * comments rail and the on-canvas highlight overlay: clicking a highlight
 * selects its card in the rail, "Go to comment" in the rail emphasizes its
 * highlight. UI state only (the engine has no notion of it), one signal
 * per engine handle — like `ZoomControls`' fit-width mode — so every page
 * overlay and the rail agree whenever each was mounted.
 *
 * Issue #863 — the rail holds the list of comments; what the buttons of the
 * Review tab need of it stands here too (`list`).
 */
import { batch, createRoot, createSignal, type Accessor } from 'solid-js';
import type { EngineHandle, LogicalRange } from '@nge/core';

export interface CommentPlace {
    /** The thread's root id. */
    readonly id: number;
    readonly range: LogicalRange;
}

/** What the mounted rail knows and does. */
export interface CommentList {
    /** In document order. */
    readonly threads: Accessor<readonly CommentPlace[]>;
    /** The caret in front of its text, and the text in view. */
    goTo(id: number): void;
    /** With its replies. */
    remove(id: number): void;
    /** A comment was written: list it now. */
    refresh(): void;
}

export interface CommentFocus {
    /** The active comment thread's root id, `null` for none. */
    activeId: Accessor<number | null>;
    setActiveId: (id: number | null) => void;
    /** The comment whose highlight the last click on a page was on. */
    pressedId: Accessor<number | null>;
    /** A click on a page: on that comment's highlight, or on none. */
    press: (id: number | null) => void;
    /** `undefined` while no rail is mounted. */
    list: Accessor<CommentList | undefined>;
    setList: (list: CommentList | undefined) => void;
}

/** Whether a click was on a control, the icon in it included: an icon is no
 *  `HTMLElement`. */
export function onControl(e: MouseEvent): boolean {
    const { target } = e;
    return target instanceof Element && target.closest('a, button, input, select, textarea') !== null;
}

const focusStates = new WeakMap<EngineHandle, CommentFocus>();

export function commentFocusFor(engine: EngineHandle): CommentFocus {
    const existing = focusStates.get(engine);
    if (existing) return existing;
    const state = createRoot(() => {
        const [activeId, setActive] = createSignal<number | null>(null);
        const [pressedId, setPressed] = createSignal<number | null>(null);
        const [list, setList] = createSignal<CommentList | undefined>();
        return {
            activeId,
            setActiveId: (id: number | null) => void setActive(id),
            pressedId,
            press: (id: number | null) =>
                batch(() => {
                    setPressed(id);
                    setActive(id);
                }),
            list,
            setList: (next: CommentList | undefined) => void setList(next),
        };
    });
    focusStates.set(engine, state);
    return state;
}
