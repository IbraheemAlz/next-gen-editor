import { test, expect, type Locator, type Page } from '@playwright/test';
import { boot, ribbonTool, settle } from './helpers/editor';
import { documentXml, storedDocx } from './helpers/docx';
import { pixels } from './helpers/images';
import { openThroughFileMenu, partXml, saveThroughFileMenu } from './helpers/review';
import { block, caretRectAt } from './helpers/tables';

/* Issue #1170 - "Shadow" in the paragraph border dialog and in the Page Borders
 * menu: a band as thick as the line, below the box and on the side its reading
 * ends, in the file as `w:shadow="1"`. */

const para = (props: string, text: string): string =>
    `<w:p><w:pPr>${props}</w:pPr><w:r><w:t>${text}</w:t></w:r></w:p>`;
const SECTION =
    '<w:sectPr><w:pgSz w:w="11906" w:h="16838"/><w:pgMar w:top="1440" w:right="1440" ' +
    'w:bottom="1440" w:left="1440" w:header="720" w:footer="720" w:gutter="0"/></w:sectPr>';

const input = (page: Page): Locator => page.locator('textarea[data-nge-hidden-input]');
const setting = (dialog: Locator, name: string): Locator =>
    dialog.getByRole('group', { name: 'Setting' }).getByRole('button', { name, exact: true });

async function openFile(page: Page, body: string): Promise<void> {
    await openThroughFileMenu(page, storedDocx(documentXml(body + SECTION)));
    await expect(page.locator('.a11y-mirror')).toContainText('first');
    await input(page).focus();
    await page.keyboard.press('Control+Home');
    await settle(page);
}

const saved = async (page: Page): Promise<string> =>
    partXml(await saveThroughFileMenu(page), 'word/document.xml');

/** The height of a paragraph's first line on page 1, in points. */
async function heightOf(page: Page, paragraph: number): Promise<number> {
    const dpr = await page.evaluate(() => window.devicePixelRatio || 1);
    const { y, h } = await caretRectAt(page, block(paragraph));
    return ((y + h / 2) / dpr) * 0.75;
}

/** How thick the red stretches are that a line through page 1 crosses, in
 *  points: along `x` at the height `at`, or along `y`. */
async function red(
    page: Page,
    along: 'x' | 'y',
    at: number,
    [from, to]: readonly [number, number],
): Promise<number[]> {
    const dpr = await page.evaluate(() => window.devicePixelRatio || 1);
    const px = (points: number): number => Math.round((points / 0.75) * dpr);
    const first = px(from);
    const points = Array.from({ length: px(to) - first }, (_, i) =>
        along === 'x' ? { x: first + i, y: px(at) } : { x: px(at), y: first + i },
    );
    const on = (await pixels(page, points)).map((p) => !!p && p[0] > 180 && p[1] < 90 && p[3] > 200);
    const out: number[] = [];
    on.forEach((is, i) => {
        if (is && !on[i - 1]) out.push(0);
        if (is) out[out.length - 1]! += 1;
    });
    return out.map((n) => (n / dpr) * 0.75);
}

async function openDialog(page: Page): Promise<Locator> {
    await (await ribbonTool(page, 'Home', 'Paragraph borders')).click();
    return page.getByRole('dialog', { name: 'Paragraph Borders' });
}

async function apply(page: Page, dialog: Locator): Promise<void> {
    await dialog.getByRole('button', { name: 'Apply' }).click();
    await expect(dialog).toHaveCount(0);
    await settle(page);
}

