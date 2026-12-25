import { test, expect, type Page } from '@playwright/test';
import { boot, settle } from './helpers/editor';
import { documentXml, storedDocx } from './helpers/docx';
import { press } from './helpers/cells';
import { openDocx, selectionBoxes } from './helpers/tables';

/* Epic #555 row 40 - Up and Down from two columns into the text in one column
 * above and below them, and back: the caret keeps its place on the page. It
 * kept its distance from the edge of the column before: out of the middle of
 * the second column it jumped half a page to the side.
 *
 * Measured in Word for the web on 25 December 2026. Real clicks and keys; the
 * caret on the screen says where it is. */

/** Nearer than this is the same place: a caret stands between two letters, and
 * some Arabic ones are wide. */
const LETTER = 8;

/** A long line, ten in two columns, two long ones below. */
async function open(page: Page, rtl: boolean): Promise<void> {
    await boot(page);
    const bidi = rtl ? '<w:bidi/>' : '';
    const words = rtl ? 'سطر من النص ' : 'some of it all ';
    const line = (n: number, sect = ''): string =>
        `<w:p><w:pPr>${bidi}${sect}</w:pPr><w:r><w:rPr>${rtl ? '<w:rtl/>' : ''}</w:rPr>` +
        `<w:t xml:space="preserve">${words.repeat(n).trim()}</w:t></w:r></w:p>`;
    const sect = (columns: string): string =>
        '<w:sectPr><w:type w:val="continuous"/><w:pgSz w:w="11906" w:h="16838"/>' +
        '<w:pgMar w:top="1440" w:right="1440" w:bottom="1440" w:left="1440" w:header="708" w:footer="708" w:gutter="0"/>' +
        `${columns}${bidi}</w:sectPr>`;
    const xml = documentXml(
        [
            line(6, sect('')),
            ...Array.from({ length: 9 }, () => line(2)),
            line(2, sect('<w:cols w:num="2" w:space="720"/>')),
            line(6),
            line(6),
            sect(''),
        ].join(''),
    );
    await openDocx(page, 'newsletter.docx', storedDocx(xml));
    await settle(page);
}

interface Place {
    x: number;
    y: number;
}

/** The caret, from the corner of the page. */
const caret = (page: Page): Promise<Place> =>
    page.evaluate(() => {
        const r = document.querySelector('.caret')!.getBoundingClientRect();
        const card = document.querySelector('.editor-page[data-page-index="0"]')!;
        const { left, top } = card.getBoundingClientRect();
        return { x: r.left - left, y: r.top + r.height / 2 - top };
    });

/** Click on the page and say where the caret is then. */
async function clickAt(page: Page, x: number, y: number): Promise<Place> {
    await page.locator('.editor-page[data-page-index="0"]').click({ position: { x, y } });
    await settle(page);
    return caret(page);
}

async function pressTo(page: Page, key: string, times = 1): Promise<Place> {
    for (let i = 0; i < times; i += 1) await press(page, key);
    return caret(page);
}

/** Where the lines are: the title, the first and the last line of both columns
 * and the text below. `edge` is where a line begins. */
async function lines(page: Page): Promise<Record<'title' | 'first' | 'second' | 'last' | 'below', Place>> {
    const title = await pressTo(page, 'Control+Home');
    const first = await pressTo(page, 'ArrowDown');
    const second = await pressTo(page, 'ArrowDown', 5);
    const last = await pressTo(page, 'ArrowDown', 4);
    const below = await pressTo(page, 'ArrowDown');
    return { title, first, second, last, below };
}

for (const rtl of [false, true]) {
    test(`Up and Down keep their place between columns and the text around them, ${
        rtl ? 'right to left' : 'left to right'
    }`, async ({ page }) => {
        await open(page, rtl);
        const at = await lines(page);
        expect(Math.abs(at.second.y - at.first.y), 'two columns side by side').toBeLessThan(2);
        const apart = at.second.x - at.first.x;
        expect(Math.sign(apart)).toBe(rtl ? -1 : 1);
        expect(at.below.y).toBeGreaterThan(at.last.y + 5);
        const into = rtl ? -100 : 100;

        /* The second column, out of its middle: straight down and up again. */
        const inSecond = await clickAt(page, at.last.x + into, at.last.y);
        expect(Math.abs(inSecond.x - at.last.x - into)).toBeLessThan(LETTER);
        const under = await pressTo(page, 'ArrowDown');
        expect(Math.abs(under.y - at.below.y)).toBeLessThan(2);
        expect(Math.abs(under.x - inSecond.x), 'straight down').toBeLessThan(LETTER);
        const again = await pressTo(page, 'ArrowUp');
        expect(Math.abs(again.y - at.last.y)).toBeLessThan(2);
        expect(Math.abs(again.x - inSecond.x), 'straight up').toBeLessThan(LETTER);

        /* The first column and the title over it. */
        const inFirst = await clickAt(page, at.first.x + into, at.first.y);
        const over = await pressTo(page, 'ArrowUp');
        expect(Math.abs(over.y - at.title.y)).toBeLessThan(2);
        expect(Math.abs(over.x - inFirst.x), 'straight up').toBeLessThan(LETTER);

        /* Below the FIRST column: the second does not reach there, so the caret
         * is as far behind its edge; Down again leads straight down. */
        const below = await clickAt(page, at.first.x + into, at.below.y);
        const beside = await pressTo(page, 'ArrowUp');
        expect(Math.abs(beside.y - at.last.y)).toBeLessThan(2);
        expect(Math.abs(beside.x - below.x - apart), 'as far into it').toBeLessThan(LETTER);
        const down = await pressTo(page, 'ArrowDown');
        expect(Math.abs(down.x - beside.x), 'straight down').toBeLessThan(LETTER);

        /* Shift: the end of the selection goes to the same places. */
        await clickAt(page, at.last.x + into, at.last.y);
        await press(page, 'Shift+ArrowDown');
        const [, selected] = await selectionBoxes(page, 2);
        const card = (await page.locator('.editor-page[data-page-index="0"]').boundingBox())!;
        const end = selected!.x + (rtl ? 0 : selected!.w) - card.x;
        expect(selected!.y - card.y).toBeGreaterThan(at.last.y);
        expect(Math.abs(end - inSecond.x), 'selected straight down').toBeLessThan(LETTER);
    });
}
