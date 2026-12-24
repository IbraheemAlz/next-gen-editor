import { describe, expect, it } from 'vitest';
import { latestMark, openedOnce } from './session-log';

describe('openedOnce', () => {
    it('opens once, however many wait for it', async () => {
        let opened = 0;
        const gate = openedOnce(async () => void (opened += 1));
        await Promise.all([gate(), gate()]);
        await gate();
        expect(opened).toBe(1);
    });

    it('tries again after a failure, one attempt for all who ask meanwhile', async () => {
        let attempts = 0;
        const gate = openedOnce(async () => {
            attempts += 1;
            if (attempts === 1) throw new Error('quota');
        });
        const first = await Promise.allSettled([gate(), gate()]);
        expect(first.map((r) => r.status)).toEqual(['rejected', 'rejected']);
        expect(attempts).toBe(1);
        await expect(gate()).resolves.toBeUndefined();
        expect(attempts).toBe(2);
    });
});

/** A disk that finishes a write when the test says so. */
function slowDisk() {
    const rows: string[] = [];
    const waiting: ((error?: Error) => void)[] = [];
    return {
        rows,
        put: (value: string) =>
            new Promise<void>((resolve, reject) => {
                waiting.push((error) => {
                    if (error) return reject(error);
                    rows.push(value);
                    resolve();
                });
            }),
        async finish(error?: Error) {
            waiting.shift()!(error);
            /* The next write is asked for in the tasks behind this one. */
            await new Promise((r) => setTimeout(r));
        },
        get waiting() {
            return waiting.length;
        },
    };
}

describe('latestMark', () => {
    it('writes one value at a time and skips those that are old by then', async () => {
        const disk = slowDisk();
        const mark = latestMark(disk.put);
        void mark.write('T');
        void mark.write('Th');
        const last = mark.write('The');
        expect(disk.waiting).toBe(1);
        await disk.finish();
        await disk.finish();
        await last;
        expect(disk.rows).toEqual(['T', 'The']);
        await mark.again();
        expect(disk.waiting, 'nothing is left to write').toBe(0);
    });

    it('a value that failed is written when the log works again', async () => {
        const disk = slowDisk();
        const mark = latestMark(disk.put);
        const failed = expect(mark.write('unsaved')).rejects.toThrow('quota');
        await disk.finish(new Error('quota'));
        await failed;
        const again = mark.again();
        await disk.finish();
        await again;
        expect(disk.rows).toEqual(['unsaved']);
    });

    it('has nothing to write before the first value', async () => {
        const disk = slowDisk();
        await latestMark(disk.put).again();
        expect(disk.waiting).toBe(0);
    });
});
