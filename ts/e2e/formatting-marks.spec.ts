import { test, expect, type Locator, type Page } from '@playwright/test';
import { boot, burst, documentText, ribbonTool, settle } from './helpers/editor';
import { crash } from './helpers/event-log';
import { documentXml, protectionSettingsXml, storedDocx } from './helpers/docx';
import { saveFile } from './helpers/files';
import { clickRect, pixels, waitForImages } from './helpers/images';
import { toast } from './helpers/messages';
import { docxPackage, floatingPictureRun, sectPr } from './helpers/picture-docx';
import { picture, pictureRel } from './helpers/picture-places';
import { decideAll, setTracking } from './helpers/review';
import { block, caretRectAt, caretRectsAt, client, openDocx, p, type Rect } from './helpers/tables';

/* Issue #1261 - the marks of what one does not see: View > Formatting Marks and
 * Ctrl+Shift+P. The pages of these documents are black on white, so a pixel
 * that is bluer than it is red belongs to a mark (the worker reads its surface
 * back). Where each mark stands is proven in `crates/layout`, that no copy or
 * export has one in `crates/engine-wasm`. */

const INPUT = 'textarea[data-nge-hidden-input]';
const KEY = 'Control+Shift+KeyP';

const button = (page: Page): Promise<Locator> => ribbonTool(page, 'View', 'Formatting Marks');

/** Whether the marks are shown, by the button. */
async function expectShown(page: Page, on: boolean): Promise<void> {
    await expect(await button(page)).toHaveAttribute('aria-pressed', String(on));
}

async function open(page: Page, body: string, text: string, settings?: string): Promise<void> {
    await openDocx(page, 'marks.docx', storedDocx(documentXml(body), undefined, settings));
    await expect(page.locator('.a11y-mirror')).toContainText(text);
    await page.locator(INPUT).focus();
}

/** The pixels of marks on the line of the caret `at`, between two depths (page-0
 *  device px). */
async function marks(page: Page, at: Rect, x0: number, x1: number): Promise<number> {
    await settle(page);
    const points: Array<{ x: number; y: number }> = [];
    for (let y = Math.floor(at.y); y < at.y + at.h; y++) {
        for (let x = Math.floor(x0); x < x1; x++) points.push({ x, y });
    }
    const colors = await pixels(page, points);
    return colors.filter((c) => c !== null && c[2] - c[0] > 20).length;
}

const run = (parts: string): string => `<w:r>${parts}</w:r>`;
const paragraph = (runs: string, props = ''): string =>
    `<w:p>${props && `<w:pPr>${props}</w:pPr>`}${runs}</w:p>`;
const section = (type: string, columns = 1): string =>
    `<w:sectPr><w:type w:val="${type}"/><w:pgSz w:w="11906" w:h="16838"/>` +
    '<w:pgMar w:top="1440" w:right="1440" w:bottom="1440" w:left="1440" w:header="720" ' +
    `w:footer="720" w:gutter="0"/><w:cols w:num="${columns}" w:space="720"/></w:sectPr>`;

/** "eins", the break, "zwei". */
const around = (br: string): string => paragraph(run(`<w:t>eins</w:t>${br}<w:t>zwei</w:t>`));
const ending = (type: string): string =>
    paragraph(run('<w:t>eins</w:t>'), section('nextPage')) + p('zwei') + section(type);

test('the button shows the marks, the key hides them, and no letter moves', async ({ page }) => {
    await boot(page);
    await open(page, p('one two') + p(''), 'one two');
    const places = [0, 3, 4, 7].map((offset) => ({ steps: block(0), offset }));
    const plain = await caretRectsAt(page, places);
    const [, before, after, end] = plain as [Rect, Rect, Rect, Rect];
    const line = (): Promise<number> => marks(page, end, plain[0]!.x - 5, end.x + 60);
    expect(await line()).toBe(0);
    await expectShown(page, false);

    await (await button(page)).click();
    await expectShown(page, true);
    /* A dot between the words, a ¶ behind the last letter. */
    expect(await marks(page, before, before.x, after.x)).toBeGreaterThan(0);
    expect(await marks(page, end, end.x, end.x + 30)).toBeGreaterThan(10);
    expect(await caretRectsAt(page, places)).toEqual(plain);
    /* Nothing was edited. */
    await expect(page.getByRole('button', { name: 'Undo' }).first()).toBeDisabled();

    await page.locator(INPUT).focus();
    await page.keyboard.press(KEY);
    await expectShown(page, false);
    expect(await line()).toBe(0);

    /* The key and a letter in one task: both arrive. */
    await caretRectAt(page, block(0), 7);
    await burst(page, [{ key: 'P', code: 'KeyP', ctrl: true, shift: true }, 'x']);
    await expectShown(page, true);
    expect(await documentText(page)).toBe('one twox\n');
    expect(await line()).toBeGreaterThan(10);
});

