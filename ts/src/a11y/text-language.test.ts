import { describe, expect, it } from 'vitest';
import { byLanguage } from './text-language';

const runs = (text: string) => byLanguage(text).map((run) => [run.lang, run.text]);

describe('the language of a text, by its letters (issue #1324)', () => {
    it('is one for text in one script', () => {
        expect(runs('Hello, world 12')).toEqual([['en', 'Hello, world 12']]);
        expect(runs('مرحبًا بالعالم، 12')).toEqual([['ar', 'مرحبًا بالعالم، 12']]);
        expect(runs('Größe, naïve')).toEqual([['en', 'Größe, naïve']]);
    });

    it('is not said of numbers and signs', () => {
        expect(runs('12.5 % - (3)')).toEqual([[undefined, '12.5 % - (3)']]);
        expect(runs('')).toEqual([]);
    });

    it('changes at the first letter of the other script', () => {
        expect(runs('1. افتح ملف report.docx ثم احفظه')).toEqual([
            ['ar', '1. افتح ملف '],
            ['en', 'report.docx '],
            ['ar', 'ثم احفظه'],
        ]);
    });

    it('loses nothing', () => {
        for (const text of ['a ب c 1 د!', '٣ ا\u200Fb', '😀 مرحبا hi 😀', '한국어 مرحبا abc']) {
            expect(byLanguage(text).map((run) => run.text).join('')).toBe(text);
        }
    });
});
