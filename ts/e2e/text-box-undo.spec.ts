import { test, expect, type Page } from '@playwright/test';
import { boot, ribbonTool, scrollViewportTo, settle } from './helpers/editor';

/* Issue #787 — Undo / Redo of what was written in a text box stay in THAT box,
 * whatever went on in front of it.
 *
 * The open box is addressed by its anchor, a position in the body, and the
 * undo stack is shared with the body. A Ctrl+Z that reaches a body edit made
 * before the box was entered moves the anchor: the next keystroke then went
 * into the box of the paragraph that took its place. Such a step now leads out
 * of the box, to where it was made, as in Word for the web (issue #1354,
 * `undo-place.spec.ts`).
 *
 * Every action under test is a real input: clicks into the page and into the
 * box, keys and Ctrl+Z / Ctrl+Y through the hidden textarea. `__dispatch`
 * only opens the text. The boxes are read from the accessibility mirror (one
 * `role="group"` region per box, in document order). */

/* A long paragraph, so the box in front of it (2 x 1 in) ends beside it. */
const LONG = 'The first host paragraph runs on beside its text box. '.repeat(12).trim();

/** A page-local point, CSS px at 100 %. */
interface At {
    x: number;
    y: number;
}

async function click(page: Page, at: At): Promise<void> {
    await scrollViewportTo(page, 0);
    const card = (await page.locator('.editor-page[data-page-index="0"]').boundingBox())!;
    await page.mouse.click(card.x + at.x, card.y + at.y);
}

const caret = (page: Page): Promise<At> =>
    page
        .locator('.editor-page[data-page-index="0"] .caret')
        .evaluate((el) => ({ x: parseFloat(el.style.left), y: parseFloat(el.style.top) }));

/** The mirror follows the replies, a little behind them. */
const expectBoxes = (page: Page, says: string[]): Promise<void> =>
    expect(page.locator('.a11y-mirror > [role="group"]')).toHaveText(says);

const expectParagraph = (page: Page, nth: number, text: string): Promise<void> =>
    expect(page.locator('.a11y-mirror > p').nth(nth)).toHaveText(text);

const isOpen = (page: Page) => page.getByRole('button', { name: 'Close text box editing' });

/** Insert a text box at the caret with the toolbar, type `text`, close it.
 *  Answers where its text starts. The button takes the caret the shell knows
 *  of, so the keys that placed it must have been answered. */
async function addBox(page: Page, text: string): Promise<At> {
    await settle(page);
    await (await ribbonTool(page, 'Insert', 'Insert text box')).click();
    await expect(isOpen(page)).toBeVisible();
    await settle(page);
    const start = await caret(page);
    await page.locator('textarea[data-nge-hidden-input]').focus();
    await page.keyboard.type(text);
    await isOpen(page).click();
    await expect(isOpen(page)).toHaveCount(0);
    await settle(page);
    return start;
}

/** The first line's `alpha`, `beta`, then two paragraphs with a box at their
 *  start. Answers where the first box's text starts. */
async function twoBoxes(page: Page): Promise<At> {
    await boot(page);
    const opened = await page.evaluate(
        (text) =>
            (window as any).__dispatch({
                type: 'OPEN_DOCUMENT',
                bytes: new TextEncoder().encode(text),
                format: 'plain_text',
                name: 'boxes.txt',
            }),
        `alpha\nbeta\n${LONG}\nsecond host`,
    );
    expect(opened.type).toBe('DOCUMENT_LOADED');
    await settle(page);
    await click(page, ALPHA);
    await page.keyboard.press('ArrowDown');
    await page.keyboard.press('ArrowDown');
    await page.keyboard.press('Home');
    const first = await addBox(page, 'one');
    await page.locator('textarea[data-nge-hidden-input]').focus();
    await page.keyboard.press('Control+End');
    await page.keyboard.press('Home');
    await addBox(page, 'two');
    await expectBoxes(page, ['one', 'two']);
    return first;
}

/** In the first line, `alpha`. */
const ALPHA: At = { x: 96 + 10, y: 96 + 8 };

/** Click into the first box and go to the start of its text. The box is an
 *  inch high, so the click hits it a line further up or down too. */
async function enterFirstBox(page: Page, first: At): Promise<void> {
    await click(page, { x: first.x + 60, y: first.y + 34 });
    await expect(isOpen(page)).toBeVisible();
    await page.keyboard.press('Home');
}

test('Ctrl+Z past the typing in a box goes on where the text was merged (#787)', async ({ page }) => {
    test.setTimeout(60_000);
    const first = await twoBoxes(page);

    /* A body edit first: Delete at the end of `alpha` takes `beta` in. */
    await click(page, ALPHA);
    await page.keyboard.press('End');
    await page.keyboard.press('Delete');
    await settle(page);
    await expectParagraph(page, 0, 'alphabeta');

    await enterFirstBox(page, first);
    await page.keyboard.type('X');
    await settle(page);
    await expectBoxes(page, ['Xone', 'two']);

    /* The typing goes in the box, the merge behind `alpha`. */
    await page.keyboard.press('Control+z');
    await settle(page);
    await expect(isOpen(page)).toBeVisible();
    await page.keyboard.press('Control+z');
    await settle(page);
    await expectParagraph(page, 1, 'beta');
    await expect(isOpen(page)).toHaveCount(0);
    await page.keyboard.type('!');
    await settle(page);
    await expectParagraph(page, 0, 'alpha!');
    await expectBoxes(page, ['one', 'two']);

    /* The box again, a paragraph further down now: its steps are its own. */
    await enterFirstBox(page, first);
    await page.keyboard.type('Y');
    await settle(page);
    await expectBoxes(page, ['Yone', 'two']);
    await page.keyboard.press('Control+z');
    await page.keyboard.press('Control+y');
    await page.keyboard.type('Z');
    await settle(page);
    await expectBoxes(page, ['YZone', 'two']);
    await expectParagraph(page, 1, 'beta');
});

test('Ctrl+Z of an Enter in front of the open text box goes into neither box (#787)', async ({
    page,
}) => {
    test.setTimeout(60_000);
    const first = await twoBoxes(page);
    await click(page, ALPHA);
    await page.keyboard.press('End');
    await page.keyboard.press('Enter');
    await settle(page);
    await expectParagraph(page, 2, 'beta');

    await enterFirstBox(page, first);
    await page.keyboard.press('Control+z');
    await settle(page);
    await expectParagraph(page, 1, 'beta');
    await page.keyboard.type('X');
    await settle(page);
    await expectParagraph(page, 0, 'alphaX');
    await expectBoxes(page, ['one', 'two']);
});