test('the engine after a crash shows the marks too', async ({ page }) => {
    test.setTimeout(120_000);
    await boot(page);
    await page.locator(INPUT).focus();
    await page.keyboard.press('Control+KeyA');
    await page.keyboard.type('one two');
    await page.keyboard.press(KEY);
    await expectShown(page, true);
    const end = await caretRectAt(page, block(0), 7);
    const line = (): Promise<number> => marks(page, end, end.x - 60, end.x + 30);
    const shown = await line();
    expect(shown).toBeGreaterThan(10);

    await crash(page);
    await expectShown(page, true);
    await expect.poll(line).toBe(shown);
    expect(await documentText(page)).toBe('one two');
});

test('the browser keeps the choice', async ({ page }) => {
    await boot(page);
    await page.locator(INPUT).focus();
    await page.keyboard.press(KEY);
    await expectShown(page, true);

    /* Another visit of the same browser, on the page it starts with. */
    await boot(page);
    await expectShown(page, true);
    const first = await caretRectAt(page, block(0), 0);
    const start = (): Promise<number> => marks(page, first, first.x, first.x + 500);
    expect(await start()).toBeGreaterThan(10);

    await (await button(page)).click();
    await expectShown(page, false);
    expect(await start()).toBe(0);
    await boot(page);
    await expectShown(page, false);
    expect(await start()).toBe(0);
});

const KINDS: Array<{ name: string; body: string }> = [
    { name: 'page', body: around('<w:br w:type="page"/>') },
    { name: 'column', body: around('<w:br w:type="column"/>') + section('nextPage', 2) },
    { name: 'section, next page', body: ending('nextPage') },
    { name: 'section, continuous', body: ending('continuous') },
    { name: 'section, even page', body: ending('evenPage') },
    { name: 'section, odd page', body: ending('oddPage') },
];

for (const { name, body } of KINDS) {
    test(`a break one sees goes with a click and Delete: ${name}`, async ({ page }) => {
        await boot(page);
        await open(page, body, 'zwei');
        const text = await documentText(page);
        expect(text).not.toBe('einszwei');
        await (await button(page)).click();
        const at = await caretRectAt(page, block(0), 4);
        /* Its dots and its name reach far beyond the letters. */
        const far = (): Promise<number> => marks(page, at, at.x + 100, at.x + 240);
        expect(await far()).toBeGreaterThan(40);

        const line = await client(page, at.x + 100, at.y + at.h / 2);
        await page.mouse.click(line.x, line.y);
        await page.keyboard.press('Delete');
        await settle(page);
        expect(await documentText(page)).toBe('einszwei');
        expect(await far()).toBe(0);
        await page.keyboard.press('Control+KeyZ');
        await settle(page);
        expect(await documentText(page)).toBe(text);
        expect(await far()).toBeGreaterThan(40);
    });
}

test('the break of Ctrl+Enter, on a line of its own', async ({ page }) => {
    await boot(page);
    await open(page, p('eins') + p('zwei'), 'zwei');
    await page.keyboard.press(KEY);
    await caretRectAt(page, block(0), 4);
    await page.keyboard.press('Control+Enter');
    await settle(page);
    await expect(page.locator('.editor-page[data-page-index]')).toHaveCount(2);
    const at = await caretRectAt(page, block(1), 0);
    expect(await marks(page, at, at.x, at.x + 240)).toBeGreaterThan(40);
    const line = await client(page, at.x + 200, at.y + at.h / 2);
    await page.mouse.click(line.x, line.y);
    await page.keyboard.press('Delete');
    await settle(page);
    await expect(page.locator('.editor-page[data-page-index]')).toHaveCount(1);
    expect(await documentText(page)).not.toContain('\f');
});

