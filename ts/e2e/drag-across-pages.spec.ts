/* Issue #1178 - a selection dragged from a page to one of another width ends
 * where the pointer is. The pages are centred over each other, and the place
 * was counted from the corner of the page on which the drag began: a landscape
 * page put it 4.3 cm beside the pointer. */
import { expect, test, type Page } from '@playwright/test';
import { boot, scrollViewportTo, settle } from './helpers/editor';
import { documentXml, storedDocx } from './helpers/docx';
import { block, openDocx, p } from './helpers/tables';

/* Both pages are in the window. */
test.use({ viewport: { width: 1400, height: 1500 } });

/** Fifteen words of three letters. */
const LINE = Array.from({ length: 15 }, (_, i) => `w${i + 10}`).join(' ');
const PORTRAIT = '<w:pgSz w:w="11906" w:h="7000"/>';
const LANDSCAPE = '<w:pgSz w:w="16838" w:h="7000" w:orient="landscape"/>';
const MARGINS =
    '<w:pgMar w:top="1440" w:right="1440" w:bottom="1440" w:left="1440" w:header="708" w:footer="708" w:gutter="0"/>';

/** A wide page between two narrower ones, the same line on each. */
async function open(page: Page): Promise<void> {
    await boot(page);
    const ends = (size: string) => p(LINE, `<w:sectPr>${size}${MARGINS}</w:sectPr>`);
    const body =
        ends(PORTRAIT) + ends(LANDSCAPE) + p(LINE) + `<w:sectPr>${PORTRAIT}${MARGINS}</w:sectPr>`;
    await openDocx(page, 'pages.docx', storedDocx(documentXml(body)));
    await expect(page.locator('.editor-page canvas')).toHaveCount(3);
    await scrollViewportTo(page, 0);
    await settle(page);
}

/** In front of the character `at` of the line on page `idx`, client px. */
async function spot(page: Page, idx: number, at: number): Promise<{ x: number; y: number }> {
    const pos = { path: { steps: block(idx) }, offset: at };
    await page.evaluate(
        (range) => (window as any).__dispatch({ type: 'SET_SELECTION', range, caret: range.start }),
        { start: pos, end: pos },
    );
    await settle(page);
    const caret = (await page
        .locator(`.editor-page[data-page-index="${idx}"] .caret`)
        .boundingBox())!;
    return { x: caret.x, y: caret.y + caret.height / 2 };
}

/** What is selected, as `Ctrl+C` takes it. */
const selected = (page: Page) =>
    page.evaluate(async () => {
        const e = await (window as any).__dispatch({ type: 'GET_SELECTION_AS_CLIPBOARD' });
        return e.plain as string;
    });

type Place = readonly [page: number, at: number];

/** Pulls the selection from one place to another, the button down at the last
 *  of `presses`. */
async function pull(page: Page, from: Place, to: Place, presses = 1): Promise<string> {
    const end = await spot(page, ...to);
    const start = await spot(page, ...from);
    await page.mouse.move(start.x, start.y);
    for (let i = 1; i <= presses; i++) {
        await page.mouse.down({ clickCount: i });
        if (i < presses) await page.mouse.up({ clickCount: i });
    }
    await page.mouse.move((start.x + end.x) / 2, (start.y + end.y) / 2, { steps: 4 });
    await page.mouse.move(end.x, end.y, { steps: 4 });
    await page.mouse.up({ clickCount: presses });
    await settle(page);
    return (await selected(page)).trim();
}

const onto = `${LINE.slice(30)}\n${LINE.slice(0, 14)}`;
for (const [name, from, to, text] of [
    ['a portrait page onto a landscape one', [0, 30], [1, 14], onto],
    ['a landscape page onto a portrait one', [1, 30], [2, 14], onto],
    ['a landscape page back onto the portrait one', [1, 14], [0, 30], onto],
    ['the first page over the wide one onto the last', [0, 54], [2, 5], `${LINE.slice(54)}\n${LINE}\n${LINE.slice(0, 5)}`],
] as const) {
    test(`a drag from ${name}`, async ({ page }) => {
        await open(page);
        expect(await pull(page, from, to)).toBe(text.trim());
    });
}

test('a drag by words onto a wider page', async ({ page }) => {
    await open(page);
    expect(await pull(page, [0, 17], [1, 30], 2)).toBe(`${LINE.slice(16)}\n${LINE.slice(0, 31)}`);
});

test('a drag in a header stays in it, wherever the pointer goes', async ({ page }) => {
    await open(page);
    const first = page.locator('.editor-page[data-page-index="0"]');
    const card = (await first.boundingBox())!;
    await page.mouse.dblclick(card.x + 200, card.y + 50);
    await expect(first.locator('.caret')).toBeVisible();
    await page.keyboard.type('head of the page');
    const start = (await first.locator('.caret').boundingBox())!;
    const below = await page.locator('.editor-page[data-page-index="1"]').boundingBox();
    await page.mouse.move(start.x, start.y + start.height / 2);
    await page.mouse.down();
    await page.mouse.move(card.x + 100, start.y + start.height / 2, { steps: 4 });
    await page.mouse.move(card.x + 100, below!.y + 120, { steps: 4 });
    await page.mouse.up();
    await settle(page);
    expect('head of the page').toContain(await selected(page));
});
