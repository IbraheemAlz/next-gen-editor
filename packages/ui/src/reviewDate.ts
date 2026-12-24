import { interfaceLocale } from '@nge/core';

/**
 * When a comment was written or a change was made, as the file says it.
 *
 * Word writes the clock its author looks at and puts a "Z" behind it (issue
 * #1201), so the hours are shown as they stand, wherever the reader is: a
 * comment of 10:57 AM reads 10:57 AM. What this editor wrote before 2026-12-24
 * was the time in UTC, with milliseconds, which no Word writes: that is shown
 * on the reader's clock.
 *
 * A file may name no date (Word 97 does not), and then there is nothing to
 * show (issue #1211). What is no date stands as the file has it.
 */
export function reviewDate(iso: string, options: Intl.DateTimeFormatOptions): string {
    const ours = /\.\d{3}Z$/.test(iso);
    const at = new Date(ours ? iso : iso.replace(/(?:Z|[+-]\d\d:\d\d)$/, ''));
    return Number.isNaN(at.getTime()) ? iso : at.toLocaleString(interfaceLocale(), options);
}