test('a paragraph gets a shadow, an Arabic one on the other side, and loses it again', async ({
    page,
}) => {
    await boot(page);
    const gap = '<w:spacing w:before="0" w:after="600"/>';
    /* The one between them: two boxes that touch would be one. */
    const body = para(gap, 'first') + para('', 'between') + para(`<w:bidi/>${gap}`, 'ثانية');
    await openFile(page, body);

    let dialog = await openDialog(page);
    await expect(setting(dialog, 'None')).toHaveAttribute('aria-pressed', 'true');
    await dialog.locator('#nge-para-border-color').fill('#ff0000');
    await dialog.locator('#nge-para-border-width').fill('24');
    await setting(dialog, 'Shadow').click();
    await expect(setting(dialog, 'Shadow')).toHaveAttribute('aria-pressed', 'true');
    await expect(setting(dialog, 'Box')).toHaveAttribute('aria-pressed', 'false');
    await apply(page, dialog);

    /* 3 pt all around, 3 more where the shadow lies. */
    const across = [55, 545] as const;
    const first = await heightOf(page, 0);
    expect(await red(page, 'x', first, across)).toEqual([3, 6]);
    expect(await red(page, 'y', 300, [66, 110])).toEqual([3, 6]);
    const boxed = await saved(page);
    expect(boxed.match(/ w:shadow="1"/g)).toHaveLength(4);

    /* The same for the paragraph that reads from the right. */
    await page.keyboard.press('Control+End');
    await settle(page);
    dialog = await openDialog(page);
    await dialog.locator('#nge-para-border-color').fill('#ff0000');
    await dialog.locator('#nge-para-border-width').fill('24');
    await setting(dialog, 'Shadow').click();
    await apply(page, dialog);
    expect(await red(page, 'x', await heightOf(page, 2), across)).toEqual([6, 3]);

    /* Saved and opened again it is there, and "Box" takes it away. */
    const file = await saveThroughFileMenu(page);
    await openThroughFileMenu(page, file);
    await input(page).focus();
    await page.keyboard.press('Control+Home');
    await settle(page);
    expect(await red(page, 'x', first, across)).toEqual([3, 6]);
    dialog = await openDialog(page);
    await expect(setting(dialog, 'Shadow')).toHaveAttribute('aria-pressed', 'true');
    await setting(dialog, 'Box').click();
    await apply(page, dialog);
    expect(await red(page, 'x', first, across)).toEqual([3, 3]);
    expect((await saved(page)).match(/ w:shadow="1"/g)).toHaveLength(4);
    await page.keyboard.press('Control+z');
    await settle(page);
    expect(await red(page, 'x', first, across)).toEqual([3, 6]);
});

test('the border of a page gets a shadow, by the keyboard alone', async ({ page }) => {
    await boot(page);
    await openFile(page, para('', 'first'));
    const button = await ribbonTool(page, 'Layout', 'Page Borders');
    const menu = page.getByRole('menu');
    const open = async (): Promise<void> => {
        await button.focus();
        await page.keyboard.press('Enter');
        await page.keyboard.press('Home');
        await expect(page.getByRole('menuitemcheckbox', { name: 'Box' })).toBeFocused();
        await page.keyboard.press('ArrowDown');
        await expect(page.getByRole('menuitemcheckbox', { name: 'Shadow' })).toBeFocused();
    };
    await open();
    await page.keyboard.press('Enter');
    await expect(menu).toHaveCount(0);
    await settle(page);
    const edge = '<w:top w:val="single" w:sz="8" w:space="24" w:shadow="1"/>';
    expect(await saved(page)).toContain(`<w:pgBorders w:offsetFrom="page">${edge}`);

    await button.click();
    await page.getByRole('menuitem', { name: 'Color' }).click();
    await page.getByRole('menuitemradio', { name: 'Red', exact: true }).click();
    await expect(menu).toHaveCount(0);
    await settle(page);
    await button.click();
    await page.getByRole('menuitem', { name: 'Weight' }).click();
    await page.getByRole('menuitemradio', { name: '3 pt', exact: true }).click();
    await expect(menu).toHaveCount(0);
    await settle(page);
    expect(await red(page, 'x', 400, [10, 585])).toEqual([3, 6]);
    expect(await red(page, 'y', 300, [10, 830])).toEqual([3, 6]);

    await open();
    await expect(page.getByRole('menuitemcheckbox', { name: 'Shadow' })).toHaveAttribute(
        'aria-checked',
        'true',
    );
    await page.keyboard.press('Enter');
    await expect(menu).toHaveCount(0);
    await settle(page);
    expect(await red(page, 'x', 400, [10, 585])).toEqual([3, 3]);
    expect(await saved(page)).not.toContain('w:shadow');
});
