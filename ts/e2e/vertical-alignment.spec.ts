import { test, expect, type Page } from '@playwright/test';
import { documentXml, storedDocx } from './helpers/docx';
import { boot, openTab, ribbonTool, settle } from './helpers/editor';
import { saveFile } from './helpers/files';
import { partXml } from './helpers/review';
import { openDocx, p } from './helpers/tables';

/* Issue #1080 - Word's Page Setup > Layout > Vertical alignment, by mouse and
 * keyboard: the text of a cover page goes to the middle of its page, a click
 * finds it there, typing keeps it there, and the file says so. Where the text
 * stands is read off the caret. */

const INPUT = 'textarea[data-nge-hidden-input]';
const PX_PER_IN = 96;
/** Letter, 1 in margins: 9 in of text. */
const MIDDLE = 5.5 * PX_PER_IN;
const FOOT = 10 * PX_PER_IN;

const sect = (inner = ''): string =>
    '<w:sectPr><w:pgSz w:w="12240" w:h="15840"/>' +
    '<w:pgMar w:top="1440" w:right="1440" w:bottom="1440" w:left="1440" ' +
    `w:header="720" w:footer="720" w:gutter="0"/><w:cols w:space="720"/>${inner}</w:sectPr>`;

/** The space below the last paragraph of a page counts (issue #1452, measured). */
const below = (pt: number): string => `<w:spacing w:after="${20 * pt}"/>`;

async function open(page: Page, xml: string): Promise<void> {
    await boot(page);
    await openDocx(page, 'cover.docx', storedDocx(xml));
    await press(page, 'ControlOrMeta+Home');
}

async function press(page: Page, ...keys: string[]): Promise<void> {
    await page.locator(INPUT).focus();
    for (const key of keys) await page.keyboard.press(key);
    await settle(page);
}

/** The caret on its page, px at 100 %. */
async function caret(page: Page): Promise<{ page: number; top: number; bottom: number }> {
    await settle(page);
    return page.locator('.editor-page .caret').evaluate((el) => ({
        page: Number(el.closest<HTMLElement>('.editor-page')!.dataset.pageIndex),
        top: parseFloat((el as HTMLElement).style.top),
        bottom: parseFloat((el as HTMLElement).style.top) + (el as HTMLElement).offsetHeight,
    }));
}

const pageSetup = (page: Page) => page.getByRole('dialog', { name: 'Page Setup' });
const box = (page: Page) => pageSetup(page).getByLabel('Vertical alignment');

async function visitPageSetup(page: Page): Promise<void> {
    await (await ribbonTool(page, 'Layout', 'Page setup')).click();
    await expect(pageSetup(page)).toBeVisible();
}

async function apply(page: Page): Promise<void> {
    await pageSetup(page).getByRole('button', { name: 'Apply' }).click();
    await expect(pageSetup(page)).toHaveCount(0);
    await settle(page);
}

const savedXml = async (page: Page): Promise<string> =>
    partXml(await saveFile(page), 'word/document.xml');

/** Within half a line: the caret is a little shorter than its line. */
const near = (at: number, want: number, what: string) =>
    expect(Math.abs(at - want), `${what}: ${at} px, want ${want}`).toBeLessThanOrEqual(6);

test('a cover page goes to the middle of its page, is edited there and saved so', async ({
    page,
}) => {
    const source = documentXml(p('A title in the middle', below(0)) + sect());
    await open(page, source);
    const opened = await caret(page);
    near(opened.top, PX_PER_IN, 'as opened');

    await visitPageSetup(page);
    await expect(box(page)).toHaveValue('Top');
    await expect(box(page).locator('option')).toHaveText(['Top', 'Center', 'Justified', 'Bottom']);
    await box(page).selectOption('Center');
    await apply(page);
    const centred = await caret(page);
    near((centred.top + centred.bottom) / 2, MIDDLE, 'centred');

    /* A click where the title stands now finds it. */
    const card = (await page.locator('.editor-page[data-page-index="0"]').boundingBox())!;
    await press(page, 'ControlOrMeta+End');
    await page.mouse.click(card.x + PX_PER_IN + 1, card.y + MIDDLE);
    await page.keyboard.type('!');
    await expect(page.locator('.a11y-mirror')).toContainText('!A title in the middle');

    /* A second line: both stand around the middle. */
    await press(page, 'End', 'Enter');
    const second = await caret(page);
    await press(page, 'ControlOrMeta+Home');
    const first = await caret(page);
    near((first.top + second.bottom) / 2, MIDDLE, 'two lines');
    expect(first.top).toBeLessThan(centred.top);

    expect(await savedXml(page)).toContain(sect('<w:vAlign w:val="center"/>'));

    /* Enter, the letter and Page Setup are taken back one by one. */
    await press(page, 'ControlOrMeta+z', 'ControlOrMeta+z');
    near((await caret(page)).top, centred.top, 'the text is as it was');
    await press(page, 'ControlOrMeta+z');
    near((await caret(page)).top, opened.top, 'at the top again');
    await expect(page.getByRole('button', { name: 'Undo' })).toBeDisabled();
    expect(await savedXml(page)).toBe(source);
});

test('a file says where its text stands; sections that differ are "Mixed"', async ({ page }) => {
    const last = '<w:vAlign w:val="bottom"/>';
    await open(
        page,
        documentXml(
            p('Cover', below(24) + sect('<w:vAlign w:val="center"/>')) +
                p('At the foot', below(0)) +
                sect(last),
        ),
    );
    const cover = await caret(page);
    near((cover.top + cover.bottom) / 2, MIDDLE - 16, 'the cover, 24 pt above what ends it');
    await press(page, 'ControlOrMeta+End');
    const foot = await caret(page);
    expect(foot.page).toBe(1);
    near(foot.bottom, FOOT, 'the last line');

    await visitPageSetup(page);
    await expect(box(page)).toHaveValue('Bottom');
    await pageSetup(page).getByRole('button', { name: 'Cancel' }).click();
    await press(page, 'ControlOrMeta+a');
    await visitPageSetup(page);
    await expect(box(page)).toHaveValue('mixed');
    await expect(box(page).locator('option:checked')).toHaveText('Mixed');
    /* By keyboard, as one goes through the form. */
    await box(page).focus();
    await page.keyboard.press('T');
    await expect(box(page)).toHaveValue('Top');
    await apply(page);
    await press(page, 'ControlOrMeta+End');
    near((await caret(page)).top, PX_PER_IN, 'both at the top');
    await openTab(page, 'Home');
    expect(await savedXml(page)).not.toContain('<w:vAlign');
});
