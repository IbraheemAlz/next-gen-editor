/* Issues #51 / #1179 - one paint for a burst of new page canvases, and a wait
 * for it that leaves the worker its event loop. */
import { describe, expect, it } from 'vitest';
import { CanvasRepaint } from './canvas-repaint';

/** The queue of the worker. A wait that spins on promises alone would never
 *  come back, not even to a time limit: here it runs out of turns. */
function worker(paintTakes: () => Promise<void> = async () => undefined) {
    const log: string[] = [];
    let queue: Promise<unknown> = Promise.resolve();
    let turns = 0;
    const turn = (step: () => Promise<void>): Promise<void> => {
        if (++turns > 100) throw new Error('the wait goes round and round');
        const run = queue.then(step);
        queue = run.catch(() => undefined);
        return run;
    };
    const repaint = new CanvasRepaint(turn, async () => {
        log.push('paint begins');
        await paintTakes();
        log.push('painted');
    });
    const register = (page: number): Promise<void> =>
        turn(async () => {
            log.push(`canvas ${page}`);
            repaint.ask();
        });
    const nothing = async (): Promise<void> => undefined;
    return { log, turn, repaint, register, nothing };
}

const soon = (ms = 0): Promise<void> => new Promise((go) => setTimeout(go, ms));

describe('CanvasRepaint', () => {
    it('a wait right behind a new canvas ends, and ends behind its paint', async () => {
        const w = worker(() => soon(5));
        void w.register(1);
        await w.repaint.settled(w.nothing);
        expect(w.log).toEqual(['canvas 1', 'paint begins', 'painted']);
    });

    it('a canvas that comes while somebody waits is painted before the wait ends', async () => {
        const w = worker(() => soon(5));
        void w.register(1);
        const wait = w.repaint.settled(w.nothing);
        while (!w.log.includes('paint begins')) await soon();
        void w.register(2);
        await wait;
        expect(w.log).toEqual([
            'canvas 1',
            'paint begins',
            'painted',
            'canvas 2',
            'paint begins',
            'painted',
        ]);
    });

    it('a burst of canvases is painted once', async () => {
        const w = worker();
        for (const page of [1, 2, 3, 4]) void w.register(page);
        await w.repaint.settled(w.nothing);
        expect(w.log).toEqual([
            'canvas 1',
            'canvas 2',
            'canvas 3',
            'canvas 4',
            'paint begins',
            'painted',
        ]);
    });

    it('what the paint starts is waited for as well', async () => {
        let decoding: Promise<void> | undefined;
        const w = worker(async () => {
            decoding = soon(10).then(() => {
                w.log.push('decoded');
                decoding = undefined;
            });
        });
        void w.register(1);
        await w.repaint.settled(async () => {
            while (decoding) await decoding;
        });
        expect(w.log.at(-1)).toBe('decoded');
    });

    it('with nothing to paint a wait is over behind the commands sent so far', async () => {
        const w = worker();
        void w.turn(async () => {
            await soon(5);
            w.log.push('typed');
        });
        await w.repaint.settled(w.nothing);
        expect(w.log).toEqual(['typed']);
    });
});
