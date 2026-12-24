import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { reviewDate } from './reviewDate';

/* Node reads `TZ` at every date, so each test stands where it says. */
const at = (zone: string) => vi.stubEnv('TZ', zone);
const day: Intl.DateTimeFormatOptions = { month: 'short', day: 'numeric', year: 'numeric' };
const time: Intl.DateTimeFormatOptions = { dateStyle: 'medium', timeStyle: 'short' };

describe('the date of a comment or a tracked change (#1201)', () => {
    beforeEach(() => {
        const local = Date.prototype.toLocaleString;
        vi.spyOn(Date.prototype, 'toLocaleString').mockImplementation(function (
            this: Date,
            _locale,
            options,
        ) {
            return local.call(this, 'en-US', options).replace(/\s/g, ' ');
        });
    });
    afterEach(() => {
        vi.restoreAllMocks();
        vi.unstubAllEnvs();
    });

    for (const zone of ['Asia/Riyadh', 'UTC', 'America/Los_Angeles']) {
        it(`is the hour that stands in the file, read in ${zone}`, () => {
            at(zone);
            expect(reviewDate('2021-05-20T10:57:00Z', time)).toBe('May 20, 2021, 10:57 AM');
            expect(reviewDate('2026-12-24T22:00:00Z', day)).toBe('Dec 24, 2026');
            expect(reviewDate('2026-12-24T01:00:00Z', day)).toBe('Dec 24, 2026');
            /* Other programs: an offset, or nothing behind the hour. */
            expect(reviewDate('2021-05-20T10:57:00+03:00', time)).toBe('May 20, 2021, 10:57 AM');
            expect(reviewDate('2021-05-20T10:57:00', time)).toBe('May 20, 2021, 10:57 AM');
        });
    }

    it('is on the clock of the reader when this editor wrote it in UTC', () => {
        at('Asia/Riyadh');
        expect(reviewDate('2026-12-24T22:00:00.345Z', time)).toBe('Dec 25, 2026, 1:00 AM');
        at('UTC');
        expect(reviewDate('2026-12-24T22:00:00.345Z', time)).toBe('Dec 24, 2026, 10:00 PM');
    });

    it('is nothing where the file names none (#1211), and stands where it is none', () => {
        expect(reviewDate('', day)).toBe('');
        expect(reviewDate('last week', day)).toBe('last week');
    });
});
