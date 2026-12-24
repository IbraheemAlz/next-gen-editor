import { describe, expect, it } from 'vitest';
import { keepBack, wholeCopy } from './own-copy';

describe('what a copy keeps back (issue #914)', () => {
    it('is only named on the clipboard, and pasted here', () => {
        const out = keepBack('<p dir="rtl">one</p>', '<p>one<span>SECRET</span></p>');
        expect(out).toMatch(/^<p data-nge-copy="[0-9a-f-]{36}" dir="rtl">one<\/p>$/);
        /* A browser adds its own around it. */
        const read = `<html><body><!--StartFragment-->${out}<!--EndFragment--></body></html>`;
        expect(wholeCopy(read)).toBe('<p>one<span>SECRET</span></p>');
        /* As often as it is pasted. */
        expect(wholeCopy(out)).toBe('<p>one<span>SECRET</span></p>');
    });

    it('is the last copy that left something out', () => {
        const first = keepBack('<p>a</p>', '<p>a FIRST</p>');
        const second = keepBack('<p>b</p>', '<p>b SECOND</p>');
        expect(wholeCopy(first)).toBe(first);
        expect(wholeCopy(second)).toBe('<p>b SECOND</p>');
    });

    it('is nothing for an ordinary copy and for other markup', () => {
        keepBack('<p>a</p>', '<p>a SECRET</p>');
        expect(keepBack('<p>b</p>', undefined)).toBe('<p>b</p>');
        expect(wholeCopy('<p>b</p>')).toBe('<p>b</p>');
        expect(wholeCopy('<p data-nge-copy="0">b</p>')).toBe('<p data-nge-copy="0">b</p>');
        expect(wholeCopy('text data-nge-copy="1"')).toBe('text data-nge-copy="1"');
    });

    it('is looked for once, whatever a page put on the clipboard', () => {
        const start = process.threadCpuUsage();
        const html = '<'.repeat(100_000);
        expect(wholeCopy(html)).toBe(html);
        /* Linear: about a millisecond. Read to the end from each "<": 10 s. Its own
           work, not the clock: that also shows what else the machine is doing. */
        expect(process.threadCpuUsage(start).user / 1000).toBeLessThan(1000);
    });
});
