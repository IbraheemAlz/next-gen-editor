import { test, expect, type Page } from '@playwright/test';
import { boot, burst, settle } from './helpers/editor';
import { documentXml, storedDocx } from './helpers/docx';
import { press } from './helpers/cells';
import { openDocx, p } from './helpers/tables';

/* Epic #555 row 40 - Down at the end of a text column goes to the top of the
 * next column, not to the next page (and never through the middle of the page
 * from one column into the other). Real keys; the caret on the screen says
 * where it is, a typed letter in which line. */

const LINES = 70;

/** Seventy short lines in two columns: more than one column holds. */
async function open(page: Page, rtl: boolean): Promise<void> {
    await boot(page);
    const mark = rtl ? '<w:bidi/>' : '';
    const line = (i: number): string =>
        rtl
            ? `<w:p><w:pPr>${mark}</w:pPr><w:r><w:rPr><w:rtl/></w:rPr><w:t>سطر ${i}</w:t></w:r></w:p>`
            : p(`line ${i}`);
    const body = Array.from({ length: LINES }, (_, i) => line(i + 1)).join('');
    const columns = `<w:cols w:num="2" w:space="720"/>${mark}`;
    const xml = documentXml(
        `${body}<w:sectPr><w:pgSz w:w="11906" w:h="16838"/>` +
            '<w:pgMar w:top="1440" w:right="1440" w:bottom="1440" w:left="1440" w:header="708" w:footer="708" w:gutter="0"/>' +
            `${columns}</w:sectPr>`,
    );
    await openDocx(page, 'columns.docx', storedDocx(xml));
    await settle(page);
}

const caret = (page: Page): Promise<{ x: number; y: number }> =>
    page.evaluate(() => {
        const r = document.querySelector('.caret')!.getBoundingClientRect();
        const card = document.querySelector('.editor-page[data-page-index="0"]')!;
        const { left, top } = card.getBoundingClientRect();
        return { x: r.left - left, y: r.top - top };
    });

for (const rtl of [false, true]) {
    test(`Down goes on in the next column, ${rtl ? 'right to left' : 'left to right'}`, async ({
        page,
    }) => {
        await open(page, rtl);
        await press(page, 'Control+Home');
        const start = await caret(page);
        /* As far as the caret goes down one column, then the step over. */
        let last = start;
        let steps = 0;
        for (; steps < LINES; steps += 1) {
            await press(page, 'ArrowDown');
            const now = await caret(page);
            if (now.y < last.y) {
                expect(Math.abs(now.y - start.y), 'at the top of the column').toBeLessThan(2);
                expect(Math.sign(now.x - last.x)).toBe(rtl ? -1 : 1);
                expect(Math.abs(now.x - last.x)).toBeGreaterThan(150);
                break;
            }
            expect(now.x).toBeCloseTo(start.x, 0);
            last = now;
        }
        expect(steps, 'both columns are used').toBeLessThan(LINES - 1);
        /* The next line of the text, and back to the one before. */
        await press(page, 'ArrowUp');
        expect((await caret(page)).y).toBeCloseTo(last.y, 0);
        /* All the lines in one go. */
        await press(page, 'Control+Home');
        const down = Array.from({ length: LINES - 1 }, () => ({ key: 'ArrowDown' }));
        const letter = rtl ? 'ن' : 'X';
        await burst(page, [...down, letter]);
        await settle(page);
        const mirror = page.locator('.a11y-mirror');
        await expect(mirror).toContainText(letter + (rtl ? `سطر ${LINES}` : `line ${LINES}`));
        const up = Array.from({ length: LINES - 1 }, () => ({ key: 'ArrowUp' }));
        await burst(page, [{ key: 'Home' }, ...up, letter]);
        await settle(page);
        await expect(mirror).toContainText(letter + (rtl ? 'سطر 1' : 'line 1'));
    });
}
