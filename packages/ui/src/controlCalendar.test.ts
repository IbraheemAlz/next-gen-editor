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
const EN = { calendar: 'gregorian', language: 'en-US' } as const;
const HIJRI = { calendar: 'hijri', language: 'ar-SA' } as const;
const UMM_AL_QURA = { calendar: 'umm-al-qura', language: 'ar-SA' } as const;

describe('the month a date control shows (issue #862)', () => {
    it('counts Hijri days the way the engine and Word do', () => {
        expect(shownDate(d(2026, 12, 24), HIJRI)).toEqual(d(1448, 7, 15));
        expect(shownDate(d(2000, 1, 1), HIJRI)).toEqual(d(1420, 9, 25));
        expect(shownDate(d(2005, 12, 31), HIJRI)).toEqual(d(1426, 11, 30));
        expect(shownDate(d(622, 7, 18), HIJRI)).toEqual(d(1, 1, 1));
        expect(shownDate(d(2026, 12, 24), EN)).toEqual(d(2026, 12, 24));
    });

    it('counts the civil days of Saudi Arabia by the published table (issue #827)', () => {
        const rows: [Ymd, Ymd][] = [
            [d(1900, 4, 30), d(1318, 1, 1)],
            [d(1979, 11, 20), d(1400, 1, 1)],
            [d(1992, 3, 1), d(1412, 8, 27)],
            [d(2015, 1, 23), d(1436, 4, 3)],
            [d(2025, 3, 1), d(1446, 9, 1)],
            [d(2025, 6, 26), d(1447, 1, 1)],
            [d(2077, 11, 16), d(1500, 12, 30)],
        ];
        for (const [day, want] of rows) expect(shownDate(day, UMM_AL_QURA)).toEqual(want);
        /* Outside it: the calculated calendar. */
        for (const day of [d(1900, 4, 29), d(2077, 11, 17), d(1700, 1, 1)]) {
            expect(shownDate(day, UMM_AL_QURA)).toEqual(shownDate(day, HIJRI));
        }
    });

    it('shows Ramadan 1446 with the 29 days it had', () => {
        const m = monthView(d(2025, 3, 10), UMM_AL_QURA);
        expect(m.title).toContain('رمضان');
        const days = m.weeks.flat().filter((c) => c.inMonth);
        expect(days).toHaveLength(29);
        expect(days[0]!).toMatchObject({ date: d(2025, 3, 1), label: '١' });
        expect(days[0]!.name).toMatch(/السبت.*١ .*رمضان.*١٤٤٦/u);
        expect(days[28]!.name).toMatch(/السبت.*٢٩ .*رمضان.*١٤٤٦/u);
        /* The last month of the table, and the one behind it. */
        for (const day of [d(2077, 11, 10), d(2077, 11, 20)]) {
            const length = monthView(day, UMM_AL_QURA).weeks.flat().filter((c) => c.inMonth).length;
            expect(length).toBeGreaterThanOrEqual(29);
            expect(length).toBeLessThanOrEqual(30);
        }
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
        expect(addMonths(d(2027, 1, 31), 1, EN)).toEqual(d(2027, 2, 28));
        expect(addMonths(d(2026, 12, 24), -12, EN)).toEqual(d(2025, 12, 24));
        for (const look of [HIJRI, UMM_AL_QURA]) {
            const from = d(2026, 12, 24);
            expect(shownDate(addMonths(from, 1, look), look)).toEqual(d(1448, 8, 15));
            expect(shownDate(addMonths(from, -1, look), look)).toEqual(d(1448, 6, 15));
        }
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
        expect(monthView(d(2026, 12, 24), { calendar: 'gregorian', language: 'not a tag' }).weeks).not.toEqual([]);
        expect(today(new Date(2026, 11, 24, 3, 0))).toEqual(d(2026, 12, 24));
    });
});
