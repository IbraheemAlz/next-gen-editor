/* Issues #793 / #751 - which commands carry a clock, what it holds, and the
 * event-log rows a clock-reading command leaves. */
import { describe, expect, it, vi } from 'vitest';
import type { Command } from '../../../crates/engine-wasm/pkg/engine_wasm.js';
import { clockFor, journalRows, renderClock } from './render-clock';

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
        });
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

describe('journalRows', () => {
    const update = cmd('UPDATE_FIELDS');

    it('puts the clock in front of the command that read it (#751)', () => {
        const clock = renderClock(NOW);
        expect(journalRows(update, clock)).toEqual([clock, update]);
    });

    it('is the command alone when it carried no clock', () => {
        expect(journalRows(update, undefined)).toEqual([update]);
    });
});
