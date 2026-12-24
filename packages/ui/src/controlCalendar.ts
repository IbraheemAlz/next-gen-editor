/**
 * controlCalendar - issue #862: the month a date control's calendar shows.
 *
 * Days travel as Gregorian year / month / day, the way `SET_CONTROL_VALUE`
 * takes them; only what is SHOWN is in the control's own calendar and
 * language. Which day it is in a Hijri calendar is counted here by the rules
 * of `engine::DateCalendar` (issue #827), so a day in the grid is the day the
 * engine writes; the browser's own calendars differ from it by a day in some
 * years and give only the names of the months.
 *
 * DOM-free: unit-tested in `controlCalendar.test.ts`.
 */
import { UMM_AL_QURA, UMM_AL_QURA_FIRST_YEAR } from './ummAlQura.generated';

export interface Ymd {
    year: number;
    /** 1-12. */
    month: number;
    day: number;
}

export interface CalendarLook {
    /** `umm-al-qura`: the civil calendar of Saudi Arabia. */
    calendar: 'gregorian' | 'hijri' | 'umm-al-qura';
    /** BCP 47 tag; an empty or unknown one falls back to the browser's. */
    language: string;
}

export interface DayCell {
    date: Ymd;
    /** The day's number, in the language's own digits. */
    label: string;
    /** The whole date in words, for a screen reader. */
    name: string;
    /** `false` for the days of the neighbouring months. */
    inMonth: boolean;
}

export interface MonthView {
    /** Month and year, e.g. "December 2026". */
    title: string;
    weekdays: { short: string; long: string }[];
    weeks: DayCell[][];
}

const DAY_MS = 86_400_000;

const toDate = (d: Ymd): Date => {
    const t = new Date(0);
    t.setUTCFullYear(d.year, d.month - 1, d.day);
    return t;
};

const fromDate = (t: Date): Ymd => ({
    year: t.getUTCFullYear(),
    month: t.getUTCMonth() + 1,
    day: t.getUTCDate(),
});

export const addDays = (d: Ymd, n: number): Ymd =>
    fromDate(new Date(toDate(d).getTime() + n * DAY_MS));

export const sameDay = (a: Ymd | undefined, b: Ymd | undefined): boolean =>
    a !== undefined &&
    b !== undefined &&
    a.year === b.year &&
    a.month === b.month &&
    a.day === b.day;

/** Today, by the clock of the person at the screen. */
export const today = (now: Date = new Date()): Ymd => ({
    year: now.getFullYear(),
    month: now.getMonth() + 1,
    day: now.getDate(),
});

const dayNumber = (d: Ymd): number => Math.round(toDate(d).getTime() / DAY_MS);

const HIJRI_START = dayNumber({ year: 622, month: 7, day: 18 });
const UMM_AL_QURA_START = dayNumber({ year: 1900, month: 4, day: 30 });

const hijriYearStart = (year: number): number =>
    HIJRI_START + 354 * (year - 1) + Math.floor((11 * year + 4) / 30);

/** The calculated calendar: months of 30 and 29 days in turn. */
function hijri(n: number): Ymd {
    let year = Math.floor((30 * (n - HIJRI_START)) / 10_631) + 1;
    if (hijriYearStart(year) > n) year -= 1;
    else if (hijriYearStart(year + 1) <= n) year += 1;
    const left = n - hijriYearStart(year);
    const month = Math.min(Math.floor(left / 29.5), 11);
    return { year, month: month + 1, day: left - Math.ceil(month * 29.5) + 1 };
}

/** The published calendar, and the calculated one outside its years. */
function ummAlQura(n: number): Ymd {
    let left = n - UMM_AL_QURA_START;
    if (left < 0) return hijri(n);
    for (const [i, months] of UMM_AL_QURA.entries()) {
        for (let month = 0; month < 12; month += 1) {
            const days = 29 + ((months >> month) & 1);
            if (left < days) {
                return { year: UMM_AL_QURA_FIRST_YEAR + i, month: month + 1, day: left + 1 };
            }
            left -= days;
        }
    }
    return hijri(n);
}

/** `d` in the calendar shown. */
export function shownDate(d: Ymd, look: Pick<CalendarLook, 'calendar'>): Ymd {
    switch (look.calendar) {
        case 'gregorian':
            return d;
        case 'hijri':
            return hijri(dayNumber(d));
        case 'umm-al-qura':
            return ummAlQura(dayNumber(d));
    }
}