test('in Arabic the marks stand at the left, where the line ends', async ({ page }) => {
    await boot(page);
    const arabic = (parts: string): string =>
        paragraph(`<w:r><w:rPr><w:rtl/></w:rPr>${parts}</w:r>`, '<w:bidi/>');
    const first = arabic('<w:t>واحد</w:t><w:br w:type="page"/><w:t>اثنان</w:t>');
    await open(page, first, 'اثنان');
    await page.keyboard.press(KEY);
    const [start, end] = (await caretRectsAt(
        page,
        [0, 4 * 2].map((offset) => ({ steps: block(0), offset })),
    )) as [Rect, Rect];
    expect(end.x).toBeLessThan(start.x);
    expect(await marks(page, end, end.x - 240, end.x - 100)).toBeGreaterThan(40);
    expect(await marks(page, start, start.x + 1, start.x + 60)).toBe(0);
    const line = await client(page, end.x - 100, end.y + end.h / 2);
    await page.mouse.click(line.x, line.y);
    await page.keyboard.press('Delete');
    await settle(page);
    expect(await documentText(page)).toBe('واحداثنان');
});

test('review mode records the deleted break; rejecting brings it back', async ({ page }) => {
    await boot(page);
    await open(page, KINDS[0]!.body, 'zwei');
    const original = await saveFile(page);
    await page.keyboard.press(KEY);
    await setTracking(page, true);
    const at = await caretRectAt(page, block(0), 4);
    const line = await client(page, at.x + 100, at.y + at.h / 2);
    await page.mouse.click(line.x, line.y);
    await page.keyboard.press('Delete');
    await settle(page);
    expect((await saveFile(page)).equals(original)).toBe(false);
    await decideAll(page, 'Reject');
    await (await ribbonTool(page, 'Review', 'Track changes')).click();
    await settle(page);
    /* The file is the one that was opened: no mark is in it either. */
    expect((await saveFile(page)).equals(original)).toBe(true);
});

test('a protected document shows its marks and keeps its breaks', async ({ page }) => {
    await boot(page);
    await open(page, KINDS[0]!.body, 'zwei', protectionSettingsXml('readOnly'));
    const text = await documentText(page);
    await (await button(page)).click();
    await expectShown(page, true);
    const at = await caretRectAt(page, block(0), 4);
    expect(await marks(page, at, at.x + 100, at.x + 240)).toBeGreaterThan(40);
    const line = await client(page, at.x + 100, at.y + at.h / 2);
    await page.mouse.click(line.x, line.y);
    await page.keyboard.press('Delete');
    await expect(toast(page)).toContainText(/protected/i);
    expect(await documentText(page)).toBe(text);
});

for (const { name, props, second } of [
    { name: 'left of a paragraph', props: '', second: 'the second' },
    { name: 'right of an Arabic one', props: '<w:bidi/>', second: 'الفقرة الثانية' },
]) {
    test(`a selected floating picture shows its paragraph: ${name}`, async ({ page }) => {
        await boot(page);
        /* It stands far below the paragraph it belongs to. */
        const float = floatingPictureRun('rId5', {
            x: 2_500_000,
            y: 4_000_000,
            cx: 900_000,
            cy: 450_000,
            id: 1,
        });
        const rtl = props && '<w:rPr><w:rtl/></w:rPr>';
        const docx = docxPackage({
            body:
                p('the first') +
                paragraph(`${float}<w:r>${rtl}<w:t>${second}</w:t></w:r>`, props) +
                p('the third') +
                sectPr(1440),
            docRels: [pictureRel],
            media: [picture],
        });
        await openDocx(page, 'anchor.docx', docx);
        const [image] = await waitForImages(page, 1);
        const line = await caretRectAt(page, block(1), 3);
        const margin = 96;

        const anchor = page.locator('.object-anchor');
        await clickRect(page, image!.rect);
        await expect(page.locator('.image-handles')).toBeVisible();
        await expect(anchor).toHaveCount(0);
        await page.keyboard.press(KEY);
        await expectShown(page, true);
        await expect(anchor).toHaveCount(1);
        const card = (await page.locator('.editor-page[data-page-index="0"]').boundingBox())!;
        const box = (await anchor.boundingBox())!;
        const middle = await client(page, line.x, line.y + line.h / 2);
        expect(Math.abs(box.y + box.height / 2 - middle.y)).toBeLessThan(2);
        const [x, width] = [box.x - card.x, card.width];
        if (props) expect([x > width - margin, x < width - margin + 12]).toEqual([true, true]);
        else expect([x + 16 < margin, x + 16 > margin - 12]).toEqual([true, true]);

        /* It goes with the selection. */
        await page.keyboard.press('Escape');
        await expect(anchor).toHaveCount(0);
    });
}
