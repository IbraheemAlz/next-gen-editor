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
/** What each line under test starts with (the Tab key goes to the next cell). */
const TAB = '<w:r><w:tab/></w:r>';

test.use({ viewport: { width: 1280, height: 1000 } });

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

/** A stop is clicked into the ruler 150 px from where the line begins: its tab
 *  reaches to there. The text runs to the right (1) or to the left (-1); beside
 *  an Arabic letter the caret ends at its place, it does not begin there. */
async function clickedStop(page: Page, what: string, way: 1 | -1): Promise<void> {
    await keys('Home')(page);
    await settle(page);
    const from = (await box(page, '.editor-page .caret')).x;
    const ruler = await box(page, '.nge-ruler__strip');
    await page.mouse.click(from + way * 150, ruler.y + ruler.height / 2);
    await settle(page);
    await page.locator(INPUT).focus();
    await keys('Home', way === 1 ? 'ArrowRight' : 'ArrowLeft')(page);
    await settle(page);
    const caret = await box(page, '.editor-page .caret');
    const went = way * (caret.x + (way === 1 ? 0 : caret.width) - from);
    expect(Math.abs(went - 150), `${what}: the tab is ${went} px`).toBeLessThan(2);
}

test('in a table the ruler is over the cell', async ({ page }) => {
    const wide = '<w:tcW w:w="4000" w:type="dxa"/>';
    const arabic = para(TAB + run('خلية', '<w:rtl/>'), '<w:bidi/>');
    const row: [string, string][] = [
        [wide, para('first')],
        [wide, para(TAB + run('second'))],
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
    /* The cells stand beside each other, and have no margins here. */
    expect(Math.abs(second[0] - first[0] - 4000 * PX)).toBeLessThan(1.5);
    expect(Math.abs(second[1] - second[0] - 4000 * PX)).toBeLessThan(1.5);
    await clickedStop(page, 'the second cell', 1);
    await keys('Tab', 'Tab')(page);
    await clickedStop(page, 'an Arabic cell', -1);

    await keys('Control+End')(page);
    expect(await area(page), 'behind the table: the page').toEqual(text);
});

test('in columns the ruler is over the column', async ({ page }) => {
    const next = '<w:r><w:br w:type="column"/></w:r>';
    const section = `<w:sectPr>${SIZE}${MARGINS}<w:cols w:num="2" w:space="720"/></w:sectPr>`;
    await open(page, para('one') + para(next + TAB + run('two')) + section);
    const [left, right] = await area(page);
    expect(Math.abs(right - left - ((16838 - 2880 - 720) / 2) * PX)).toBeLessThan(1.5);
    await keys('Control+End')(page);
    const [from] = await area(page);
    expect(Math.abs(from - right - 720 * PX)).toBeLessThan(1.5);
    await clickedStop(page, 'the second column', 1);
});
