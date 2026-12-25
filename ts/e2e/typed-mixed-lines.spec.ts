import { expect, test, type Page } from '@playwright/test';
import { boot } from './helpers/editor';
import { keys, open, sameAfterReopening, spoken, type, withPictures, xmlOf } from './helpers/arabic';
import { docxPackage, sectPr } from './helpers/picture-docx';

/* Lines as people write them, Arabic and Latin, numbers and signs together,
 * typed letter by letter into a left-to-right and into a right-to-left
 * paragraph. The browser orders the same text by the rules of Unicode: its
 * letters have to stand in the same order as those of the page. */

const LINES = [
    'الموعد 25/12/2026 الساعة 3:45 PM في المكتب',
    'Meeting on 25/12/2026 at 3:45 PM مع أحمد',
    'من 9:00 حتى 17:30، ثم 18:00',
    'اتصل على +966 50 123 4567 اليوم',
    'Call أحمد on +966 50 123 4567 today',
    'هاتف: 050-123-4567',
    'خصم 50% على $25.99 فقط',
    'A discount of 50% على كل شيء',
    'السعر 1,250.50 ر.س (شامل الضريبة)',
    'شركة (Google) في الرياض',
    'The word (مرحبا) means hello.',
    'قال "Hello World" ثم خرج.',
    'He said "مرحبا" and left.',
    'كتاب «The Sea» جديد',
    'تقنية نظم المعلومات / IT',
    'نعم/ربما أو Yes/No',
    'راسلنا على info@example.com أو زر www.example.com/ar',
    'Mail info@example.com باللغة العربية',
    'أ) ب) ج)',
    '1) البند الثاني',
    'نسخة v2.0.1 متاحة',
    'رقم الطلب #12345 جاهز!',
    '10-15 يوم',
    'س = ص + 5',
    'العمر: ٢٥ سنة، ٣٫٥ متر',
    'أحمد & Sara @ مكة؟',
    'هل تعرف Word؟',
    'أحب Word.',
];

/** Signs that touch a Latin word inside an Arabic line stand on the side of the
 *  Arabic text, in Word for the web and in Google Docs (measured) as by the
 *  rules of Unicode: what the page shows from left to right. */
const SIGNS: [line: string, seen: string][] = [
    ['لغة C++ سهلة', '++C'],
    ['لغة C# و F#', '#C'],
    ['حصل على A+ اليوم', '+A'],
    ['برنامج Word® الجديد', '®Word'],
    ['لغة .NET سهلة', 'NET.'],
];
const ALL = [...LINES, ...SIGNS.map(([line]) => line)];

/** Signs in a row between a number and a word: in Arial and in Times New Roman
 *  a space and a bracket changed places (#1449). */
const ROWS = [
    'مرحبا 123 (abc) عالم!',
    'نسخة 2 [beta] جديدة',
    'سنة 2026 (أولا) ثم 12 [ب]',
    'قال 3 مرات "Yes" ثم خرج',
    'الرمز 9 !? (ok) تم',
];

const paragraph = (rtl: boolean, font?: string): string => {
    const fonts = font ? `<w:rPr><w:rFonts w:ascii="${font}" w:hAnsi="${font}" w:cs="${font}"/></w:rPr>` : '';
    return `<w:p><w:pPr><w:bidi w:val="${rtl ? 1 : 0}"/>${fonts}</w:pPr></w:p>`;
};

/** A document of these empty paragraphs, the lines typed into each, one after
 *  the other with Enter. */
async function write(page: Page, lines: string[], paragraphs: string[]): Promise<void> {
    await withPictures(page);
    await boot(page);
    await open(page, docxPackage({ body: paragraphs.join('') + sectPr(1440) }));
    await keys(page, 'Control+Home');
    for (const n of paragraphs.keys()) {
        if (n > 0) await keys(page, 'ArrowDown');
        await type(page, lines.join('\n'));
    }
}

