/**
 * The column beside the page with the comments and the recorded changes
 * (issue #863): is it there? Its lists report what they hold, the buttons
 * (Comments, Show Comments, its own ×) say what the user wants.
 *
 * Nobody asked: it opens by itself once the document has a comment or a change,
 * where the window has the room for it beside a page. A user who opened or
 * closed it has decided for this browser session, in every document. One
 * exception: whoever writes a comment sees it.
 */
import { createContext, createMemo, createRoot, createSignal, type Accessor } from 'solid-js';
import type { EngineHandle } from '@nge/core';
import { keep, kept } from './browserStore';

export type PaneChoice = 'auto' | 'open' | 'closed';

/** Page and column side by side from this width on; below it the column lies
 *  over the page, so it never comes unasked. */
export const PANE_BESIDE = '(min-width: 1000px)';

export function paneOpen(choice: PaneChoice, holdsSomething: boolean, room: boolean): boolean {
    return choice === 'open' || (choice === 'auto' && holdsSomething && room);
}

/** Whether the lists in the column are seen; anywhere else they are. */
export const ListsShown = createContext<Accessor<boolean>>(() => true);

/** Whether there is an engine: between a crash and the next one the cards stay,
 *  with what somebody writes in one, and their buttons wait (issue #1265). */
export const EngineUp = createContext<Accessor<boolean>>(() => true);

const KEY = 'nge.review-pane';

const stored = (): PaneChoice => {
    const value = kept('session', KEY);
    return value === 'open' || value === 'closed' ? value : 'auto';
};

export interface ReviewPane {
    readonly open: Accessor<boolean>;
    /** The user's button. */
    toggle(): void;
    /** A comment was written here. */
    showNew(): void;
    /** How many entries a list of the column has. */
    report(list: 'comments' | 'changes', count: number): void;
}

const panes = new WeakMap<EngineHandle, ReviewPane>();

export function reviewPaneFor(engine: EngineHandle): ReviewPane {
    const existing = panes.get(engine);
    if (existing) return existing;
    const pane = createRoot((): ReviewPane => {
        const [choice, setChoice] = createSignal<PaneChoice>(stored());
        const [counts, setCounts] = createSignal({ comments: 0, changes: 0 });
        const beside = globalThis.matchMedia?.(PANE_BESIDE);
        const [room, setRoom] = createSignal(beside?.matches ?? true);
        beside?.addEventListener('change', (e) => setRoom(e.matches));
        const open = createMemo(() =>
            paneOpen(choice(), counts().comments + counts().changes > 0, room()),
        );
        const choose = (next: PaneChoice) => {
            setChoice(next);
            keep('session', KEY, next === 'auto' ? undefined : next);
        };
        return {
            open,
            toggle: () => choose(open() ? 'closed' : 'open'),
            showNew: () => open() || choose(room() ? 'auto' : 'open'),
            report: (list, count) => setCounts((all) => ({ ...all, [list]: count })),
        };
    });
    panes.set(engine, pane);
    return pane;
}
