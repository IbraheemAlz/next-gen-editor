import { test, expect, type Locator, type Page } from '@playwright/test';
import { boot, ribbonTool, settle } from './helpers/editor';
import { documentXml, storedDocx } from './helpers/docx';
import { pixels } from './helpers/images';
import { openThroughFileMenu, partXml, saveThroughFileMenu } from './helpers/review';
import { block, caretRectAt } from './helpers/tables';

/* The paragraph border dialog as Word's "Borders and Shading" (#657, #824):
 * it shows every line a file can draw, an edge nobody touched is not written
 * again, the distance from the text and the line between two paragraphs are
 * set in it, and it opens wherever there are paragraphs. */

const ODD =
    '<w:pBdr><w:top w:val="thick" w:sz="24" w:space="10" w:color="FF0000" w:shadow="1"/>' +
    '<w:left w:val="wave" w:sz="6" w:color="0000FF"/>' +
    '<w:bottom w:val="apples" w:sz="12" w:space="1" w:color="auto"/></w:pBdr>';
const DOTTED = '<w:pBdr><w:top w:val="dotted" w:sz="8" w:space="1" w:color="00FF00"/></w:pBdr>';
const para = (borders: string, text: string): string =>
    `<w:p><w:pPr>${borders}</w:pPr><w:r><w:t>${text}</w:t></w:r></w:p>`;
const SECTION =
    '<w:sectPr><w:pgSz w:w="11906" w:h="16838"/><w:pgMar w:top="1440" w:right="1440" ' +
    'w:bottom="1440" w:left="1440" w:header="720" w:footer="720" w:gutter="0"/></w:sectPr>';

const input = (page: Page): Locator => page.locator('textarea[data-nge-hidden-input]');
const edge = (dialog: Locator, name: string): Locator =>
    dialog.getByRole('button', { name, exact: true });

