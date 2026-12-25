import { expect, test, type Page } from '@playwright/test';
import { boot, ribbonTool, settle } from './helpers/editor';
import { at, caret, ink, keys, open, place, sameAfterReopening, spoken, withPictures } from './helpers/arabic';
import { copied } from './helpers/clipboard';
import { pdfPagePieces } from './helpers/pdf-text';
import { docxPackage, REL, sectPr } from './helpers/picture-docx';

/* Issue #1289 - `Page 2 / صفحة 2` at the foot of a left-to-right page: the
 * second number stands on the left of the Arabic word, as in Word. The word
 * says it reads from right to left, the runs of the field say nothing. In the
 * text the same field stands like typed digits, on the word's right. */

test.use({ permissions: ['clipboard-read', 'clipboard-write'] });

const WORD = 'صفحة';

const run = (words: string, marked = false): string =>
    `<w:r>${marked ? '<w:rPr><w:rtl/></w:rPr>' : ''}<w:t xml:space="preserve">${words}</w:t></w:r>`;
const mark = (type: string): string => `<w:r><w:fldChar w:fldCharType="${type}"/></w:r>`;
const field = (code: string, stored: string): string =>
    `${mark('begin')}<w:r><w:instrText xml:space="preserve"> ${code} </w:instrText></w:r>` +
    `${mark('separate')}${run(stored)}${mark('end')}`;
const numbered = (stored: string): string => `${run(`${WORD} `, true)}${field('PAGE', stored)}`;
const newPage = '<w:p><w:r><w:br w:type="page"/></w:r></w:p>';

const file = docxPackage({
    body:
        `<w:p>${run('Report, ')}${numbered('1')}</w:p>${newPage}<w:p>${run('Report, ')}${numbered('2')}</w:p>` +
        sectPr(1440, '<w:footerReference w:type="default" r:id="rId9"/>'),
    docRels: [['rId9', `${REL}footer`, 'footer1.xml']],
    parts: [
        {
            name: 'word/footer1.xml',
            type: 'application/vnd.openxmlformats-officedocument.wordprocessingml.footer+xml',
            xml:
                '<w:ftr xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main">' +
                `<w:p>${run('Page ')}${field('PAGE', '1')}${run(' / ')}${numbered('1')}</w:p></w:ftr>`,
        },
    ],
});

/** The footer of page 1 as it is read. */
const FOOTER = `Page 1 / ${WORD} 1`;

/** The lines of every page of the exported PDF, each from left to right, `W`
 *  the Arabic word. */
async function printed(page: Page): Promise<string[][]> {
    await settle(page);
    const bytes = await page.evaluate(async () => {
        const evt = await (window as any).__dispatch({ type: 'EXPORT_PDF', conformance: 'Plain' });
        if (evt.type !== 'PDF_EXPORTED') throw new Error(JSON.stringify(evt));
        return Array.from(evt.bytes as Uint8Array);
    });
    const tidy = (text: string): string =>
        text
            .replace(/[\u0600-\u06ff\ufb50-\ufdff\ufe70-\ufeff]+/g, 'W')
            .replace(/\s+/g, ' ')
            .trim();
    return pdfPagePieces(Buffer.from(bytes)).map((pieces) =>
        pieces
            .join('')
            .split('\n')
            .map(tidy)
            .filter((text) => text !== ''),
    );
}

/** Into the footer of page 1, the caret in front of its first letter. */
async function intoTheFooter(page: Page): Promise<void> {
    await keys(page, 'Control+Home');
    await (await ribbonTool(page, 'Insert', 'Edit header')).click();
    await (await ribbonTool(page, 'Header & Footer', 'Edit footer')).click();
    await expect(page.locator('.story-band--footer')).toHaveCount(1);
    await keys(page, 'Home');
}

/** Where the caret stands as Right is pressed, from the start of the line to
 *  its end. */
async function stops(page: Page): Promise<number[]> {
    const xs = [(await caret(page))!.x];
    for (;;) {
        await keys(page, 'ArrowRight');
        const { x } = (await caret(page))!;
        if (x === xs.at(-1)) return xs;
        xs.push(x);
        expect(xs.length).toBeLessThan(40);
    }
}

test('the number of the footer stands on the left of its Arabic word, that of the text on the right', async ({
    page,
}) => {
    test.setTimeout(120_000);
    await withPictures(page);
    await boot(page);
    await open(page, file);

    const words = `Report, ${WORD} 1`;
    const [latin, word, digit] = [
        await place(page, 0, words, 'Report,'),
        await place(page, 0, words, WORD),
        await place(page, 0, words, '1'),
    ];
    expect(latin.right).toBeLessThan(word.left);
    expect(word.right).toBeLessThanOrEqual(digit.left);

    /* Every page prints its own number, in the text and at its foot. */
    expect(await printed(page)).toEqual([
        ['Report, W1', 'Page 1 / 1 W'],
        ['Report, W2', 'Page 2 / 2 W'],
    ]);

    /* The two numbers of the footer are painted, the same digit twice: between
    the caret's places around them, `Page |1| / |1| `. */
    const [here, there] = [FOOTER.indexOf('1'), FOOTER.lastIndexOf('1')];
    await intoTheFooter(page);
    const { y, h } = (await caret(page))!;
    const xs = await stops(page);
    expect(xs.length).toBe(FOOTER.length + 1);
    const painted = async (n: number): Promise<number[]> => {
        const box = { left: xs[n]!, right: xs[n + 1]!, top: y, bottom: y + h };
        return (await ink(page, box)).map((shape) => shape.black);
    };
    const [first, second] = [await painted(here), await painted(there)];
    expect(first).toHaveLength(1);
    expect(second).toHaveLength(1);
    expect(Math.abs(first[0]! - second[0]!)).toBeLessThan(first[0]! / 3);

    await keys(page, 'Escape');
    await sameAfterReopening(page);
});

test('the arrows, the clipboard and a screen reader read the word, then its number', async ({
    page,
}) => {
    test.setTimeout(120_000);
    await boot(page);
    await page.evaluate(() => {
        (window as any).__engineClient.subscribe((e: any) => {
            if (e.type === 'SELECTION_CHANGED') (window as any).__range = e.range;
        });
    });
    await open(page, file);
    await intoTheFooter(page);
    expect(await spoken(page)).toContain(`ltr: ${FOOTER}`);

    /* Every press of Right leads one letter on: to the left through the Arabic
    word, to the right through its number. */
    const xs = await stops(page);
    expect(xs.length).toBe(FOOTER.length + 1);
    const ways = xs.slice(1).map((x, i) => (x > xs[i]! ? '>' : '<'));
    expect(ways.join('')).toBe('>>>>>>>>><<<<<>');

    await keys(page, 'Home');
    await keys(page, 'Shift+End');
    expect(await at(page, FOOTER)).toBe(`[${FOOTER}]`);
    const clip = await copied(page, () => page.keyboard.press('Control+c'));
    expect(clip['text/plain']).toBe(FOOTER);
});

test('a person adds to the footer: the number stays beside its word', async ({ page }) => {
    test.setTimeout(120_000);
    await boot(page);
    await open(page, file);
    await intoTheFooter(page);
    const feet = async (): Promise<string[]> => (await printed(page)).map((lines) => lines.at(-1)!);
    await keys(page, 'End');
    await page.keyboard.type(' x');
    expect(await feet()).toEqual(['Page 1 / 1 W x', 'Page 2 / 2 W x']);
    await keys(page, 'Control+z');
    expect(await feet()).toEqual(['Page 1 / 1 W', 'Page 2 / 2 W']);
});
