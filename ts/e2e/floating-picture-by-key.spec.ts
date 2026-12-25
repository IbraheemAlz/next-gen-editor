import { test, expect, type Locator, type Page } from '@playwright/test';
import { boot, burst, settle } from './helpers/editor';
import { images, waitForImages } from './helpers/images';
import { outline, savedXml } from './helpers/outline';
import { REL, docxPackage, floatingPictureRun, sectPr, type Rel } from './helpers/picture-docx';
import { open, picture, pictureRel } from './helpers/picture-places';
import { toldSelection, watchSelection } from './helpers/selection';
import { handles } from './helpers/text-boxes';

/* Issue #1453 — a picture, shape or text box the text flows around stands in no
 * line: Shift and an arrow step over it, and no other key led to it. Ctrl+Alt+5,
 * Word's key, selects the one nearest to the caret. The keyboard alone. */

test.describe.configure({ timeout: 180_000 });

const KEY = 'Control+Alt+5';
const INPUT = 'textarea[data-nge-hidden-input]';

const run = (text: string, rpr = ''): string =>
    `<w:r>${rpr && `<w:rPr>${rpr}</w:rPr>`}<w:t xml:space="preserve">${text}</w:t></w:r>`;
const line = (inside: string, ppr = ''): string =>
    `<w:p>${ppr && `<w:pPr>${ppr}</w:pPr>`}${inside}</w:p>`;
const arabic = (inside: string): string => line(inside, '<w:bidi/>');
/** A picture 1 in x 1/2 in, an inch apart from the one before, out of the way of
 *  the text. */
const float = (nth: number): string =>
    floatingPictureRun('rId5', {
        x: 914_400 * 4,
        y: 914_400 * (2 + nth),
        cx: 914_400,
        cy: 457_200,
        id: 10 + nth,
    });

const LTR =
    line(run('first')) + line(float(1) + run('one')) + line(float(2) + run('two')) + line(run('last'));
const word = (text: string): string => run(text, '<w:rtl/>');
const RTL =
    arabic(word('الأول')) +
    arabic(float(1) + word('واحد')) +
    arabic(float(2) + word('اثنان')) +
    arabic(word('الأخير'));

const HEADER: Rel = ['rId7', `${REL}header`, 'header1.xml'];

/** The document, the caret at its start. */
async function start(page: Page, body: string, header?: string): Promise<void> {
    await boot(page);
    const reference = '<w:headerReference w:type="default" r:id="rId7"/>';
    const bytes = docxPackage({
        body: body + sectPr(1440, header && reference),
        docRels: [pictureRel, ...(header ? [HEADER] : [])],
        ...(header ? { header: { xml: header, rels: [pictureRel] } } : {}),
        media: [picture],
    });
    await open(page, bytes);
    await page.locator(INPUT).focus();
    await page.keyboard.press('Control+Home');
    await settle(page);
    await watchSelection(page);
}

/** The paragraph the selected object is anchored in, or what is selected. The
 *  page asks for the pictures there are before it selects one. */
async function selected(page: Page): Promise<number | string> {
    const told = () => page.evaluate(() => (window as any).__told.length as number);
    await expect.poll(told, 'something is selected').toBeGreaterThan(0);
    const s = await toldSelection(page);
    const [step] = s.range.start.path.steps;
    return s.selection_kind.kind === 'OBJECT' ? step.idx : s.selection_kind.kind;
}

async function press(page: Page, key: string): Promise<number | string> {
    await page.keyboard.press(key);
    return selected(page);
}

const pictureTab = (page: Page): Locator => page.getByRole('tab', { name: 'Picture', exact: true });

for (const [direction, body, typed, there] of [
    ['left to right', LTR, 'Z', 'Z[picture]one'],
    ['right to left', RTL, 'ز', 'ز[picture]واحد'],
] as const) {
    test(`the nearest picture, then the next one, then back to the text, ${direction}`, async ({
        page,
    }) => {
        await start(page, body);
        expect(await press(page, KEY), 'the first one behind the caret').toBe(1);
        await expect(handles(page)).toHaveCount(1);
        await expect(pictureTab(page)).toHaveCount(1);

        /* What a selected one does already: the arrows move it, Tab goes on. */
        const at = async (): Promise<number> => {
            const all = await images(page);
            return all.find((im) => im.path.steps[0]!.idx === 1)!.rect.x;
        };
        const x = await at();
        await page.keyboard.press('ArrowRight');
        await expect.poll(at).toBeGreaterThan(x);
        await page.keyboard.press('Control+z');
        await expect.poll(at).toBe(x);
        await expect(handles(page)).toHaveCount(1);
        await toldSelection(page);
        expect(await press(page, 'Tab')).toBe(2);
        expect(await press(page, 'Shift+Tab')).toBe(1);
        expect(await press(page, KEY), 'again: the next one').toBe(2);
        expect(await press(page, 'Shift+Tab')).toBe(1);

        expect(await press(page, 'Escape')).toBe('LINEAR');
        await expect(handles(page)).toHaveCount(0);
        await page.keyboard.type(typed);
        await settle(page);
        expect(outline(await savedXml(page))[1]).toBe(there);

        /* None is behind the caret: the last one in front of it. */
        await page.keyboard.press('Control+End');
        await settle(page);
        await toldSelection(page);
        expect(await press(page, KEY)).toBe(2);
    });
}

/* The page has heard no answer to the first key when the second comes. */
test('it is the picture nearest to where the caret is by then', async ({ page }) => {
    await start(page, LTR);
    await burst(page, [
        { key: 'ArrowDown' },
        { key: 'ArrowDown' },
        { key: '5', code: 'Digit5', ctrl: true, alt: true },
    ]);
    await expect(handles(page)).toHaveCount(1);
    expect(await selected(page)).toBe(2);
});

test('in a header the pictures of the header, and none is no error', async ({ page }) => {
    await start(page, line(run('body')), line(run('head') + float(0)));
    /* The body has none. */
    await page.keyboard.press(KEY);
    await settle(page);
    await expect(handles(page)).toHaveCount(0);
    await page.keyboard.type('a ');
    expect(outline(await savedXml(page))[0]).toBe('a body');

    const card = (await page.locator('.editor-page[data-page-index="0"]').boundingBox())!;
    await page.mouse.dblclick(card.x + card.width / 2, card.y + 30);
    await expect(page.locator('.story-band')).toHaveCount(1);
    await waitForImages(page, 1);
    expect(await press(page, KEY)).toBe(0);
    await expect(handles(page)).toHaveCount(1);
    expect(await press(page, 'Escape')).toBe('LINEAR');
    await expect(page.locator('.story-band'), 'still in the header').toHaveCount(1);
});
