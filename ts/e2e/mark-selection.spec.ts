import { test, expect, type Locator, type Page } from '@playwright/test';
import { boot, documentText, settle } from './helpers/editor';
import { marksOfSize } from './helpers/outline';

/* Issue #608 — who selects a whole paragraph has its mark (Word's "smart
 * paragraph selection"), and a mark selected alone takes a size at once.
 *
 * Whether a mark was reached is read off the saved file: beside text it has no
 * height (#1232). The canvas is not read: a line's height and place are those
 * of its `.selection-rect` under Ctrl+A, an empty line's height, which is its
 * mark's, is the caret's. */

const SMALL = 8;
const LARGE = 36;

type Box = { x: number; y: number; width: number; height: number };

const input = (page: Page): Locator => page.locator('textarea[data-nge-hidden-input]');
const sizeBox = (page: Page): Locator => page.getByLabel('Font size (pt)');

async function typeParagraphs(page: Page, texts: string[]): Promise<void> {
    await input(page).focus();
    await page.keyboard.press('ControlOrMeta+a');
    await page.keyboard.press('Delete');
    for (const [i, text] of texts.entries()) {
        if (i > 0) await page.keyboard.press('Enter');
        await page.keyboard.type(text);
    }
    await settle(page);
}

/** Ctrl+A, then the boxes of the text of the `n` lines with some, top to bottom.
 *  The mark behind it is coloured too, a space wide, on an empty line alone. */
async function lines(page: Page, n: number): Promise<Box[]> {
    await input(page).focus();
    await page.keyboard.press('ControlOrMeta+a');
    await settle(page);
    const rects = page.locator('.editor-page[data-page-index="0"] .selection-rect');
    const boxes = () =>
        rects.evaluateAll((els) =>
            els
                .map((el) => el.getBoundingClientRect())
                .filter((r) => r.width > r.height)
                .sort((a, b) => a.top - b.top)
                .map(({ x, y, width, height }) => ({ x, y, width: width - height / 4, height })),
        );
    await expect.poll(async () => (await boxes()).length).toBe(n);
    return boxes();
}

const smallMarks = (page: Page): Promise<boolean[]> => marksOfSize(page, SMALL);

const caretHeight = (page: Page): Promise<number> =>
    page
        .locator('.caret')
        .first()
        .evaluate((el) => el.getBoundingClientRect().height);

async function setSize(page: Page, pt: number): Promise<void> {
    const box = sizeBox(page);
    await box.click();
    await box.fill(String(pt));
    await box.press('Enter');
    await expect(input(page)).toBeFocused();
    await settle(page);
}

/** Pull the mouse over `line`, from its first letter to `by` px behind the
 *  end of its text. What `lines` selected is let go first: a press on selected
 *  text takes hold of it (#1239). */
async function dragOver(page: Page, line: Box, by: number): Promise<void> {
    await page.keyboard.press('ArrowRight');
    await settle(page);
    const y = line.y + line.height / 2;
    await page.mouse.move(line.x + 1, y);
    await page.mouse.down();
    await page.mouse.move(line.x + line.width / 2, y, { steps: 4 });
    await page.mouse.move(line.x + line.width + by, y, { steps: 4 });
    await page.mouse.up();
    await settle(page);
}

test('a drag past the end of a paragraph takes its mark, one to its last letter does not', async ({
    page,
}) => {
    await boot(page);
    await typeParagraphs(page, ['first paragraph', 'second paragraph']);
    const before = await lines(page, 2);
    const ratio = SMALL / Number(await sizeBox(page).inputValue());

    await dragOver(page, before[0]!, 40);
    await setSize(page, SMALL);
    const first = await lines(page, 2);
    expect(first[0]!.width).toBeLessThan(before[0]!.width * 0.9);
    expect(first[0]!.height / before[0]!.height).toBeCloseTo(ratio, 1);
    expect(first[1]!.height).toBeCloseTo(before[1]!.height, 0);
    expect(await smallMarks(page)).toEqual([true, false]);

    await dragOver(page, first[1]!, 0);
    await setSize(page, SMALL);
    const second = await lines(page, 2);
    expect(second[1]!.width, 'the text is small').toBeLessThan(before[1]!.width * 0.9);
    expect(second[1]!.height / before[1]!.height).toBeCloseTo(ratio, 1);
    expect(await smallMarks(page), 'its mark is not').toEqual([true, false]);

    /* The mark alone is left: a drag past the text takes it. */
    await dragOver(page, second[1]!, 40);
    await setSize(page, SMALL);
    expect(await smallMarks(page)).toEqual([true, true]);
});

