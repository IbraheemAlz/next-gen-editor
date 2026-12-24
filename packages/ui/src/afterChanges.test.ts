import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { afterChanges } from './afterChanges';

beforeEach(() => void vi.useFakeTimers());
afterEach(() => void vi.useRealTimers());

describe('afterChanges', () => {
    it('asks nothing while nothing changes, and once for each change', () => {
        const ask = vi.fn();
        const count = afterChanges(ask, 400, 1500);
        vi.advanceTimersByTime(60_000);
        expect(ask).not.toHaveBeenCalled();
        count.changed();
        vi.advanceTimersByTime(399);
        expect(ask).not.toHaveBeenCalled();
        vi.advanceTimersByTime(1);
        expect(ask).toHaveBeenCalledTimes(1);
        vi.advanceTimersByTime(60_000);
        expect(ask).toHaveBeenCalledTimes(1);
        count.changed();
        vi.advanceTimersByTime(400);
        expect(ask).toHaveBeenCalledTimes(2);
    });

    it('waits for the end of the typing, but not for ever', () => {
        const ask = vi.fn();
        const count = afterChanges(ask, 400, 1500);
        /* Ten letters a second for four seconds. */
        for (let ms = 0; ms < 4000; ms += 100) {
            count.changed();
            vi.advanceTimersByTime(100);
        }
        expect(ask).toHaveBeenCalledTimes(2);
        vi.advanceTimersByTime(400);
        expect(ask).toHaveBeenCalledTimes(3);
        vi.advanceTimersByTime(60_000);
        expect(ask).toHaveBeenCalledTimes(3);
    });

    it('asks at once when told to, only about a change, and not again for it', () => {
        const ask = vi.fn();
        const count = afterChanges(ask, 400, 1500);
        count.now();
        expect(ask).not.toHaveBeenCalled();
        count.changed();
        count.now();
        expect(ask).toHaveBeenCalledTimes(1);
        vi.advanceTimersByTime(60_000);
        expect(ask).toHaveBeenCalledTimes(1);
    });

    it('asks nothing after the end', () => {
        const ask = vi.fn();
        const count = afterChanges(ask, 400, 1500);
        count.changed();
        count.stop();
        count.now();
        vi.advanceTimersByTime(60_000);
        expect(ask).not.toHaveBeenCalled();
    });
});
