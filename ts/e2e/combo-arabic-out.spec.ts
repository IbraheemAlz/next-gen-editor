import { expect, test, type Page } from '@playwright/test';
import { ribbonTool, settle } from './helpers/editor';
import { downloaded, openFile } from './helpers/files';
import { pdfPagePieces } from './helpers/pdf-text';
import { printedPdf, recordPrints } from './helpers/print';
import { blank, file, keys, spoken, type } from './helpers/arabic';
import { pickTableSize } from './helpers/tables';

/* An Arabic document from the first word to the printed page, part 8: the PDF,
 * the printer, a text file, a web page, and the editor after a crash. */

test.beforeEach(() => {
    test.setTimeout(180_000);
});

const LINES = ['التقرير السنوي', 'زار الفريق شركة Microsoft يوم 24/12/2026 (الخميس)، وكَتَبَ «ملخصًا».'];
const NOTE = 'المصدر: كتاب الإحصاء، ص 25.';
const CELLS = ['البند', 'السعر', 'خبز', '1,250 ريال'];
const HEADER = 'سري للغاية';

/** A page with all its parts: a header, two lines, a note and a table. */
async function report(page: Page): Promise<void> {
    await blank(page);
    await type(page, LINES.join('\n'));
    await (await ribbonTool(page, 'References', 'Insert footnote')).click();
    await settle(page);
    await type(page, NOTE);
    await keys(page, 'Escape', 'Control+End');
    await pickTableSize(page, 2, 2);
    for (const [i, word] of CELLS.entries()) {
        if (i > 0) await keys(page, 'Tab');
        await type(page, word);
    }
    await (await ribbonTool(page, 'Insert', 'Edit header')).click();
    await settle(page);
    await type(page, HEADER);
    await keys(page, 'Escape');
}

const exported = (page: Page, ...entries: string[]): Promise<{ name: string; bytes: Buffer }> =>
    downloaded(page, async () => {
        await page.locator('.nge-fm__trigger').click();
        for (const entry of ['Export', ...entries]) {
            await page.locator('.nge-fm__item').filter({ hasText: entry }).last().click();
        }
    });

/** The lines of a one-page PDF as one reads them. Their pieces stand from left
 *  to right as on the page: a line of Arabic is read from the last one to the
 *  first, a Latin word or a number in it the other way round. */
function read(pdf: Buffer): string[] {
    const pages = pdfPagePieces(pdf);
    expect(pages).toHaveLength(1);
    return pages[0]!
        .join('')
        .split('\n')
        .map((line) =>
            [...line]
                .reverse()
                .join('')
                .replace(/[A-Za-z0-9][A-Za-z0-9,]*/g, (word) => [...word].reverse().join('')),
        );
}

test('the PDF, the print, a text file and a web page hold every line in the order one reads it', async ({
    page,
}) => {
    await recordPrints(page);
    await report(page);
    const lines = read((await exported(page, 'PDF…', 'PDF/A-2u')).bytes);
    for (const line of [HEADER, ...LINES, NOTE, ...CELLS]) {
        expect(lines).toContainEqual(expect.stringContaining(line));
    }
    await page.locator('.nge-fm__trigger').click();
    await page.getByRole('menuitem', { name: /^Print/ }).click();
    await expect.poll(() => page.evaluate(() => window.__prints.frames.length)).toBe(1);
    expect(read((await printedPdf(page)).bytes)).toEqual(lines);

    const text = await exported(page, 'Plain Text');
    const html = await exported(page, 'HTML');
    const rows = [CELLS.slice(0, 2).join('\t'), CELLS.slice(2).join('\t')];
    expect(text.bytes.toString('utf8').split('\n')).toEqual(expect.arrayContaining([LINES[0], ...rows]));
    /* Opened again; every Arabic line runs from the right. (A text file leaves
       the note out, #1091.) */
    const words = async (): Promise<string[]> => {
        const now = await spoken(page);
        expect(now.filter((l) => /[\u0621-\u064a]/.test(l) && !l.startsWith('rtl: '))).toEqual([]);
        return now.map((l) => l.slice(5));
    };
    await openFile(page, { name: 'a.txt', mimeType: 'text/plain', buffer: text.bytes });
    expect(await words()).toEqual(expect.arrayContaining([LINES[0], ...rows]));
    await openFile(page, { name: 'a.html', mimeType: 'text/html', buffer: html.bytes });
    expect(await words()).toEqual(expect.arrayContaining([HEADER, LINES[0], NOTE, ...CELLS]));
});

test('after a crash the document is what it was, and one writes on; New starts empty', async ({
    page,
}) => {
    await report(page);
    const before = await file(page);
    const words = await spoken(page);
    await page.evaluate(() => (window as any).__engineClient.forceTrap());
    await page.waitForFunction(() => (window as any).__recovered === true);
    await settle(page);
    expect(await spoken(page)).toEqual(words);
    expect(await file(page)).toEqual(before);
    await keys(page, 'Control+Home', 'End');
    await type(page, ' ٢٠٢٦');
    expect((await spoken(page))[0]).toBe(`rtl: ${LINES[0]} ٢٠٢٦`);

    await page.locator('.nge-fm__trigger').click();
    await page.getByRole('menuitem', { name: /^New/ }).click();
    await page.getByRole('button', { name: 'Don’t save' }).click();
    await expect.poll(() => spoken(page)).toEqual(['ltr: ']);
    await type(page, 'مرحبا');
    expect(await spoken(page)).toEqual(['rtl: مرحبا']);
});
