import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { HOLD_MS, REST_PX, createFinger, type Contact } from './finger';

beforeEach(() => void vi.useFakeTimers());
afterEach(() => void vi.useRealTimers());

const at = (clientX: number, clientY = 0, pointerId = 2, isPrimary = true): Contact => ({
    pointerId,
    isPrimary,
    clientX,
    clientY,
});

describe('a finger on the page (#1137)', () => {
    const onHold = vi.fn();
    const finger = () => {
        onHold.mockClear();
        return createFinger(onHold);
    };

    it('that rests is held, once, where it came down', () => {
        const f = finger();
        f.down(at(100));
        f.move(at(100 + REST_PX));
        vi.advanceTimersByTime(HOLD_MS - 1);
        expect(onHold).not.toHaveBeenCalled();
        expect(f.held()).toBe(false);
        vi.advanceTimersByTime(1);
        expect(onHold).toHaveBeenCalledExactlyOnceWith(at(100));
        f.end(at(100));
        /* Until the next one comes down: the browser's click is still due. */
        expect(f.held()).toBe(true);
        f.down(at(100));
        expect(f.held()).toBe(false);
    });

    it('that is lifted, scrolls or goes away is not', () => {
        const f = finger();
        const ends: ((f: ReturnType<typeof finger>) => void)[] = [
            () => f.end(at(100)),
            () => f.move(at(100, REST_PX + 1)),
            () => f.forget(),
        ];
        for (const end of ends) {
            f.down(at(100));
            end(f);
            vi.advanceTimersByTime(HOLD_MS);
        }
        expect(onHold).not.toHaveBeenCalled();
        expect(f.held()).toBe(false);
    });

    it('is no hold any more when a second one comes down', () => {
        const f = finger();
        f.down(at(100));
        f.down(at(200, 0, 3, false));
        vi.advanceTimersByTime(HOLD_MS);
        expect(onHold).not.toHaveBeenCalled();
    });

    it('minds only itself: another pointer moves or ends', () => {
        const f = finger();
        f.down(at(100));
        f.move(at(500, 0, 1));
        f.end(at(500, 0, 1));
        vi.advanceTimersByTime(HOLD_MS);
        expect(onHold).toHaveBeenCalledTimes(1);
    });
});