/** The first day of the shown month `d` lies in, and its length. */
function monthOf(d: Ymd, look: Pick<CalendarLook, 'calendar'>): { first: Ymd; days: number } {
    const { year, month } = shownDate(d, look);
    const inside = (other: Ymd): boolean => {
        const o = shownDate(other, look);
        return o.year === year && o.month === month;
    };
    let first = d;
    while (inside(addDays(first, -1))) first = addDays(first, -1);
    let days = 1;
    while (inside(addDays(first, days))) days += 1;
    return { first, days };
}

/** The same day `n` months on (the month's last day when it has no such day). */
export function addMonths(d: Ymd, n: number, look: Pick<CalendarLook, 'calendar'>): Ymd {
    const wanted = shownDate(d, look).day;
    let month = monthOf(d, look);
    for (let i = 0; i < Math.abs(n); i += 1) {
        month = monthOf(addDays(month.first, n > 0 ? month.days : -1), look);
    }
    return addDays(month.first, Math.min(wanted, month.days) - 1);
}

function locale(language: string): string | undefined {
    try {
        return language === '' ? undefined : Intl.getCanonicalLocales(language)[0];
    } catch {
        return undefined;
    }
}

/** The day a week starts with: 0 = Sunday ... 6 = Saturday. */
export function firstWeekday(language: string): number {
    const l = new Intl.Locale(locale(language) ?? new Intl.DateTimeFormat().resolvedOptions().locale) as
        Intl.Locale & { getWeekInfo?: () => { firstDay: number }; weekInfo?: { firstDay: number } };
    return ((l.getWeekInfo?.() ?? l.weekInfo)?.firstDay ?? 1) % 7;
}

const format = (look: CalendarLook, options: Intl.DateTimeFormatOptions): Intl.DateTimeFormat =>
    new Intl.DateTimeFormat(locale(look.language), {
        ...options,
        calendar: look.calendar === 'gregorian' ? 'gregory' : 'islamic-tbla',
        timeZone: 'UTC',
    });

/** The month around `anchor`, whole weeks. */
export function monthView(anchor: Ymd, look: CalendarLook): MonthView {
    const { first, days } = monthOf(anchor, look);
    const lead = (toDate(first).getUTCDay() - firstWeekday(look.language) + 7) % 7;
    const start = addDays(first, -lead);
    const cells = Math.ceil((lead + days) / 7) * 7;
    const digits = new Intl.NumberFormat(locale(look.language), { useGrouping: false });
    const named = format(look, { dateStyle: 'full' });
    const short = format(look, { weekday: 'narrow' });
    const long = format(look, { weekday: 'long' });
    /* The browser names the month of a day in its middle, whichever of the
       Hijri calendars it counts by. */
    const middle = (date: Ymd): Date => toDate(addDays(date, 15 - shownDate(date, look).day));
    const all = Array.from({ length: cells }, (_, i): DayCell => {
        const date = addDays(start, i);
        const label = digits.format(shownDate(date, look).day);
        const name = named
            .formatToParts(middle(date))
            .map((p) =>
                p.type === 'day'
                    ? label
                    : p.type === 'weekday'
                      ? long.format(toDate(date))
                      : p.value,
            )
            .join('');
        return { date, label, name, inMonth: i >= lead && i < lead + days };
    });
    return {
        title: format(look, { month: 'long', year: 'numeric' }).format(middle(first)),
        weekdays: all.slice(0, 7).map((c) => ({
            short: short.format(toDate(c.date)),
            long: long.format(toDate(c.date)),
        })),
        weeks: Array.from({ length: cells / 7 }, (_, w) => all.slice(w * 7, w * 7 + 7)),
    };
}

/** Where a key takes the marked day; `undefined` for a key that is not one of
 *  the calendar's. `rtl`: the grid runs right to left. */
export function dayAfterKey(
    d: Ymd,
    key: string,
    look: CalendarLook,
    rtl: boolean,
): Ymd | undefined {
    const forward = rtl ? -1 : 1;
    const inWeek = (toDate(d).getUTCDay() - firstWeekday(look.language) + 7) % 7;
    switch (key) {
        case 'ArrowRight':
            return addDays(d, forward);
        case 'ArrowLeft':
            return addDays(d, -forward);
        case 'ArrowDown':
            return addDays(d, 7);
        case 'ArrowUp':
            return addDays(d, -7);
        case 'Home':
            return addDays(d, -inWeek);
        case 'End':
            return addDays(d, 6 - inWeek);
        case 'PageDown':
            return addMonths(d, 1, look);
        case 'PageUp':
            return addMonths(d, -1, look);
        default:
            return undefined;
    }
}
