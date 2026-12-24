import { describe, expect, it, vi } from 'vitest';
import {
    EDGE_PX,
    EDGE_SPEED,
    LONGEST_STEP_MS,
    STRAY_PX,
    TOP_SPEED,
    createEdgeScroll,
    edgeSpeed,
    seenHeight,
    type Ends,
} from './edge-scroll';

const VIEW: Ends = { top: 100, bottom: 900 };
const MIDDLE = 500;

describe('the speed at the edge of the view (issue #1448)', () => {
    it('is none inside it', () => {
        for (const y of [VIEW.top + EDGE_PX, 300, MIDDLE, VIEW.bottom - EDGE_PX]) {
            expect(edgeSpeed(y, MIDDLE, VIEW), `at ${y}`).toBe(0);
        }
    });

    it('grows with the distance, up to two pages a second', () => {
        expect(edgeSpeed(VIEW.bottom, MIDDLE, VIEW)).toBe(EDGE_SPEED);
        let last = 0;
        for (let y = VIEW.bottom - EDGE_PX + 1; y < VIEW.bottom + 25; y += 1) {
            const speed = edgeSpeed(y, MIDDLE, VIEW);
            expect(speed, `at ${y}`).toBeGreaterThan(last);
            last = speed;
        }
        expect(last).toBeLessThan(TOP_SPEED);
        expect(edgeSpeed(5_000, MIDDLE, VIEW)).toBe(TOP_SPEED);
    });

    it('is the same upwards', () => {
        for (const out of [1, 5, EDGE_PX, 30, 2_000]) {
            expect(edgeSpeed(VIEW.top + EDGE_PX - out, MIDDLE, VIEW)).toBe(
                -edgeSpeed(VIEW.bottom - EDGE_PX + out, MIDDLE, VIEW),
            );
        }
    });

    it('begins behind a press that lies at the edge itself', () => {
        for (const [press, out] of [
            [VIEW.bottom - 2, 1],
            [VIEW.top + 2, -1],
        ] as const) {
            /* Along the last line, and back into the view. */
            expect(edgeSpeed(press, press, VIEW)).toBe(0);
            expect(edgeSpeed(press + out * STRAY_PX, press, VIEW)).toBe(0);
            expect(edgeSpeed(press - out * 60, press, VIEW)).toBe(0);
            expect(out * edgeSpeed(press + out * (STRAY_PX + 1), press, VIEW)).toBeGreaterThan(0);
            expect(edgeSpeed(press + out * 400, press, VIEW)).toBe(out * TOP_SPEED);
        }
    });

    it('leaves a low view its middle', () => {
        const low = { top: 0, bottom: 16 };
        expect(edgeSpeed(8, 8, low)).toBe(0);
        expect(edgeSpeed(4, 8, low)).toBe(0);
        expect(edgeSpeed(40, 8, low)).toBeGreaterThan(0);
        expect(edgeSpeed(-40, 8, low)).toBeLessThan(0);
    });
});

it('a pointer beyond the view marks up to its edge', () => {
    expect(seenHeight(MIDDLE, VIEW)).toBe(MIDDLE);
    expect(seenHeight(VIEW.bottom + 200, VIEW)).toBe(VIEW.bottom - 1);
    expect(seenHeight(-200, VIEW)).toBe(VIEW.top);
});

/** A view with frames turned by hand, held far below: 2,400 px a second. */
function held(answer: () => unknown = () => undefined) {
    const steps = new Map<number, (now: number) => void>();
    let handle = 0;
    let now = 0;
    const scrolled: number[] = [];
    const again = vi.fn(answer);
    const scroll = createEdgeScroll(
        { ends: () => VIEW, scrollBy: (px) => void scrolled.push(px) },
        again,
        {
            request: (step) => {
                steps.set(++handle, step);
                return handle;
            },
            cancel: (h) => void steps.delete(h),
        },
    );
    const at = (clientY: number, buttons = 1): void =>
        scroll.follow({ clientY, buttons }, MIDDLE);
    return {
        ...scroll,
        at,
        again,
        scrolled,
        /** What was scrolled so far, in px. */
        sum: () => scrolled.reduce((a, b) => a + b, 0),
        /** Frames that are asked for: none once it stands. */
        waiting: () => steps.size,
        /** `frames` frames, `ms` apart. */
        turn: async (frames = 1, ms = 10): Promise<void> => {
            for (let i = 0; i < frames; i++) {
                now += ms;
                const due = [...steps.values()];
                steps.clear();
                for (const step of due) step(now);
                /* What was asked is answered. */
                await new Promise((done) => setImmediate(done));
            }
        },
    };
}

