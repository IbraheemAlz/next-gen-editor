import { test, expect } from '@playwright/test';
import { para, run } from './helpers/combo';
import { documentXml, storedDocx } from './helpers/docx';
import { boot, ribbonTool, settle } from './helpers/editor';
import { openDocx } from './helpers/tables';

/* The marks of the ruler: each key made it throw all of them away and build
 * them again, nearly everything the page did for that key. */

test('typing leaves the marks of the ruler alone, another direction draws them anew', async ({
    page,
}) => {
    await boot(page);
    await page.locator('.editor-page').first().click({ position: { x: 40, y: 40 } });
    await settle(page);
    const marks = await page.locator('.nge-ruler__tick').elementHandles();
    expect(marks.length).toBeGreaterThan(50);
    const numbers = page.locator('.nge-ruler__tick-label');
    await expect(numbers.first()).toHaveText('1');

    await page.keyboard.type('abc');
    await page.keyboard.press('Enter');
    await settle(page);
    const kept = await Promise.all(marks.map((mark) => mark.evaluate((el) => el.isConnected)));
    expect(kept.filter((is) => is)).toHaveLength(marks.length);

    /* The paragraph starts at the right now: the numbers go down from the left. */
    await (await ribbonTool(page, 'Home', 'Right to left')).click();
    await settle(page);
    await expect(numbers.first()).toHaveText('6');
});

/* Issue #1313 - they stood on whole inches of the paper, and were only worded
 * from the text: a quarter of an inch beside the inches they named on A4. */
test('a number stands that many inches from where the lines begin, from both sides', async ({
    page,
}) => {
    await boot(page);
    const a4 = '<w:pgSz w:w="11906" w:h="16838"/>';
    const margins = '<w:pgMar w:top="1440" w:right="1440" w:bottom="1440" w:left="1800"/>';
    const arabic = para(run('نص عربي', '<w:rtl/>'), '<w:bidi/>');
    const body = `${para('text')}${arabic}<w:sectPr>${a4}${margins}</w:sectPr>`;
    await openDocx(page, 'marks.docx', storedDocx(documentXml(body)));
    await page.locator('textarea[data-nge-hidden-input]').focus();
    await page.keyboard.press('Control+Home');

    for (const way of [1, -1]) {
        await settle(page);
        const at = await page.evaluate((way) => {
            const middle = (el: Element) => {
                const box = el.getBoundingClientRect();
                return box.left + box.width / 2;
            };
            const numbers = [...document.querySelectorAll('.nge-ruler__tick-label')];
            /* The bar of the caret lies on the side of the next letter (#1233). */
            const bar = document.querySelector('.editor-page .caret')!.getBoundingClientRect();
            return {
                begins: middle(document.querySelector('.nge-ruler__handle--left-indent')!),
                caret: way === 1 ? bar.left : bar.right,
                numbers: numbers.map((el) => [Number(el.textContent), middle(el)] as const),
            };
        }, way);
        expect(Math.abs(at.begins - at.caret)).toBeLessThan(2);
        expect(at.numbers.map(([n]) => n).sort()).toEqual([1, 2, 3, 4, 5, 6]);
        for (const [n, x] of at.numbers) {
            expect(Math.abs((x - at.begins) * way - 96 * n), `the ${n}`).toBeLessThan(0.6);
        }
        await page.keyboard.press('ArrowDown');
        await page.keyboard.press('Home');
    }
});
