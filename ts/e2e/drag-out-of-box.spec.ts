import { test, expect, type Locator, type Page } from '@playwright/test';
import { boot, documentText, ribbonTool, settle } from './helpers/editor';

/* Issue #1136 — the text of a box is marked by dragging, and the button comes
 * up wherever the pointer is by then: over the page, over an empty part of the
 * ribbon, outside the window. The box keeps the keys. They used to go to the
 * document, where the next letter replaced the text selected there. */

test.use({ viewport: { width: 1280, height: 900 } });

const TEXT = 'one two three';

/** The text with `two` selected: what a stray letter would replace. */
async function wordSelected(page: Page): Promise<void> {
    await boot(page);
    await page.keyboard.press('ControlOrMeta+a');
    await page.keyboard.type(TEXT);
    await page.keyboard.press('ControlOrMeta+ArrowLeft');
    await page.keyboard.press('ControlOrMeta+ArrowLeft');
    for (let i = 0; i < 3; i++) await page.keyboard.press('Shift+ArrowRight');
    await settle(page);
}

/** A place on the paper, far from every box. */
async function onThePage(page: Page): Promise<{ x: number; y: number }> {
    const paper = await page.locator('.editor-page[data-page-index="0"]').boundingBox();
    return { x: paper!.x + paper!.width / 2, y: paper!.y + 300 };
}

/** Press in the middle of `box`, let go at `to`. */
async function dragOut(page: Page, box: Locator, to: { x: number; y: number }): Promise<void> {
    const from = await box.boundingBox();
    await page.mouse.move(from!.x + from!.width / 3, from!.y + from!.height / 2);
    await page.mouse.down();
    await page.mouse.move((from!.x + to.x) / 2, (from!.y + to.y) / 2);
    await page.mouse.move(to.x, to.y);
    await page.mouse.up();
}

/** The boxes one types into, and how each is reached. */
const BOXES: Record<string, (page: Page) => Promise<Locator>> = {
    'the size box': async (page) => ribbonTool(page, 'Home', 'Font size (pt)', 'spinbutton'),
    'the search pane': async (page) => {
        await page.keyboard.press('ControlOrMeta+f');
        const box = page.getByRole('textbox', { name: 'Search in document' });
        await expect(box).toBeFocused();
        await box.fill('zebra');
        return box;
    },
    'the page number': async (page) => {
        await page.getByRole('button', { name: /Go to page$/ }).click();
        const box = page.getByRole('dialog', { name: 'Go to page' }).getByRole('textbox');
        /* A press on text that is selected would drag that text. */
        await box.click();
        return box;
    },
    'a search in a box of the ribbon': async (page) => {
        await (await ribbonTool(page, 'Insert', 'Insert symbol')).click();
        const box = page.getByRole('searchbox', { name: 'Search symbols by name' });
        await box.fill('arrow');
        return box;
    },
    'an answer to a comment': async (page) => {
        await page.evaluate(async () => {
            const dispatch = (window as any).__dispatch;
            await dispatch({ type: 'INSERT_COMMENT', author: 'Reviewer', text: 'Why two?' });
        });
        await page.getByRole('button', { name: 'Reply to comment' }).click();
        const box = page.getByPlaceholder('Reply…');
        await box.fill('because');
        return box;
    },
};

for (const [name, open] of Object.entries(BOXES)) {
    test(`${name} keeps the keys when the drag that marks its text ends on the page`, async ({
        page,
    }) => {
        await wordSelected(page);
        const box = await open(page);
        const before = await box.inputValue();
        await dragOut(page, box, await onThePage(page));
        await settle(page);
        await expect(box).toBeFocused();
        await page.keyboard.type('7');
        await settle(page);
        await expect(box).toBeFocused();
        /* Headless Chrome types nothing into a number box with a list. */
        if (name !== 'the size box') expect(await box.inputValue()).not.toBe(before);
        expect(await documentText(page)).toBe(TEXT);
    });
}

test('a drag that ends outside the window leaves the keys in the box', async ({ page }) => {
    await wordSelected(page);
    const box = await BOXES['the search pane']!(page);
    await dragOut(page, box, { x: -30, y: 400 });
    await expect(box).toBeFocused();
    await page.keyboard.type('7');
    await expect(box).toHaveValue(/7/);
    expect(await documentText(page)).toBe(TEXT);
});

test('a click on a tool still gives the keys back to the document', async ({ page }) => {
    await wordSelected(page);
    /* The size box has the focus, and the word is still selected. */
    await (await BOXES['the size box']!(page)).click();
    await (await ribbonTool(page, 'Home', 'Bold')).click();
    await page.keyboard.type('X');
    await settle(page);
    expect(await documentText(page)).toBe('one X three');
});

test('a drag that began beside the page ends over a box: one types on in the document', async ({
    page,
}) => {
    await wordSelected(page);
    const paper = await page.locator('.editor-page[data-page-index="0"]').boundingBox();
    const box = await BOXES['the size box']!(page);
    const to = await box.boundingBox();
    await page.mouse.move(paper!.x - 40, paper!.y + 200);
    await page.mouse.down();
    await page.mouse.move(to!.x + 5, to!.y + 5);
    await page.mouse.up();
    await page.keyboard.type('X');
    await settle(page);
    expect(await documentText(page)).toBe('one X three');
});
