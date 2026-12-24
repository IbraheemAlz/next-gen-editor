/* Issue #1261 - the switch of the formatting marks: what the browser keeps of it
 * and what the engine is told. */
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import {
    BREAK_NAMES,
    formattingMarksShown,
    startFormattingMarks,
    turnFormattingMarks,
} from './formattingMarks';

const KEY = 'nge.formatting-marks';

function storage(): Map<string, string> {
    const held = new Map<string, string>();
    vi.stubGlobal('localStorage', {
        getItem: (key: string) => held.get(key) ?? null,
        setItem: (key: string, value: string) => void held.set(key, value),
        removeItem: (key: string) => void held.delete(key),
    });
    return held;
}

describe('the switch of the formatting marks', () => {
    let held: Map<string, string>;
    const setFormattingMarks = vi.fn();
    const cmd = { setFormattingMarks };

    beforeEach(() => {
        held = storage();
        setFormattingMarks.mockReset().mockResolvedValue({ type: 'PONG' });
        startFormattingMarks();
    });
    afterEach(() => vi.unstubAllGlobals());

    it('is off at first, and as it was left at the next visit', async () => {
        expect(formattingMarksShown()).toBe(false);
        await turnFormattingMarks(cmd);
        expect(formattingMarksShown()).toBe(true);
        expect(setFormattingMarks).toHaveBeenLastCalledWith(true, BREAK_NAMES);
        expect([...held]).toEqual([[KEY, 'on']]);
        startFormattingMarks();
        expect(formattingMarksShown()).toBe(true);

        await turnFormattingMarks(cmd);
        expect(formattingMarksShown()).toBe(false);
        expect(setFormattingMarks).toHaveBeenLastCalledWith(false, BREAK_NAMES);
        expect(held.size).toBe(0);
    });

    it('holds the choice for the next engine when this one is gone', async () => {
        setFormattingMarks.mockRejectedValue(new Error('the engine trapped'));
        await expect(turnFormattingMarks(cmd)).resolves.toBeUndefined();
        expect(formattingMarksShown()).toBe(true);
    });

    it('names every break', () => {
        const names = Object.values(BREAK_NAMES);
        expect(names.every((name) => name.length > 0)).toBe(true);
        expect(new Set(names).size).toBe(6);
    });
});
