/* Issue #1261 - the switch of the formatting marks, and #910 - the one of hidden
 * text: what the browser keeps of them and what the engine is told. */
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { setInterfaceLanguage } from '@nge/core';
import {
    breakNames,
    formattingMarksShown,
    hiddenTextShown,
    marksToTell,
    nameBreaksAgain,
    startFormattingMarks,
    turnFormattingMarks,
    turnHiddenText,
} from './formattingMarks';

const KEY = 'nge.formatting-marks';
const HIDDEN_KEY = 'nge.hidden-text';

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
        expect(setFormattingMarks).toHaveBeenLastCalledWith(true, breakNames(), false);
        expect([...held]).toEqual([[KEY, 'on']]);
        startFormattingMarks();
        expect(formattingMarksShown()).toBe(true);

        await turnFormattingMarks(cmd);
        expect(formattingMarksShown()).toBe(false);
        expect(setFormattingMarks).toHaveBeenLastCalledWith(false, breakNames(), false);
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
            false,
        );
    });

    it('shows hidden text with the marks, and by a switch of its own (#910)', async () => {
        expect(hiddenTextShown()).toBe(false);
        await turnHiddenText(cmd);
        expect(setFormattingMarks).toHaveBeenLastCalledWith(false, breakNames(), true);
        expect([hiddenTextShown(), formattingMarksShown()]).toEqual([true, false]);
        expect([...held]).toEqual([[HIDDEN_KEY, 'on']]);

        /* The marks come and go, the choice stays. */
        await turnFormattingMarks(cmd);
        expect(setFormattingMarks).toHaveBeenLastCalledWith(true, breakNames(), true);
        await turnFormattingMarks(cmd);
        expect(setFormattingMarks).toHaveBeenLastCalledWith(false, breakNames(), true);
        startFormattingMarks();
        expect([hiddenTextShown(), formattingMarksShown()]).toEqual([true, false]);

        await turnHiddenText(cmd);
        expect(hiddenTextShown()).toBe(false);
        expect(held.size).toBe(0);
        await turnFormattingMarks(cmd);
        expect(hiddenTextShown()).toBe(true);
    });

    it('tells a new engine of both', async () => {
        const told = { type: 'SET_FORMATTING_MARKS', names: breakNames() };
        expect(marksToTell()).toEqual({ ...told, enabled: false, hidden_text: false });
        await turnHiddenText(cmd);
        expect(marksToTell()).toEqual({ ...told, enabled: false, hidden_text: true });
    });
});
