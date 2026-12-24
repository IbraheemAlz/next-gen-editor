import { createRoot, createSignal, type Accessor } from 'solid-js';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import type { Event, RecoveryReport, RevisionSnapshot } from '@nge/core';
import {
    SETTLE_MS,
    createDocumentRows,
    createKeptList,
    createRowsInFlight,
} from './documentRows';

/* Issue #960 - a pane's rows are those of the document in the window. */

const row = (revision_id: number) => ({ revision_id }) as RevisionSnapshot;

function rig(shown?: Accessor<boolean>) {
    const asked: { answer(rows: RevisionSnapshot[]): void; fail(e: Error): void }[] = [];
    const listeners = new Set<(e: Event) => void>();
    const recoveries = new Set<(report: RecoveryReport) => void>();
    const engine = {
        subscribe(fn: (e: Event) => void) {
            listeners.add(fn);
            return () => void listeners.delete(fn);
        },
        onRecovery(fn: (report: RecoveryReport) => void) {
            recoveries.add(fn);
            return () => void recoveries.delete(fn);
        },
        revisionsSnapshot: () =>
            new Promise<RevisionSnapshot[]>((answer, fail) => asked.push({ answer, fail })),
    };
    const { list, dispose } = createRoot((dispose) => ({
        list: createDocumentRows(engine, 'revisionsSnapshot', shown),
        dispose,
    }));
    return {
        list,
        dispose,
        asked,
        emit: (type: string, more: object = {}) =>
            [...listeners].forEach((fn) => fn({ type, ...more } as Event)),
        recovered(cause: RecoveryReport['cause']) {
            [...listeners].forEach((fn) => fn({ type: 'RECOVERED' } as Event));
            [...recoveries].forEach((fn) => fn({ cause } as RecoveryReport));
        },
        listeners,
        recoveries,
    };
}

describe('createDocumentRows', () => {
    it('knows nothing until the engine has answered', async () => {
        const r = rig();
        expect(r.list.rows()).toBeUndefined();
        r.asked[0]!.answer([row(1)]);
        await vi.waitFor(() => expect(r.list.rows()).toEqual([row(1)]));
    });

    it.each(['DOCUMENT_LOADED', 'DOCUMENT_CLOSED'])(
        'has no row of the last document once %s is there',
        async (type) => {
            const r = rig();
            r.asked[0]!.answer([row(1)]);
            await vi.waitFor(() => expect(r.list.rows()).toHaveLength(1));
            r.emit(type);
            expect(r.list.rows(), 'in the same task').toBeUndefined();
            r.asked[1]!.answer([]);
            await vi.waitFor(() => expect(r.list.rows()).toEqual([]));
        },
    );

    /* Issue #1265 - an answer somebody writes stands in one of them. */
    it('keeps its rows through a crash until the next engine has said its own', async () => {
        const r = rig();
        r.asked[0]!.answer([row(1), row(2)]);
        await vi.waitFor(() => expect(r.list.rows()).toHaveLength(2));
        r.recovered('trap');
        expect(r.list.rows()).toEqual([row(1), row(2)]);
        r.asked[1]!.answer([row(1)]);
        await vi.waitFor(() => expect(r.list.rows()).toEqual([row(1)]));
    });

    it('has none of them when the engine brings a session back', async () => {
        const r = rig();
        r.asked[0]!.answer([row(1)]);
        await vi.waitFor(() => expect(r.list.rows()).toHaveLength(1));
        r.recovered('session-restore');
        expect(r.list.rows(), 'in the same task').toBeUndefined();
        r.asked[1]!.answer([row(1)]);
        await vi.waitFor(() => expect(r.list.rows()).toHaveLength(1));
    });

    it('keeps its rows while it asks about an edit', async () => {
        const r = rig();
        r.asked[0]!.answer([row(1)]);
        await vi.waitFor(() => expect(r.list.rows()).toHaveLength(1));
        const again = r.list.refresh();
        expect(r.list.rows()).toHaveLength(1);
        r.asked[1]!.answer([row(1), row(2)]);
        await again;
        expect(r.list.rows()).toHaveLength(2);
    });

    it('says why there is no answer, and forgets it with the next one', async () => {
        const r = rig();
        r.asked[0]!.fail(new Error('worker trapped'));
        await vi.waitFor(() => expect(r.list.error()).toContain('worker trapped'));
        r.emit('RECOVERED');
        r.asked[1]!.answer([]);
        await vi.waitFor(() => expect(r.list.error()).toBeUndefined());

        const without = createRoot(() =>
            createDocumentRows({ subscribe: () => () => {} }, 'commentsSnapshot'),
        );
        await vi.waitFor(() =>
            expect(without.error()).toBe('The engine does not list commentsSnapshot'),
        );
    });

    it('stops listening with its pane', () => {
        const r = rig();
        expect([r.listeners.size, r.recoveries.size]).toEqual([1, 1]);
        r.dispose();
        expect([r.listeners.size, r.recoveries.size]).toEqual([0, 0]);
    });
});

