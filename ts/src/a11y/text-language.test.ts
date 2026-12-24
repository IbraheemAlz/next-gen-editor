import { describe, expect, it } from 'vitest';
import { byLanguage, languageOf, languageOfParagraph } from './text-language';

const runs = (text: string, ...named: string[]) =>
    byLanguage(text, named).map((run) => [run.lang, run.text]);
const paragraph = (text: string, rtl: boolean, ...named: string[]) =>
    languageOfParagraph(byLanguage(text, named), rtl);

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

    it('is that of the first letter for a name', () => {
        expect(languageOf('(3) Footnote ملف')).toBe('en');
        expect(languageOf('1. ملف Word')).toBe('ar');
        expect(languageOf('12 %')).toBeUndefined();
    });

    it('is Arabic for a right-to-left paragraph, unless its letters are Latin', () => {
        expect(paragraph('Word هو برنامج', true)).toBe('ar');
        expect(paragraph('2026/12/24', true)).toBe('ar');
        expect(paragraph('', true)).toBe('ar');
        expect(paragraph('Contents', true)).toBe('en');
        expect(paragraph('Word هو برنامج', false)).toBe('en');
        expect(paragraph('هو برنامج Word', false)).toBe('ar');
        expect(paragraph('', false)).toBeUndefined();
    });

    it('is not Arabic for a right-to-left paragraph in another script', () => {
        expect(paragraph('Word שלום עולם', true)).toBe('he');
        expect(paragraph('ދިވެހި', true)).toBe('dv');
        /* No voice is known for it. */
        expect(paragraph('ߒߞߏ', true)).toBeUndefined();
    });
});

describe('the language of other scripts (issue #1362)', () => {
    it('is the one most text in them is in', () => {
        expect(runs('Αθήνα and Москва')).toEqual([
            ['el', 'Αθήνα '],
            ['en', 'and '],
            ['ru', 'Москва'],
        ]);
        expect(runs('สวัสดี')[0]?.[0]).toBe('th');
        expect(runs('नमस्ते')[0]?.[0]).toBe('hi');
    });

    it('is one for the scripts of Japanese and of Korean', () => {
        expect(runs('日本語のテキスト')).toEqual([['ja', '日本語のテキスト']]);
        expect(runs('漢字 한국어')).toEqual([['ko', '漢字 한국어']]);
        expect(runs('中文')).toEqual([['zh', '中文']]);
    });
});

describe('the language the document names (issue #1362)', () => {
    it('is that of the letters it is written in', () => {
        expect(runs('Größe', 'de-DE')).toEqual([['de', 'Größe']]);
        expect(runs('le mot كلمة est', 'fr-FR')).toEqual([
            ['fr', 'le mot '],
            ['ar', 'كلمة '],
            ['fr', 'est'],
        ]);
        expect(runs('سلام Paris', 'fr-FR', 'fa-IR')).toEqual([
            ['fa', 'سلام '],
            ['fr', 'Paris'],
        ]);
        expect(runs('Київ', 'uk-UA')).toEqual([['uk', 'Київ']]);
        expect(runs('漢字', 'ja-JP')).toEqual([['ja', '漢字']]);
    });

    it('says nothing of other letters, and nothing when it is none', () => {
        expect(runs('Word', 'ar-SA')).toEqual([['en', 'Word']]);
        expect(runs('مرحبا', 'en-US')).toEqual([['ar', 'مرحبا']]);
        expect(runs('Word', 'ru-RU')).toEqual([['en', 'Word']]);
        expect(runs('Word', 'x', 'fr-')).toEqual([['en', 'Word']]);
        expect(runs('12 %', 'fr-FR')).toEqual([[undefined, '12 %']]);
    });

    it('keeps the region that is not the usual one', () => {
        expect(runs('Oui', 'fr-CA')).toEqual([['fr-CA', 'Oui']]);
        expect(runs('中文', 'zh-TW')).toEqual([['zh-TW', '中文']]);
    });

    it('is that of a name and of a paragraph', () => {
        expect(languageOf('Un chat', ['fr-FR'])).toBe('fr');
        expect(paragraph('Bonjour', false, 'fr-FR')).toBe('fr');
        expect(paragraph('Word یک برنامه است', true, 'fa-IR')).toBe('fa');
        /* The digits of Persian are no letters of Arabic. */
        expect(runs('۱۴۰۳')).toEqual([[undefined, '۱۴۰۳']]);
    });
});
