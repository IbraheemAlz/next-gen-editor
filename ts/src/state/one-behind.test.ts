import { describe, expect, it } from 'vitest';
import { oneBehind } from './one-behind';

/** A job whose runs end when the test says so. */
function job() {
    const ends: Array<(failed?: Error) => void> = [];
    const ask = oneBehind(
        () =>
            new Promise((resolve, reject) => {
                ends.push((failed) => (failed ? reject(failed) : resolve()));
            }),
    );
    const settled: string[] = [];
    const call = (name: string) =>
        void ask().then(
            () => settled.push(name),
            () => settled.push(`${name} failed`),
        );
    const end = async (run: number, failed?: Error) => {
        ends[run - 1]!(failed);
        await new Promise((r) => setTimeout(r));
    };
    return { call, end, settled, runs: () => ends.length };
}

describe('oneBehind (#674)', () => {
    it('runs at once, and once more for all who ask meanwhile', async () => {
        const j = job();
        j.call('a');
        expect(j.runs()).toBe(1);
        for (const name of ['b', 'c', 'd']) j.call(name);
        expect(j.runs()).toBe(1);
        await j.end(1);
        expect(j.settled).toEqual(['a']);
        expect(j.runs()).toBe(2);
        /* That one is under way already: too old for the next caller. */
        j.call('e');
        await j.end(2);
        expect(j.settled).toEqual(['a', 'b', 'c', 'd']);
        await j.end(3);
        expect(j.settled).toEqual(['a', 'b', 'c', 'd', 'e']);
        j.call('f');
        expect(j.runs()).toBe(4);
    });

    it('a run that fails fails its callers alone', async () => {
        const j = job();
        j.call('a');
        j.call('b');
        await j.end(1, new Error('the worker is gone'));
        await j.end(2);
        expect(j.settled).toEqual(['a failed', 'b']);
    });
});
