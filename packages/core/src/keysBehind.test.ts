/* Issue #1493 - the keys go to the text input behind a dialog that waits for
 * its answer, and come back. */
import { describe, expect, it, vi } from 'vitest';
import type { EngineHandle } from './EngineProvider';
import { createKeysBehind, keysBehindFor } from './keysBehind';

describe('the keys behind a dialog', () => {
    it('are lent to the text input of the host, which hears how it ended', () => {
        const keys = createKeysBehind();
        const given = vi.fn();
        const take = vi.fn(() => given);
        const over = keys.takenBy(take);
        const back = keys.lend();
        expect(take).toHaveBeenCalledOnce();
        expect(given).not.toHaveBeenCalled();
        back(false);
        expect(given).toHaveBeenCalledWith(false);
        over();
        keys.lend()(true);
        expect(take).toHaveBeenCalledOnce();
    });

    it('stay where they are when no text input takes them', () => {
        expect(() => createKeysBehind().lend()(true)).not.toThrow();
    });

    it('an input that went takes nothing away from the one that came', () => {
        const keys = createKeysBehind();
        const goneAlready = keys.takenBy(() => () => undefined);
        const take = vi.fn(() => () => undefined);
        keys.takenBy(take);
        goneAlready();
        keys.lend();
        expect(take).toHaveBeenCalledOnce();
    });

    it('are one per engine', () => {
        const [a, b] = [{} as EngineHandle, {} as EngineHandle];
        expect(keysBehindFor(a)).toBe(keysBehindFor(a));
        expect(keysBehindFor(a)).not.toBe(keysBehindFor(b));
    });
});
