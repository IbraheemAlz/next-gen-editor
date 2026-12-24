/**
 * controlCalendar - issue #862: the month a date control's calendar shows.
 *
 * Days travel as Gregorian year / month / day, the way `SET_CONTROL_VALUE`
 * takes them; only what is SHOWN is in the control's own calendar and
 * language. The Hijri calendar is the tabular one (`islamic-tbla`), which is
 * what Word writes and what the engine computes
 * (`engine::control_date::hijri_from_gregorian`).
 *
 * DOM-free: unit-tested in `controlCalendar.test.ts`.
 */

export interface Ymd {
    year: number;
    /** 1-12. */
    month: number;
    day: number;
}

export interface CalendarLook {
    hijri: boolean;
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

const HIJRI = new Intl.DateTimeFormat('en-u-ca-islamic-tbla-nu-latn', {
    timeZone: 'UTC',
    year: 'numeric',
    month: 'numeric',
    day: 'numeric',
});

/** `d` in the calendar shown. */
export function shownDate(d: Ymd, hijri: boolean): Ymd {
    if (!hijri) return d;
    const out: Ymd = { year: 0, month: 0, day: 0 };
    for (const p of HIJRI.formatToParts(toDate(d))) {
        if (p.type === 'year' || p.type === 'month' || p.type === 'day') {
            out[p.type] = Number(p.value);
        }
    }
    return out;
}

/** The first day of the shown month `d` lies in, and its length. */
function monthOf(d: Ymd, hijri: boolean): { first: Ymd; days: number } {
    const first = addDays(d, 1 - shownDate(d, hijri).day);
    /* Day 29 exists in every month of both calendars. */
    let days = 28;
    while (shownDate(addDays(first, days), hijri).day !== 1) days += 1;
    return { first, days };
}

/** The same day `n` months on (the month's last day when it has no such day). */
export function addMonths(d: Ymd, n: number, hijri: boolean): Ymd {
    const wanted = shownDate(d, hijri).day;
    let month = monthOf(d, hijri);
    for (let i = 0; i < Math.abs(n); i += 1) {
        month = monthOf(addDays(month.first, n > 0 ? month.days : -1), hijri);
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
        calendar: look.hijri ? 'islamic-tbla' : 'gregory',
        timeZone: 'UTC',
    });

/** The month around `anchor`, whole weeks. */
export function monthView(anchor: Ymd, look: CalendarLook): MonthView {
    const { first, days } = monthOf(anchor, look.hijri);
    const lead = (toDate(first).getUTCDay() - firstWeekday(look.language) + 7) % 7;
    const start = addDays(first, -lead);
    const cells = Math.ceil((lead + days) / 7) * 7;
    const digits = new Intl.NumberFormat(locale(look.language), { useGrouping: false });
    const named = format(look, { dateStyle: 'full' });
    const all = Array.from({ length: cells }, (_, i): DayCell => {
        const date = addDays(start, i);
        return {
            date,
            label: digits.format(shownDate(date, look.hijri).day),
            name: named.format(toDate(date)),
            inMonth: i >= lead && i < lead + days,
        };
    });
    const short = format(look, { weekday: 'narrow' });
    const long = format(look, { weekday: 'long' });
    return {
        title: format(look, { month: 'long', year: 'numeric' }).format(toDate(first)),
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
            return addMonths(d, 1, look.hijri);
        case 'PageUp':
            return addMonths(d, -1, look.hijri);
        default:
            return undefined;
    }
}
