/* Issues #793 / #751 - which commands carry a clock, what it holds, what
 * becomes of it, and the event-log rows a clock-reading command leaves. */
import { describe, expect, it, vi } from 'vitest';
import type { Command } from '../../../crates/engine-wasm/pkg/engine_wasm.js';
import { clockAfter, clockFor, journalRows, renderClock } from './render-clock';

const cmd = (type: string, extra: Record<string, unknown> = {}): Command =>
    ({ type, ...extra }) as unknown as Command;
/** Wed 23 Dec 2026, 21:05:07 local time. */
const NOW = new Date(2026, 11, 23, 21, 5, 7);

describe('renderClock', () => {
    it('is the LOCAL calendar date and clock, month 1-based', () => {
        expect(renderClock(NOW)).toEqual({
            type: 'SET_RENDER_DATE',
            year: 2026,
            month: 12,
            day: 23,
            hour: 21,
            minute: 5,
            second: 7,
            utc_offset: 0 - NOW.getTimezoneOffset(),
        });
    });

    it('says how far the clock is ahead of UTC', () => {
        const at = (minutes: number): Date =>
            Object.assign(new Date(NOW), { getTimezoneOffset: () => minutes });
        expect(renderClock(at(-180)).utc_offset).toBe(180);
        expect(renderClock(at(0)).utc_offset).toBe(0);
        expect(renderClock(at(300)).utc_offset).toBe(-300);
    });
});

describe('clockFor', () => {
    it('stamps every command that evaluates DATE / TIME fields', () => {
        for (const type of [
            'UPDATE_FIELDS',
            'INSERT_FIELD',
            'SAVE_DOCX',
            'SAVE_DOCUMENT',
            'EXPORT_PDF',
            'OPEN_DOCUMENT',
            'CLOSE_DOCUMENT',
        ]) {
            expect(clockFor(cmd(type), () => NOW), type).toEqual(renderClock(NOW));
        }
    });

    it('leaves every other command alone and does not read the clock for it', () => {
        const now = vi.fn(() => NOW);
        for (const type of ['INSERT_TEXT', 'SET_RENDER_DATE', 'SNAPSHOT', 'UNDO', 'NOT_A_COMMAND']) {
            expect(clockFor(cmd(type), now), type).toBeUndefined();
        }
        expect(now).not.toHaveBeenCalled();
    });
});

describe('clockAfter', () => {
    it('is put back by a command that only reads the document', () => {
        for (const type of ['SAVE_DOCX', 'SAVE_DOCUMENT', 'EXPORT_PDF']) {
            expect(clockAfter(cmd(type), 'DOCUMENT_SAVED', false), type).toBe('restore');
        }
    });

    it('is put back when the command was refused', () => {
        for (const type of ['INSERT_FIELD', 'OPEN_DOCUMENT', 'UPDATE_FIELDS', 'SAVE_DOCX']) {
            expect(clockAfter(cmd(type), 'ERROR', false), type).toBe('restore');
        }
    });

    it('stays, with a repaint only when the command changed nothing', () => {
        const update = cmd('UPDATE_FIELDS');
        expect(clockAfter(update, 'SELECTION_CHANGED', true)).toBe('keep');
        expect(clockAfter(update, 'SELECTION_CHANGED', false)).toBe('repaint');
    });
});

describe('journalRows', () => {
    const update = cmd('UPDATE_FIELDS');

    it('puts the clock in front of the command that read it (#751)', () => {
        const clock = renderClock(NOW);
        expect(journalRows([update], clock)).toEqual([clock, update]);
    });

    it('is the command alone when it carried no clock', () => {
        expect(journalRows([update], undefined)).toEqual([update]);
    });
});