/* Issue #1168 - a list is a walk over the document, so the keys do not ask. */
describe('when the rows are asked for', () => {
    beforeEach(() => void vi.useFakeTimers());
    afterEach(() => void vi.useRealTimers());
    const rest = () => vi.advanceTimersByTimeAsync(SETTLE_MS);

    it('once for ten edits, when they pause', async () => {
        const r = rig();
        r.asked[0]!.answer([]);
        for (let seq = 1; seq <= 10; seq += 1) {
            r.emit('SELECTION_CHANGED', { document_revision: seq });
            r.emit('PAINTED', { mutation_seq: seq });
        }
        await vi.advanceTimersByTimeAsync(SETTLE_MS - 1);
        expect(r.asked).toHaveLength(1);
        await rest();
        expect(r.asked).toHaveLength(2);
    });

    it('not for what leaves the document as it is', async () => {
        const r = rig();
        r.emit('PAINTED', { mutation_seq: 1 });
        await rest();
        const before = r.asked.length;
        r.emit('SELECTION_CHANGED', { document_revision: 1 });
        r.emit('PAINTED', { mutation_seq: 1 });
        r.emit('ACCESSIBILITY_TREE_DELTA');
        await rest();
        expect(r.asked).toHaveLength(before);
    });

    it('one question at a time, and one more for all that came meanwhile', async () => {
        const r = rig();
        const settled = vi.fn();
        void r.list.refresh().then(settled);
        void r.list.refresh();
        expect(r.asked).toHaveLength(1);
        r.asked[0]!.answer([row(1)]);
        await rest();
        expect(r.asked).toHaveLength(2);
        expect(settled, 'the first answer is older than the wish').not.toHaveBeenCalled();
        r.asked[1]!.answer([row(1), row(2)]);
        await rest();
        expect(settled).toHaveBeenCalled();
        expect(r.asked).toHaveLength(2);
        expect(r.list.rows()).toHaveLength(2);
    });

    it('not while nobody sees them, and at once when somebody does', async () => {
        const [shown, show] = createSignal(false);
        const r = rig(shown);
        r.emit('DOCUMENT_LOADED');
        r.emit('PAINTED', { mutation_seq: 1 });
        await rest();
        expect(r.asked).toHaveLength(0);
        show(true);
        expect(r.asked).toHaveLength(1);
        r.asked[0]!.answer([row(1)]);
        await rest();
        expect(r.list.rows()).toHaveLength(1);

        show(false);
        r.emit('PAINTED', { mutation_seq: 2 });
        expect(r.list.rows(), 'no longer those of the document').toBeUndefined();
        await rest();
        expect(r.asked).toHaveLength(1);
    });

    it('soon after something else they tell of, if anybody sees them', async () => {
        const [shown, show] = createSignal(true);
        const r = rig(shown);
        r.asked[0]!.answer([row(1)]);
        await rest();
        r.list.askSoon();
        r.list.askSoon();
        expect(r.asked, 'it may be followed by more').toHaveLength(1);
        await rest();
        expect(r.asked).toHaveLength(2);
        r.asked[1]!.answer([row(1)]);
        await rest();
        show(false);
        r.list.askSoon();
        await rest();
        expect(r.asked).toHaveLength(2);
    });

    it('says from the edit to the answer that they are old', async () => {
        const r = rig();
        r.asked[0]!.answer([]);
        await rest();
        expect(r.list.stale()).toBe(false);
        r.emit('PAINTED', { mutation_seq: 1 });
        expect(r.list.stale()).toBe(true);
        await rest();
        expect(r.list.stale(), 'asked').toBe(true);
        r.asked[1]!.answer([]);
        await rest();
        expect(r.list.stale()).toBe(false);
    });

    it('not after the pane is gone', async () => {
        const r = rig();
        r.emit('PAINTED', { mutation_seq: 1 });
        r.dispose();
        await rest();
        expect(r.asked).toHaveLength(1);
    });
});

describe('createKeptList', () => {
    interface Card {
        id: number;
        text: string;
    }

    it('keeps the object of a row that is still there, with what is new in it', () => {
        const [rows, setRows] = createSignal<Card[] | undefined>([
            { id: 1, text: 'one' },
            { id: 2, text: 'two' },
        ]);
        const list = createRoot(() => createKeptList(rows));
        const [one, two] = list()!;
        setRows([
            { id: 0, text: 'new' },
            { id: 2, text: 'two, edited' },
        ]);
        expect(list()!.map((card) => card.text)).toEqual(['new', 'two, edited']);
        expect(list()![1]).toBe(two);
        expect(list()).not.toContain(one);
        setRows(undefined);
        expect(list()).toBeUndefined();
    });
});

describe('createRowsInFlight', () => {
    it('lets the second press of a double click pass by, and the next row through', async () => {
        const flight = createRowsInFlight<number>();
        let done = () => {};
        const command = vi.fn(() => new Promise<void>((resolve) => (done = resolve)));
        const first = flight.run(1, command);
        void flight.run(1, command);
        expect(command).toHaveBeenCalledTimes(1);
        expect(flight.has(1)).toBe(true);
        expect(flight.has(2)).toBe(false);
        const other = vi.fn(() => Promise.resolve());
        await flight.run(2, other);
        expect(other).toHaveBeenCalledTimes(1);
        done();
        await first;
        expect(flight.has(1)).toBe(false);
    });

    it('is free again after a command that failed', async () => {
        const flight = createRowsInFlight<number>();
        await expect(flight.run(1, () => Promise.reject(new Error('gone')))).rejects.toThrow('gone');
        expect(flight.has(1)).toBe(false);
    });
});