test('Home, Shift+End takes the mark of a paragraph of one line', async ({ page }) => {
    await boot(page);
    await typeParagraphs(page, ['first paragraph', 'second paragraph']);
    const before = await lines(page, 2);
    const ratio = SMALL / Number(await sizeBox(page).inputValue());
    await page.keyboard.press('ControlOrMeta+End');
    await page.keyboard.press('Home');
    await page.keyboard.press('Shift+End');
    await settle(page);
    await setSize(page, SMALL);
    const after = await lines(page, 2);
    expect(after[1]!.height / before[1]!.height).toBeCloseTo(ratio, 1);
    expect(after[0]!.height).toBeCloseTo(before[0]!.height, 0);
    expect(await smallMarks(page)).toEqual([false, true]);
});

test('Ctrl+A in an empty document, then a size: the empty line has it at once', async ({
    page,
}) => {
    await boot(page);
    await typeParagraphs(page, ['']);
    const before = await caretHeight(page);
    const ratio = LARGE / Number(await sizeBox(page).inputValue());

    /* A bare caret selects nothing: the size waits for the text. */
    await setSize(page, LARGE);
    await expect(sizeBox(page)).toHaveValue(String(LARGE));
    expect(await caretHeight(page)).toBeCloseTo(before, 0);

    await page.keyboard.press('ControlOrMeta+a');
    await setSize(page, LARGE);
    await expect.poll(() => caretHeight(page)).toBeGreaterThan(before * ratio * 0.9);
    await expect(sizeBox(page)).toHaveValue(String(LARGE));

    await page.keyboard.press('ControlOrMeta+z');
    await settle(page);
    await expect.poll(() => caretHeight(page)).toBeCloseTo(before, 0);
    await page.keyboard.press('ControlOrMeta+y');
    await page.keyboard.type('large');
    await settle(page);
    expect(await documentText(page)).toBe('large');
    await expect(sizeBox(page)).toHaveValue(String(LARGE));
});

test('a triple-click on an empty line, then a size: the text below moves', async ({ page }) => {
    await boot(page);
    await typeParagraphs(page, ['above', '', 'below']);
    const before = await lines(page, 2);
    const ratio = LARGE / Number(await sizeBox(page).inputValue());
    /* The room between the two lines is the empty one. */
    const gap = before[1]!.y - (before[0]!.y + before[0]!.height);
    const at = { x: before[0]!.x + 3, y: before[0]!.y + before[0]!.height + gap / 2 };
    await page.mouse.click(at.x, at.y, { clickCount: 3 });
    await settle(page);
    await setSize(page, LARGE);
    const after = await lines(page, 2);
    expect(after[0]!.y).toBeCloseTo(before[0]!.y, 0);
    expect(after[1]!.y - before[1]!.y).toBeCloseTo(gap * (ratio - 1), 0);
    expect(after[1]!.height).toBeCloseTo(before[1]!.height, 0);
});

test('a selected mark can be seen, on a blank line and behind text (#1451)', async ({ page }) => {
    await boot(page);
    await typeParagraphs(page, ['some words', '', '', 'more words']);
    const caret = page.locator('.caret').first();
    const end = (await caret.boundingBox())!.x;
    await page.keyboard.press('ControlOrMeta+a');
    await settle(page);
    const rects = page.locator('.editor-page[data-page-index="0"] .selection-rect');
    await expect(rects).toHaveCount(4);
    const boxes = async (): Promise<Box[]> => {
        const all = await Promise.all((await rects.all()).map((r) => r.boundingBox()));
        return all.map((b) => b!).sort((a, b) => a.y - b.y);
    };
    const [first, second, third, last] = await boxes();
    for (const blank of [second!, third!]) {
        expect(blank.x, 'where the text begins').toBeCloseTo(first!.x, 0);
        expect(blank.width, 'as wide as a space').toBeCloseTo(blank.height / 4, 0);
    }
    const behind = last!.x + last!.width - end;
    expect(behind, 'behind the last letter').toBeGreaterThan(last!.height * 0.18);
    expect(behind).toBeLessThan(last!.height * 0.32);

    /* By the keys: the line that is left, not the one the caret comes to. */
    await page.keyboard.press('ControlOrMeta+Home');
    await page.keyboard.press('ArrowDown');
    await page.keyboard.press('Shift+ArrowDown');
    await settle(page);
    await expect(rects).toHaveCount(1);
    expect((await boxes())[0]!.y).toBeCloseTo(second!.y, 0);
    await page.keyboard.press('Shift+ArrowDown');
    await settle(page);
    await expect(rects).toHaveCount(2);
    await page.keyboard.press('Delete');
    await settle(page);
    expect(await documentText(page)).toBe('some words\nmore words');
});
