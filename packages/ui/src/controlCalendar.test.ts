import { describe, expect, it } from 'vitest';
import {
    addMonths,
    dayAfterKey,
    firstWeekday,
    monthView,
    shownDate,
    today,
    type Ymd,
} from './controlCalendar';

const d = (year: number, month: number, day: number): Ymd => ({ year, month, day });
const EN = { hijri: false, language: 'en-US' };
const HIJRI = { hijri: true, language: 'ar-SA' };

describe('the month a date control shows (issue #862)', () => {
    it('counts Hijri days the way the engine and Word do', () => {
        expect(shownDate(d(2026, 12, 24), true)).toEqual(d(1448, 7, 15));
        expect(shownDate(d(2000, 1, 1), true)).toEqual(d(1420, 9, 25));
        expect(shownDate(d(2026, 12, 24), false)).toEqual(d(2026, 12, 24));
    });

    it('lays December 2026 out in whole weeks from Sunday', () => {
        const m = monthView(d(2026, 12, 24), EN);
        expect(m.title).toBe('December 2026');
        expect(m.weekdays.map((w) => w.long)[0]).toBe('Sunday');
        expect(m.weeks).toHaveLength(5);
        expect(m.weeks[0]![0]!.date).toEqual(d(2026, 11, 29));
        expect(m.weeks[0]!.map((c) => c.inMonth)).toEqual([
            false, false, true, true, true, true, true,
        ]);
        expect(m.weeks[4]![4]!).toMatchObject({ date: d(2026, 12, 31), label: '31', inMonth: true });
        expect(m.weeks[3]![4]!.name).toBe('Thursday, December 24, 2026');
    });

    it('shows a Hijri month with its own days, digits and name', () => {
        const m = monthView(d(2026, 12, 24), HIJRI);
        expect(m.title).toContain('رجب');
        const days = m.weeks.flat().filter((c) => c.inMonth);
        expect(days).toHaveLength(30);
        expect(days[0]!.date).toEqual(d(2026, 12, 10));
        expect(days[14]!).toMatchObject({ date: d(2026, 12, 24), label: '١٥' });
    });

    it('steps by months in the calendar shown', () => {
        expect(addMonths(d(2027, 1, 31), 1, false)).toEqual(d(2027, 2, 28));
        expect(addMonths(d(2026, 12, 24), -12, false)).toEqual(d(2025, 12, 24));
        expect(shownDate(addMonths(d(2026, 12, 24), 1, true), true)).toEqual(d(1448, 8, 15));
        expect(shownDate(addMonths(d(2026, 12, 24), -1, true), true)).toEqual(d(1448, 6, 15));
    });

    it('moves by keys, mirrored in a right-to-left grid', () => {
        const from = d(2026, 12, 24);
        const key = (k: string, rtl = false): Ymd | undefined => dayAfterKey(from, k, EN, rtl);
        expect(key('ArrowRight')).toEqual(d(2026, 12, 25));
        expect(key('ArrowRight', true)).toEqual(d(2026, 12, 23));
        expect(key('ArrowLeft', true)).toEqual(d(2026, 12, 25));
        expect(key('ArrowDown')).toEqual(d(2026, 12, 31));
        expect(key('Home')).toEqual(d(2026, 12, 20));
        expect(key('End')).toEqual(d(2026, 12, 26));
        expect(key('PageDown')).toEqual(d(2027, 1, 24));
        expect(key('a')).toBeUndefined();
    });

    it('falls back for a language it does not know', () => {
        expect(firstWeekday('en-US')).toBe(0);
        expect(monthView(d(2026, 12, 24), { hijri: false, language: 'not a tag' }).weeks).not.toEqual([]);
        expect(today(new Date(2026, 11, 24, 3, 0))).toEqual(d(2026, 12, 24));
    });
});
