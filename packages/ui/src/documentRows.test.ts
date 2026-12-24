import { createRoot } from 'solid-js';
import { describe, expect, it, vi } from 'vitest';
import type { Event, RevisionSnapshot } from '@nge/core';
import { createDocumentRows, createRowsInFlight } from './documentRows';

/* Issue #960 - a pane's rows are those of the document in the window. */

const row = (revision_id: number) => ({ revision_id }) as RevisionSnapshot;

function rig() {
    const asked: { answer(rows: RevisionSnapshot[]): void; fail(e: Error): void }[] = [];
    const listeners = new Set<(e: Event) => void>();
    const engine = {
        subscribe(fn: (e: Event) => void) {
            listeners.add(fn);
            return () => void listeners.delete(fn);
        },
        revisionsSnapshot: () =>
            new Promise<RevisionSnapshot[]>((answer, fail) => asked.push({ answer, fail })),
    };
    const { list, dispose } = createRoot((dispose) => ({
        list: createDocumentRows(engine, 'revisionsSnapshot'),
        dispose,
    }));
    return {
        list,
        dispose,
        asked,
        emit: (type: string) => [...listeners].forEach((fn) => fn({ type } as Event)),
        listeners,
    };
}

describe('createDocumentRows', () => {
    it('knows nothing until the engine has answered', async () => {
        const r = rig();
        expect(r.list.rows()).toBeUndefined();
        r.asked[0]!.answer([row(1)]);
        await vi.waitFor(() => expect(r.list.rows()).toEqual([row(1)]));
    });

    it.each(['DOCUMENT_LOADED', 'DOCUMENT_CLOSED', 'RECOVERED'])(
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

    it('keeps its rows while it asks about an edit', async () => {
        const r = rig();
        r.asked[0]!.answer([row(1)]);
        await vi.waitFor(() => expect(r.list.rows()).toHaveLength(1));
        r.emit('SELECTION_CHANGED');
        expect(r.asked, 'which edits matter is the pane’s').toHaveLength(1);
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
        expect(r.listeners.size).toBe(1);
        r.dispose();
        expect(r.listeners.size).toBe(0);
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
