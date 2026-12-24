/* Issue #1261 - the switch of the formatting marks: what the browser keeps of it
 * and what the engine is told. */
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { setInterfaceLanguage } from '@nge/core';
import {
    breakNames,
    formattingMarksShown,
    nameBreaksAgain,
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
    afterEach(() => {
        setInterfaceLanguage('en');
        vi.unstubAllGlobals();
    });

    it('is off at first, and as it was left at the next visit', async () => {
        expect(formattingMarksShown()).toBe(false);
        await turnFormattingMarks(cmd);
        expect(formattingMarksShown()).toBe(true);
        expect(setFormattingMarks).toHaveBeenLastCalledWith(true, breakNames());
        expect([...held]).toEqual([[KEY, 'on']]);
        startFormattingMarks();
        expect(formattingMarksShown()).toBe(true);

        await turnFormattingMarks(cmd);
        expect(formattingMarksShown()).toBe(false);
        expect(setFormattingMarks).toHaveBeenLastCalledWith(false, breakNames());
        expect(held.size).toBe(0);
    });

    it('holds the choice for the next engine when this one is gone', async () => {
        setFormattingMarks.mockRejectedValue(new Error('the engine trapped'));
        await expect(turnFormattingMarks(cmd)).resolves.toBeUndefined();
        expect(formattingMarksShown()).toBe(true);
    });

    it('names every break', () => {
        const names = Object.values(breakNames());
        expect(names.every((name) => name.length > 0)).toBe(true);
        expect(new Set(names).size).toBe(6);
    });

    it('names them again when the interface changes its language', async () => {
        await nameBreaksAgain(cmd);
        expect(setFormattingMarks).not.toHaveBeenCalled();
        await turnFormattingMarks(cmd);
        setInterfaceLanguage('ar');
        await nameBreaksAgain(cmd);
        expect(setFormattingMarks).toHaveBeenCalledTimes(2);
        expect(setFormattingMarks).toHaveBeenLastCalledWith(
            true,
            expect.objectContaining({ page: 'فاصل صفحات', column: 'فاصل أعمدة' }),
        );
    });
});
