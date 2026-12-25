import { createEffect, createRoot } from 'solid-js';
import { afterEach, describe, expect, it, vi } from 'vitest';
import { ARABIC } from './arabic';
import {
    interfaceDirection,
    interfaceLocale,
    setInterfaceLanguage,
    t,
    tEngine,
    tError,
    tn,
    tParts,
} from './i18n';

/** Words of this test only, beside the real ones. */
Object.assign(ARABIC, {
    'test {name} is open': 'الملف {name} مفتوح',
    '{n} test pages': {
        zero: 'بلا صفحات',
        one: 'صفحة واحدة',
        two: 'صفحتان',
        few: '{n} صفحات',
        many: '{n} صفحة',
        other: '{n} من الصفحات',
    },
});

const LEFT = '\u2068';
const RIGHT = '\u2069';

describe('the words of the interface (issue #454)', () => {
    afterEach(() => setInterfaceLanguage('en'));

    it('is English as it is written until somebody chooses', () => {
        expect(t('Settings')).toBe('Settings');
        expect(t('test {name} is open', { name: 'a.docx' })).toBe('test a.docx is open');
        expect(tn(1, '1 test page', '{n} test pages')).toBe('1 test page');
        expect(tn(0, '1 test page', '{n} test pages')).toBe('0 test pages');
        expect(tn(1234, 'one', '{n} test pages', { n: '1,234' })).toBe('1,234 test pages');
        expect(interfaceDirection()).toBe('ltr');
    });

    it('finds the Arabic by the English, and shows the English where there is none', () => {
        setInterfaceLanguage('ar');
        expect(t('Settings')).toBe('الإعدادات');
        expect(t('A control nobody has translated')).toBe('A control nobody has translated');
        expect(t('No {thing} yet', { thing: 'word' })).toBe('No word yet');
        expect(interfaceDirection()).toBe('rtl');
    });

    it('says a number in the six forms of Arabic', () => {
        setInterfaceLanguage('ar');
        const pages = (n: number): string => tn(n, '1 test page', '{n} test pages');
        expect([0, 1, 2, 3, 10, 11, 99, 100, 103].map(pages)).toEqual([
            'بلا صفحات',
            'صفحة واحدة',
            'صفحتان',
            '3 صفحات',
            '10 صفحات',
            '11 صفحة',
            '99 صفحة',
            '100 من الصفحات',
            '103 صفحات',
        ]);
        expect(tn(2, '1 thing', '{n} things')).toBe('2 things');
    });

    it('keeps a value of another direction together', () => {
        setInterfaceLanguage('ar');
        const open = (name: string | number): string => t('test {name} is open', { name });
        expect(open('report 2.docx')).toBe(`الملف ${LEFT}report 2.docx${RIGHT} مفتوح`);
        expect(open(-3)).toBe(`الملف ${LEFT}-3${RIGHT} مفتوح`);
        expect(open('تقرير')).toBe('الملف تقرير مفتوح');
        expect(open('1,234.5')).toBe('الملف 1,234.5 مفتوح');
    });

    it('draws a sentence around its elements', () => {
        const name = { element: 'bdi' } as never;
        expect(tParts('test {name} is open', { name })).toEqual(['test ', name, ' is open']);
        setInterfaceLanguage('ar');
        expect(tParts('test {name} is open', { name })).toEqual(['الملف ', name, ' مفتوح']);
    });

    it('is redrawn by a switch', () => {
        createRoot((dispose) => {
            const shown: string[] = [];
            createEffect(() => shown.push(t('Settings')));
            queueMicrotask(() => {
                setInterfaceLanguage('ar');
                expect(shown).toEqual(['Settings', 'الإعدادات']);
                dispose();
            });
        });
    });

    it('understands what the engine says', () => {
        const said = 'Table inserted, 3 rows by 4 columns';
        expect(tEngine(said)).toBe(said);
        setInterfaceLanguage('ar');
        expect(tEngine('Row inserted')).toBe('تم إدراج صف');
        expect(tEngine(said)).toBe('تم إدراج جدول، عدد الصفوف 3 وعدد الأعمدة 4');
        expect(tEngine('2 pictures inserted')).toBe('تم إدراج صورتين');
        expect(tEngine('Something new')).toBe('Something new');
    });

    it('translates what the engine put into its sentence, but not a name', () => {
        setInterfaceLanguage('ar');
        expect(tEngine('Table style Grid Table 4 Accent 1')).toBe(
            'نمط الجدول: جدول شبكة 4، تمييز 1',
        );
        expect(
            tEngine('This document is protected (comments only): only comments can be added.'),
        ).toBe('هذا المستند محمي (التعليقات فقط): لا يمكن سوى إضافة تعليقات.');
        expect(tEngine('Bookmark Table deleted')).toBe(
            `تم حذف الإشارة المرجعية ${LEFT}Table${RIGHT}`,
        );
        /* A heading of the user's own that only begins like Word's. */
        expect(tEngine('Heading of mine')).toBe('Heading of mine');
        /* The style every link brings into the list of styles. */
        expect(tEngine('Hyperlink')).toBe('ارتباط تشعبي');
    });

    it('leaves out the command in front of an error it has words for', () => {
        const error = 'OpenDocument: the password is incorrect';
        expect(tError(error)).toBe(error);
        setInterfaceLanguage('ar');
        expect(tError(error)).toBe('كلمة المرور غير صحيحة');
        expect(tError('OpenDocument: something new')).toBe('OpenDocument: something new');
    });

    it('formats with Latin digits and the Gregorian calendar', () => {
        expect(interfaceLocale()).toBeUndefined();
        setInterfaceLanguage('ar');
        vi.stubGlobal('navigator', { languages: ['fr', 'ar-SA'] });
        const date = new Date(2026, 11, 24).toLocaleDateString(interfaceLocale(), {
            dateStyle: 'long',
        });
        expect(date).toBe('24 ديسمبر 2026');
    });
});
