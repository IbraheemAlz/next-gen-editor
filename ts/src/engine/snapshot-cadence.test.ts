/* Issue #1071 - how often the worker takes a snapshot when none of them can be
 * stored: a document too large for the browser's store. */
import { describe, expect, it } from 'vitest';
import {
    newSnapshotState,
    snapshotDue,
    takeSnapshotFlow,
    type SnapshotFlowDeps,
} from './snapshot-flow';

const EVERY = 200;

/** Log `commands` commands the way the worker does; answers the positions at
 *  which the document was serialized. */
async function typed(commands: number, persist: () => Promise<void>): Promise<number[]> {
    const state = newSnapshotState();
    const taken: number[] = [];
    const writes: Promise<void>[] = [];
    const deps: SnapshotFlowDeps = {
        hasEngine: () => true,
        engineSnapshot: async (seq) => {
            taken.push(seq);
            return { type: 'SNAPSHOT', bytes: new Uint8Array([1]) };
        },
        partToStore: () => undefined,
        persist,
        retry: { noteFailed: () => undefined, noteOk: () => undefined },
        track: (w) => writes.push(w),
    };
    for (let seq = 1; seq <= commands; seq += 1) {
        if (snapshotDue(state, seq, EVERY)) await takeSnapshotFlow(seq, state, deps);
        await Promise.all(writes.splice(0));
    }
    return taken;
}

describe('snapshotDue', () => {
    it('takes one every 200 commands', async () => {
        expect(await typed(700, async () => undefined)).toEqual([200, 400, 600]);
    });

    it('takes no more of them when every write fails', async () => {
        const full = async () => {
            throw new Error('too large');
        };
        expect(await typed(700, full)).toEqual([200, 400, 600]);
    });
});
