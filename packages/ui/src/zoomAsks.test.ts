import { describe, expect, it } from 'vitest';
import { ZoomAsks } from './zoomAsks';

/** An engine that answers when it is told to. */
function engine() {
    const waiting: { resolve: () => void; reject: (why: Error) => void }[] = [];
    const sent: number[] = [];
    const asks = new ZoomAsks((zoom) => {
        sent.push(zoom);
        return new Promise<void>((resolve, reject) => waiting.push({ resolve, reject }));
    });
    const settled = () => new Promise((resolve) => setTimeout(resolve, 0));
    return {
        asks,
        sent,
        answer: async () => {
            waiting.shift()!.resolve();
            await settled();
        },
        die: async () => {
            waiting.shift()!.reject(new Error('worker trapped'));
            await settled();
        },
    };
}

describe('ZoomAsks (issue #1366)', () => {
    it('counts every click, however quickly they come', async () => {
        const { asks, sent, answer } = engine();
        for (let i = 0; i < 8; i++) void asks.ask(asks.step(1, 0.1));
        expect(sent, 'the first one goes at once').toEqual([1.1]);
        await answer();
        expect(sent, 'then the newest, nothing between').toEqual([1.1, 1.8]);
        void asks.ask(asks.step(1.1, -0.1));
        await answer();
        expect(sent).toEqual([1.1, 1.8, 1.7]);
    });

    it('counts from the zoom that is shown once all is answered', async () => {
        const { asks, sent, answer } = engine();
        const done = asks.ask(asks.step(1, 0.1));
        await answer();
        await done;
        /* The wheel, a recovery or another program may have set it since. */
        expect(asks.step(0.75, 0.1)).toBe(0.85);
        void asks.ask(1);
        expect(sent).toEqual([1.1, 1]);
    });

    it('stops at 25 % and at 400 %', () => {
        const { asks, sent } = engine();
        expect(asks.step(0.3, -0.1)).toBe(0.25);
        expect(asks.step(3.95, 0.1)).toBe(4);
        void asks.ask(9);
        expect(sent).toEqual([4]);
        expect(asks.step(1, 0.1)).toBe(4);
    });

    it('an engine that went away leaves nothing behind', async () => {
        const { asks, sent, die } = engine();
        const done = asks.ask(1.1);
        void asks.ask(1.2);
        await die();
        await done;
        expect(asks.step(1, 0.1)).toBe(1.1);
        void asks.ask(1.1);
        expect(sent).toEqual([1.1, 1.1]);
    });

    it('"Fit width" ends what still waits', async () => {
        const { asks, sent, answer } = engine();
        for (let i = 0; i < 4; i++) void asks.ask(asks.step(1, 0.1));
        asks.drop();
        await answer();
        expect(sent).toEqual([1.1]);
        expect(asks.step(1.28, 0.1)).toBe(1.38);
    });
});
