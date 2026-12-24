/**
 * What a pane lists from the document: its tracked changes, its comments.
 *
 * The buttons of a row name the change by a number, and in another document
 * that number is another change. So the rows are those of the document in the
 * window, or none: an open, a close or a recovery empties the list in the task
 * that says so, and it stays unknown until the engine has answered (issue
 * #960).
 *
 * The engine walks the whole document for a list (issue #1168). So the edits
 * ask for it together, when they pause; one question is on its way at a time,
 * and there is none for a list nobody sees.
 */
import { createComputed, createEffect, createSignal, onCleanup, type Accessor } from 'solid-js';
import { createStore, reconcile } from 'solid-js/store';
import type { CommentSnapshot, EngineHandle, Event, RevisionSnapshot } from '@nge/core';

interface Snapshots {
    revisionsSnapshot: RevisionSnapshot;
    commentsSnapshot: CommentSnapshot;
}

/** The document has rested this long (ms) when its rows are asked for. */
export const SETTLE_MS = 200;

export interface DocumentRows<T> {
    /** `undefined` while nobody knows what the document holds. */
    rows: Accessor<readonly T[] | undefined>;
    /** Why there is no answer. */
    error: Accessor<string | undefined>;
    /** Ask now, after a command of the pane's own; settles when the rows are
     *  the ones it left. */
    refresh(): Promise<void>;
    /** Something else the rows tell of has changed: ask as after an edit. */
    askSoon(): void;
    /** Whether they are being asked for, or will be: the document was edited
     *  since. */
    stale(): boolean;
}

/** The state of the document an event tells of. */
function revisionOf(evt: Event): number | undefined {
    if (evt.type === 'PAINTED') return evt.mutation_seq;
    return evt.type === 'SELECTION_CHANGED' ? evt.document_revision : undefined;
}

/** `shown`: whether somebody sees the list. */
export function createDocumentRows<K extends keyof Snapshots>(
    engine: Pick<EngineHandle, 'subscribe' | K>,
    snapshot: K,
    shown: Accessor<boolean> = () => true,
): DocumentRows<Snapshots[K]> {
    const [rows, setRows] = createSignal<readonly Snapshots[K][] | undefined>();
    const [error, setError] = createSignal<string | undefined>();
    const source = engine as { [S in K]?: () => Promise<Snapshots[K][]> };
    const ask = async () => {
        try {
            const answer = await source[snapshot]?.();
            const missing = `The engine does not list ${String(snapshot)}`;
            setError(answer === undefined ? missing : undefined);
            if (answer !== undefined) setRows(() => answer);
        } catch (e) {
            setError(String(e));
        }
    };

    let settling: ReturnType<typeof setTimeout> | undefined;
    let asking: Promise<void> | undefined;
    let next: Promise<void> | undefined;
    const rest = () => {
        clearTimeout(settling);
        settling = undefined;
    };
    const refresh = (): Promise<void> => {
        rest();
        if (asking === undefined) {
            asking = ask().finally(() => (asking = undefined));
            return asking;
        }
        next ??= asking.then(() => {
            next = undefined;
            return refresh();
        });
        return next;
    };

    const askSoon = () => {
        rest();
        if (shown()) settling = setTimeout(() => void refresh(), SETTLE_MS);
    };

    let revision: number | undefined;
    onCleanup(
        engine.subscribe((evt) => {
            if (
                evt.type === 'DOCUMENT_LOADED' ||
                evt.type === 'DOCUMENT_CLOSED' ||
                evt.type === 'RECOVERED'
            ) {
                setRows(undefined);
                if (shown()) void refresh();
                return;
            }
            const now = revisionOf(evt);
            if (now === undefined || now === revision) return;
            revision = now;
            askSoon();
            if (!shown()) setRows(undefined);
        }),
    );
    onCleanup(rest);
    createEffect(() => {
        if (shown()) void refresh();
    });
    const stale = () => settling !== undefined || asking !== undefined;
    return { rows, error, refresh, askSoon, stale };
}

/** `list` with one object per `id` for as long as the id is in it: a `<For>`
 *  keeps the card, and the card the focus and what is typed in it. */
export function createKeptList<
    List extends readonly { readonly id: number | undefined }[] | undefined,
>(list: Accessor<List>): Accessor<List> {
    const [kept, setKept] = createStore<{ list?: unknown }>({});
    createComputed(() => setKept('list', reconcile(list(), { key: 'id' })));
    return () => kept.list as List;
}

/** The rows whose command is on its way. */
export interface RowsInFlight<Row> {
    has(row: Row): boolean;
    /** Do it, unless it is under way: a double click presses twice before the
     *  first answer, and the second press would be about something gone. */
    run(row: Row, command: () => Promise<unknown>): Promise<void>;
}

export function createRowsInFlight<Row>(): RowsInFlight<Row> {
    const [rows, setRows] = createSignal<ReadonlySet<Row>>(new Set());
    return {
        has: (row) => rows().has(row),
        async run(row, command) {
            if (rows().has(row)) return;
            setRows((before) => new Set(before).add(row));
            try {
                await command();
            } finally {
                setRows((before) => {
                    const rest = new Set(before);
                    rest.delete(row);
                    return rest;
                });
            }
        },
    };
}