/** The letters of paragraph `block`, from left to right. */
async function onThePage(page: Page, block: number, text: string): Promise<string> {
    return page.evaluate(
        async ([block, text]) => {
            const bytes = (n: number): number => new TextEncoder().encode(text.slice(0, n)).length;
            const point = (offset: number) => ({
                path: { steps: [{ kind: 'BLOCK', idx: block }] },
                offset,
            });
            const seen = await Promise.all(
                [...text].map(async (letter, i) => {
                    const [from, to] = [point(bytes(i)), point(bytes(i + 1))];
                    const evt = await (window as any).__dispatch({
                        type: 'SET_SELECTION',
                        range: { start: from, end: to },
                        caret: to,
                    });
                    const [rect, more] = evt.rects as { x: number; w: number }[];
                    if (!rect || more) throw new Error(`«${letter}» stands at ${evt.rects.length} places`);
                    return { letter, x: rect.x + rect.w / 2 };
                }),
            );
            return seen
                .sort((a, b) => a.x - b.x)
                .map((s) => s.letter)
                .join('');
        },
        [block, text] as const,
    );
}

/** The letters of `text` from left to right, as the browser orders them. Two
 *  things are Word's own (#852): the numbers of a date change places around the
 *  slash behind Arabic text, and a percent sign stays with its number. */
async function byUnicode(page: Page, text: string, rtl: boolean): Promise<string> {
    return page.evaluate(
        ([text, rtl]) => {
            const RLM = '\u200f';
            let [said, arabic] = ['', false];
            const at: number[] = [];
            [...text].forEach((letter) => {
                if (/\p{L}/u.test(letter)) arabic = /\p{Script=Arabic}/u.test(letter);
                at.push(said.length);
                /* A plus sign does between numbers what Word has the slash do. */
                said += letter === '/' ? '+' : letter;
                if (letter === '%' && arabic) said += RLM;
            });
            const p = document.createElement('p');
            p.dir = rtl ? 'rtl' : 'ltr';
            p.style.cssText = 'position:absolute;top:0;white-space:pre;font:20px serif';
            p.textContent = said;
            document.body.append(p);
            const range = document.createRange();
            const seen = at.map((from, i) => {
                range.setStart(p.firstChild!, from);
                range.setEnd(p.firstChild!, from + 1);
                const { left, right } = range.getBoundingClientRect();
                return { letter: text[i]!, x: (left + right) / 2 };
            });
            p.remove();
            return seen
                .sort((a, b) => a.x - b.x)
                .map((s) => s.letter)
                .join('');
        },
        [text, rtl] as const,
    );
}

/** The lines whose letters stand in another order than in the browser. */
async function misplaced(page: Page, lines: string[], rtl: boolean): Promise<string> {
    const wrong: string[] = [];
    for (const [n, line] of lines.entries()) {
        const [ours, theirs] = [await onThePage(page, n, line), await byUnicode(page, line, rtl)];
        if (ours !== theirs) wrong.push(`${line}\n  page:    ${ours}\n  browser: ${theirs}`);
    }
    return wrong.join('\n');
}

for (const rtl of [false, true]) {
    test(`mixed lines typed into a ${rtl ? 'right-to-left' : 'left-to-right'} paragraph`, async ({ page }) => {
        test.setTimeout(240_000);
        await write(page, ALL, [paragraph(rtl)]);
        const dir = rtl ? 'rtl' : 'ltr';
        expect(await spoken(page)).toEqual(ALL.map((line) => `${dir}: ${line}`));

        expect(await misplaced(page, ALL, rtl)).toBe('');
        for (const [n, [line, seen]] of [...SIGNS.entries()].filter(() => rtl)) {
            expect(await onThePage(page, LINES.length + n, line)).toContain(seen);
        }
        await sameAfterReopening(page);
    });
}

test('rows of signs typed in Arial and in Times New Roman', async ({ page }) => {
    test.setTimeout(240_000);
    const fonts = ['Arial', 'Times New Roman'];
    await write(page, ROWS, fonts.map((font) => paragraph(true, font)));
    const written = await xmlOf(page);
    for (const font of fonts) {
        const runs = written.match(new RegExp(`<w:r>(?:(?!</w:r>).)*"${font}"(?:(?!</w:r>).)*<w:t`, 'gs'));
        expect(runs!.length, font).toBeGreaterThanOrEqual(ROWS.length);
    }
    expect(await misplaced(page, fonts.flatMap(() => ROWS), true)).toBe('');
    await sameAfterReopening(page);
});
