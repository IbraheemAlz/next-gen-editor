/* Issue #1128 - a wait for the browser's storage ends, one way or the other. */
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { within } from './time-limit';

describe('within (#1128)', () => {
    beforeEach(() => vi.useFakeTimers());
    afterEach(() => vi.useRealTimers());

    it('hands on what the work answers, and leaves no timer', async () => {
        await expect(within(1000, 'open', Promise.resolve(7))).resolves.toBe(7);
        await expect(within(1000, 'open', Promise.reject(new Error('full')))).rejects.toThrow('full');
        expect(vi.getTimerCount()).toBe(0);
    });

    it('fails when there is no answer; one that comes later changes nothing', async () => {
        let answer = (_: string): void => undefined;
        const waiting = within(2000, 'the log', new Promise<string>((r) => (answer = r)));
        const told = expect(waiting).rejects.toThrow('the log: no answer within 2 s');
        await vi.advanceTimersByTimeAsync(2000);
        await told;
        answer('late');
        await vi.runAllTimersAsync();
        expect(vi.getTimerCount()).toBe(0);
    });
});