async function openFile(page: Page, body: string): Promise<void> {
    await openThroughFileMenu(page, storedDocx(documentXml(body + SECTION)));
    await expect(page.locator('.a11y-mirror')).toContainText('first');
    await input(page).focus();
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

const saved = async (page: Page, part = 'word/document.xml'): Promise<string> =>
    partXml(await saveThroughFileMenu(page), part);

/** The tops of the red lines a column in the empty right half of page 1
 *  crosses, in points, from the top margin down. */
async function redLines(page: Page): Promise<number[]> {
    const dpr = await page.evaluate(() => window.devicePixelRatio || 1);
    const step = 0.5;
    const points = Array.from({ length: 400 }, (_, i) => ({
        x: (300 / 0.75) * dpr,
        y: ((60 + i * step) / 0.75) * dpr,
    }));
    const red = (await pixels(page, points)).map((p) => !!p && p[0] > 180 && p[1] < 90 && p[3] > 200);
    return red.flatMap((on, i) => (on && !red[i - 1] ? [60 + i * step] : []));
}

test('a line of a file is shown as it is, and an edge nobody touched stays', async ({ page }) => {
    await boot(page);
    const body = para(ODD, 'first') + para(DOTTED, 'second');
    await openFile(page, body);
    await page.keyboard.press('Control+Home');
    await settle(page);

    let dialog = await openDialog(page);
    const top = edge(dialog, 'Top border');
    await expect(top).toHaveAttribute('aria-pressed', 'true');
    await expect(top).toHaveAttribute('title', 'Top border: thick, 3 pt');
    await expect(edge(dialog, 'Left border')).toHaveAttribute('title', 'Left border: wave, 0.75 pt');
    await expect(edge(dialog, 'Bottom border')).toHaveAttribute(
        'title',
        'Bottom border: picture border',
    );
    await expect(edge(dialog, 'Right border')).toHaveAttribute('aria-pressed', 'false');
    await expect(dialog.getByLabel('Style')).toHaveValue('Thick');
    await expect(dialog.getByLabel('Top', { exact: true })).toHaveValue('10');
    await expect(dialog.getByLabel('Right', { exact: true })).toBeDisabled();
    /* Nothing was set: nothing changes. */
    await apply(page, dialog);
    const before = await saved(page);
    expect(before).toContain(para(ODD, 'first'));

    dialog = await openDialog(page);
    await dialog.getByLabel('Style').selectOption({ label: 'Slanted stripes' });
    await edge(dialog, 'Right border').click();
    await expect(edge(dialog, 'Right border')).toHaveAttribute(
        'title',
        'Right border: slanted stripes, 3 pt',
    );
    await apply(page, dialog);
    const right = '<w:right w:val="dashDotStroked" w:sz="24" w:space="4" w:color="FF0000"/>';
    expect(await saved(page)).toBe(before.replace('</w:pBdr>', `${right}</w:pBdr>`));

    /* Two paragraphs with other tops: the dialog says so, and an edge set for
       both leaves them. */
    await page.keyboard.press('Control+z');
    await page.keyboard.press('Control+a');
    await settle(page);
    dialog = await openDialog(page);
    await expect(edge(dialog, 'Top border')).toHaveAttribute('aria-pressed', 'mixed');
    await expect(dialog.getByLabel('Top', { exact: true })).toHaveValue('');
    await dialog.getByLabel('Style').selectOption({ label: 'Double' });
    await dialog.locator('#nge-para-border-width').fill('6');
    await dialog.getByRole('button', { name: 'Border colour' }).click();
    const palette = page.getByRole('dialog', { name: 'Border colour' });
    await palette.getByRole('button', { name: 'Automatic' }).click();
    await expect(palette).toHaveCount(0);
    await edge(dialog, 'Line between paragraphs').click();
    await apply(page, dialog);
    const rule = '<w:between w:val="double" w:sz="6" w:space="1"/>';
    expect(await saved(page)).toBe(before.replaceAll('</w:pBdr>', `${rule}</w:pBdr>`));

    /* A click on an edge they differ in gives them one line, the caret's
       paragraph's, each at its own distance; the next one takes it from both. */
    dialog = await openDialog(page);
    await edge(dialog, 'Top border').click();
    await expect(edge(dialog, 'Top border')).toHaveAttribute('aria-pressed', 'true');
    await apply(page, dialog);
    const xml = await saved(page);
    for (const space of [10, 1]) {
        expect(xml).toContain(`<w:top w:val="dotted" w:sz="8" w:space="${space}" w:color="00FF00"`);
    }
    dialog = await openDialog(page);
    await expect(edge(dialog, 'Top border')).toHaveAttribute('aria-pressed', 'true');
    await expect(edge(dialog, 'Left border')).toHaveAttribute('aria-pressed', 'mixed');
    const space = dialog.getByLabel('Top', { exact: true });
    await expect(space).toHaveValue('');
    await expect(space).toBeEnabled();
    await expect(dialog.getByLabel('Left', { exact: true })).toBeDisabled();
    await edge(dialog, 'Top border').click();
    await apply(page, dialog);
    expect(await saved(page)).not.toContain('<w:top ');
});

test('the distance from the text moves the line and is saved', async ({ page }) => {
    await boot(page);
    await openFile(page, para('', 'first') + para('', 'second'));
    await page.keyboard.press('Control+Home');
    await settle(page);
    const bare = (await caretRectAt(page, block(0))).y;
    const down = async (): Promise<number> => {
        const dpr = await page.evaluate(() => window.devicePixelRatio || 1);
        return (((await caretRectAt(page, block(0))).y - bare) / dpr) * 0.75;
    };

    let dialog = await openDialog(page);
    await dialog.locator('#nge-para-border-color').fill('#ff0000');
    await dialog.locator('#nge-para-border-width').fill('16');
    await edge(dialog, 'Top border').click();
    await expect(dialog.getByLabel('Top', { exact: true })).toHaveValue('1');
    await apply(page, dialog);
    expect(await down()).toBeCloseTo(3, 1);
    const [line] = await redLines(page);
    expect(line).toBeGreaterThan(71);

    dialog = await openDialog(page);
    const box = dialog.getByLabel('Top', { exact: true });
    /* Word takes 0 to 31. */
    await box.fill('32');
    await box.press('Tab');
    await expect(box).toHaveValue('1');
    await box.fill('10');
    await apply(page, dialog);
    expect(await down(), 'the text gives way').toBeCloseTo(12, 1);
    expect(await redLines(page), 'the line stays at the top').toEqual([line]);
    const xml = await saved(page);
    expect(xml).toContain('<w:top w:val="single" w:sz="16" w:space="10" w:color="FF0000"/>');
});

test('a line between paragraphs is painted once per seam, in a box or without one', async ({
    page,
}) => {
    await boot(page);
    await openFile(page, para('', 'first') + para('', 'second') + para('', 'third'));
    await page.keyboard.press('Control+a');
    await settle(page);

    let dialog = await openDialog(page);
    await dialog.locator('#nge-para-border-color').fill('#ff0000');
    await dialog.locator('#nge-para-border-width').fill('16');
    await edge(dialog, 'Line between paragraphs').click();
    await apply(page, dialog);
    expect(await redLines(page)).toHaveLength(2);
    const button = await ribbonTool(page, 'Home', 'Paragraph borders');
    await expect(button).toHaveAttribute('aria-pressed', 'true');

    dialog = await openDialog(page);
    await dialog.getByRole('button', { name: 'All', exact: true }).click();
    await apply(page, dialog);
    expect(await redLines(page)).toHaveLength(4);

    dialog = await openDialog(page);
    await dialog.getByRole('button', { name: 'None', exact: true }).click();
    await apply(page, dialog);
    expect(await redLines(page)).toHaveLength(0);
    await expect(button).toHaveAttribute('aria-pressed', 'false');
    expect(await saved(page)).not.toContain('pBdr');
});

test('a paragraph of a header takes a border too', async ({ page }) => {
    await boot(page);
    await openFile(page, para('', 'first'));
    const card = (await page.locator('.editor-page[data-page-index="0"]').boundingBox())!;
    await page.mouse.dblclick(card.x + 150, card.y + 55);
    await expect(page.locator('.a11y-mirror')).toBeAttached();
    await input(page).focus();
    await page.keyboard.type('Head');
    await settle(page);
    const dialog = await openDialog(page);
    await dialog.locator('#nge-para-border-color').fill('#ff0000');
    await edge(dialog, 'Bottom border').click();
    await apply(page, dialog);
    const bytes = await saveThroughFileMenu(page);
    expect(partXml(bytes, 'word/document.xml')).not.toContain('pBdr');
    const rel = /Target="(header\d+\.xml)"/.exec(partXml(bytes, 'word/_rels/document.xml.rels'));
    expect(partXml(bytes, `word/${rel![1]}`)).toContain('<w:bottom w:val="single" w:sz="4"');
});
