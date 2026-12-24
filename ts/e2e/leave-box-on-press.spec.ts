import { test, expect, type Locator, type Page } from '@playwright/test';
import { boot, openTab, settle } from './helpers/editor';
import { replyTo } from './helpers/replies';
import { block, caretRectAt, client } from './helpers/tables';

/* A toolbar box applies its text when the user leaves it, and a press on the
 * page is how most people leave it. By itself the browser moves the focus only
 * after the page has seen the press, so the engine had the caret in the clicked
 * paragraph already, and that one got the size or the gap. Real mouse, real
 * order of events; without `leaveOnPress` the tests about the page fail. */

test.use({ viewport: { width: 1280, height: 1000 } });

const size = (page: Page): Locator => page.getByLabel('Font size (pt)');
const after = (page: Page): Locator => page.getByLabel('Spacing after (pt)', { exact: true });

/** `word` and `other`, a paragraph each, the first selected. Gives a place in
 *  the second one for the mouse. */
async function wordSelected(page: Page): Promise<{ x: number; y: number }> {
    await boot(page);
    await page.keyboard.press('ControlOrMeta+a');
    await page.keyboard.type('word');
    await page.keyboard.press('Enter');
    await page.keyboard.type('other');
    await settle(page);
    const other = await caretRectAt(page, block(1), 3);
    const at = await client(page, other.x, other.y + other.h / 2);
    await page.keyboard.press('ControlOrMeta+Home');
    await page.keyboard.press('Shift+End');
    await settle(page);
    return at;
}

/** What text at `offset` of paragraph `idx` looks like (moves the caret). */
async function look(
    page: Page,
    idx: number,
    offset: number,
): Promise<{ size: number; bold: boolean }> {
    return page.evaluate(async (at) => {
        const evt = await (window as any).__dispatch({
            type: 'SET_SELECTION',
            range: { start: at, end: at },
            caret: at,
        });
        const { font_size, bold } = evt.attrs_at_caret;
        return { size: font_size, bold: bold ?? false };
    }, { path: { steps: block(idx) }, offset });
}

test('a size goes to the text it was typed for, not to the place clicked', async ({ page }) => {
    const other = await wordSelected(page);
    const old = await size(page).inputValue();
    await size(page).fill('28');
    await page.mouse.click(other.x, other.y);
    await settle(page);
    await expect(size(page), 'the box shows the text clicked').toHaveValue(old);

    await page.keyboard.type('X');
    await settle(page);
    expect((await look(page, 0, 4)).size, 'word').toBe(28);
    expect((await look(page, 1, 4)).size, 'X, typed where the user clicked').toBe(Number(old));

    /* Applied once: the X and the size are two steps back. */
    await page.keyboard.press('ControlOrMeta+z');
    await page.keyboard.press('ControlOrMeta+z');
    await settle(page);
    expect((await look(page, 0, 4)).size).toBe(Number(old));
});

test('a gap typed for a footnote does not land in the body text clicked', async ({ page }) => {
    const other = await wordSelected(page);
    await openTab(page, 'Layout');
    const old = await after(page).inputValue();
    await openTab(page, 'References');
    await page.getByRole('button', { name: 'Insert footnote' }).click();
    await page.keyboard.type('note');
    await settle(page);
    await openTab(page, 'Layout');
    await after(page).fill('30');
    const applied = await replyTo(page, ['SET_PARAGRAPH_SPACING'], () =>
        page.mouse.click(other.x, other.y),
    );
    expect(applied).toMatchObject({
        editing_story: { area: 'Footnote' },
        paragraph_spacing: { after_pt: 30 },
    });
    await settle(page);
    await expect(after(page), 'the box shows the paragraph clicked').toHaveValue(old);
});

test('a press on a button applies the size and still does its own work', async ({ page }) => {
    await wordSelected(page);
    await size(page).fill('28');
    await page.getByRole('button', { name: 'Bold', exact: true }).click();
    await settle(page);
    expect(await look(page, 0, 4)).toEqual({ size: 28, bold: true });
    expect((await look(page, 1, 5)).bold).toBe(false);
});