describe('a drag held at the edge', () => {
    it('scrolls while the pointer rests, by the clock', async () => {
        const drag = held();
        drag.at(5_000);
        await drag.turn();
        expect(drag.sum(), 'the first frame only starts the clock').toBe(0);
        await drag.turn(50);
        expect(drag.sum()).toBe(TOP_SPEED / 2);
        expect(drag.again).toHaveBeenCalledTimes(51);
        await drag.turn(100, 5);
        expect(drag.sum(), 'as far with more frames').toBe(TOP_SPEED);
        drag.stop();
    });

    it('moves by whole px, and what is less is not lost', async () => {
        const drag = held();
        /* 0.6 px a frame. */
        drag.at(VIEW.bottom - EDGE_PX / 2);
        await drag.turn(1_001);
        expect(drag.scrolled.filter((px) => px !== 1)).toEqual([]);
        expect(Math.abs(drag.sum() - (EDGE_SPEED / 4) * 10)).toBeLessThanOrEqual(1);
    });

    it('never scrolls inside the view, and stops when the pointer is back there', async () => {
        const drag = held();
        drag.at(MIDDLE);
        drag.at(300);
        expect(drag.waiting()).toBe(0);
        drag.at(5_000);
        await drag.turn(11);
        const far = drag.sum();
        expect(far).toBe(TOP_SPEED / 10);
        drag.at(MIDDLE);
        await drag.turn(5);
        expect(drag.sum()).toBe(far);
        expect(drag.waiting()).toBe(0);
        /* And begins anew, without the time in between. */
        await drag.turn(1, 4_000);
        drag.at(5_000);
        await drag.turn();
        expect(drag.sum()).toBe(far);
    });

    it.each<[string, (drag: ReturnType<typeof held>) => void]>([
        ['the end of the drag', (drag) => drag.stop()],
        ['a pointer that comes back with the button up', (drag) => drag.at(5_000, 0)],
        ['another button', (drag) => drag.at(5_000, 3)],
    ])('stops with %s', async (_, end) => {
        const drag = held();
        drag.at(5_000);
        await drag.turn(11);
        end(drag);
        expect(drag.waiting()).toBe(0);
        const [far, asked] = [drag.sum(), drag.again.mock.calls.length];
        await drag.turn(20);
        expect(drag.sum()).toBe(far);
        expect(drag.again).toHaveBeenCalledTimes(asked);
    });

    it('waits for the answer, and does not leap behind it', async () => {
        let answer: () => void = () => undefined;
        const drag = held(() => new Promise<void>((done) => (answer = done)));
        drag.at(5_000);
        await drag.turn();
        /* Moves in the meantime ask for no frame of their own. */
        drag.at(5_001);
        await drag.turn(30, 100);
        expect(drag.sum()).toBe(0);
        expect(drag.again).toHaveBeenCalledTimes(1);
        answer();
        await drag.turn(1, 0);
        expect(drag.waiting()).toBe(1);
        await drag.turn();
        expect(drag.sum()).toBe((TOP_SPEED * LONGEST_STEP_MS) / 1000);
        /* Over while the next one is asked: nothing comes behind it. */
        drag.stop();
        answer();
        await drag.turn(3);
        expect(drag.waiting()).toBe(0);
        expect(drag.again).toHaveBeenCalledTimes(2);
    });
});
