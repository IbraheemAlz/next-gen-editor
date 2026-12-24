/**
 * What a pane lists from the document: its tracked changes, its comments.
 *
 * The buttons of a row name the change by a number, and in another document
 * that number is another change. So the rows are those of the document in the
 * window, or none: an open, a close or a recovery empties the list in the task
 * that says so, and it stays unknown until the engine has answered (issue
 * #960).
 */
import { createSignal, onCleanup, type Accessor } from 'solid-js';
import type { CommentSnapshot, EngineHandle, RevisionSnapshot } from '@nge/core';

interface Snapshots {
    revisionsSnapshot: RevisionSnapshot;
    commentsSnapshot: CommentSnapshot;
}

export interface DocumentRows<T> {
    /** `undefined` while nobody knows what the document holds. */
    rows: Accessor<readonly T[] | undefined>;
    /** Why there is no answer. */
    error: Accessor<string | undefined>;
    /** Ask again: the pane knows after which edits. */
    refresh(): Promise<void>;
}

export function createDocumentRows<K extends keyof Snapshots>(
    engine: Pick<EngineHandle, 'subscribe' | K>,
    snapshot: K,
): DocumentRows<Snapshots[K]> {
    const [rows, setRows] = createSignal<readonly Snapshots[K][] | undefined>();
    const [error, setError] = createSignal<string | undefined>();
    const source = engine as { [S in K]?: () => Promise<Snapshots[K][]> };
    const refresh = async () => {
        try {
            const answer = await source[snapshot]?.();
            const missing = `The engine does not list ${String(snapshot)}`;
            setError(answer === undefined ? missing : undefined);
            if (answer !== undefined) setRows(() => answer);
        } catch (e) {
            setError(String(e));
        }
    };
    onCleanup(
        engine.subscribe((evt) => {
            if (
                evt.type === 'DOCUMENT_LOADED' ||
                evt.type === 'DOCUMENT_CLOSED' ||
                evt.type === 'RECOVERED'
            ) {
                setRows(undefined);
                void refresh();
            }
        }),
    );
    void refresh();
    return { rows, error, refresh };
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
