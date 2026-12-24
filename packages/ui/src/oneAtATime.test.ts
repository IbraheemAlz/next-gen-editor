import { describe, expect, it } from 'vitest';
import { oneAtATime } from './oneAtATime';

describe('oneAtATime', () => {
    it('drops a call while one runs, and runs again after it, failed or not', async () => {
        const settle: ((ok: boolean) => void)[] = [];
        const run = oneAtATime(
            () =>
                new Promise((resolve, reject) => {
                    settle.push((ok) => (ok ? resolve() : reject(new Error('refused'))));
                }),
        );
        const first = run();
        await run();
        expect(settle).toHaveLength(1);
        settle[0]?.(false);
        await expect(first).rejects.toThrow('refused');
        const next = run();
        settle[1]?.(true);
        await next;
        expect(settle).toHaveLength(2);
    });
});
