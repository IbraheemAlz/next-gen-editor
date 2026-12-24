/* Issue #1142 - in a table the ruler shows the cell one is in, in columns the
 * column: a tab stop clicked into it stands where one clicked. */
import { expect, test, type Page } from '@playwright/test';
import { keys, para, run } from './helpers/combo';
import { documentXml, storedDocx } from './helpers/docx';
import { boot, settle } from './helpers/editor';
import { openDocx, tbl } from './helpers/tables';

const INPUT = 'textarea[data-nge-hidden-input]';
/** CSS px in a twip, at 100 %. */
const PX = 96 / 1440;
const SIZE = '<w:pgSz w:w="16838" w:h="11906" w:orient="landscape"/>';
const MARGINS = '<w:pgMar w:top="1440" w:right="1440" w:bottom="1440" w:left="1440"/>';

async function open(page: Page, body: string): Promise<void> {
    await boot(page);
    await openDocx(page, 'ruler.docx', storedDocx(documentXml(body)));
    await page.locator(INPUT).focus();
    await keys('Control+Home')(page);
}

const box = async (page: Page, selector: string) => (await page.locator(selector).boundingBox())!;

/** The white part of the ruler: its left and right end, px of the window. */
async function area(page: Page): Promise<[number, number]> {
    await settle(page);
    const left = await box(page, '.nge-ruler__margin--left');
    const right = await box(page, '.nge-ruler__margin--right');
    return [left.x + left.width, right.x];
}

/** A stop 150 px into the text, clicked into the ruler: the next Tab goes
 *  there. The text runs to the right (1) or to the left (-1). */
async function clickedTab(page: Page, what: string, way: 1 | -1): Promise<void> {
    await keys('Home')(page);
    await settle(page);
    const from = (await box(page, '.editor-page .caret')).x;
    const ruler = await box(page, '.nge-ruler__strip');
    await page.mouse.click(from + way * 150, ruler.y + ruler.height / 2);
    await settle(page);
    await page.locator(INPUT).focus();
    await keys('Tab')(page);
    await settle(page);
    const went = way * ((await box(page, '.editor-page .caret')).x - from);
    expect(Math.abs(went - 150), `${what}: the tab went ${went} px`).toBeLessThan(2);
}

test('in a table the ruler is over the cell', async ({ page }) => {
    const wide = '<w:tcW w:w="4000" w:type="dxa"/>';
    const arabic = para(run('خلية', '<w:rtl/>'), '<w:bidi/>');
    const row: [string, string][] = [
        [wide, para('first')],
        [wide, para('second')],
    ];
    const under: [string, string][] = [
        [wide, para('third')],
        [wide, arabic],
    ];
    await open(page, para('text') + tbl([4000, 4000], [row, under]) + para('end'));
    const text = await area(page);

    await keys('ArrowDown')(page);
    const first = await area(page);
    await keys('Tab')(page);
    const second = await area(page);
    /* The cells stand beside each other, their text within their borders. */
    expect(Math.abs(second[0] - first[0] - 4000 * PX)).toBeLessThan(1.5);
    expect(second[1] - second[0]).toBeLessThan(4000 * PX);
    expect(second[1] - second[0]).toBeGreaterThan(4000 * PX - 20);
    await clickedTab(page, 'the second cell', 1);
    await keys('Tab', 'Tab')(page);
    await clickedTab(page, 'an Arabic cell', -1);

    await keys('Control+End')(page);
    expect(await area(page), 'behind the table: the page').toEqual(text);
});

test('in columns the ruler is over the column', async ({ page }) => {
    const next = '<w:r><w:br w:type="column"/></w:r>';
    const section = `<w:sectPr>${SIZE}${MARGINS}<w:cols w:num="2" w:space="720"/></w:sectPr>`;
    await open(page, para('one') + para(next + run('two')) + section);
    const [left, right] = await area(page);
    expect(Math.abs(right - left - ((16838 - 2880 - 720) / 2) * PX)).toBeLessThan(1.5);
    await keys('ArrowDown', 'End')(page);
    const [from] = await area(page);
    expect(Math.abs(from - right - 720 * PX)).toBeLessThan(1.5);
    await clickedTab(page, 'the second column', 1);
});
