import { test, expect, type Page } from '@playwright/test';
import { boot, ribbonTool, settle, viewportScroll } from './helpers/editor';

/* Issue #133 — between a reference and its note with the mouse and the keys: a
 * double-click on either mark, Ctrl+F8, Escape, the Close button; and the view
 * goes along. The rules (cells, right to left, review views):
 * `note_nav_tests.rs`. */

const closeNote = (page: Page) => page.getByRole('button', { name: 'Close footnote editing' });
const paragraph = (page: Page) => page.locator('.a11y-mirror p').first();
const note = (page: Page) => page.locator('.a11y-mirror [role="doc-footnote"]');

async function caretBox(page: Page) {
    await settle(page);
    const box = await page.locator('.caret').boundingBox();
    expect(box).not.toBeNull();
    return box!;
}

/** "one¹ two" with the text "note" in the note; the caret is in the text. */
async function withNote(page: Page): Promise<void> {
    await boot(page);
    await page.keyboard.press('Control+a');
    await page.keyboard.type('one');
    await (await ribbonTool(page, 'References', 'Insert footnote')).click();
    await expect(closeNote(page)).toBeVisible();
    await page.keyboard.type('note');
    await page.keyboard.press('Escape');
    await expect(closeNote(page)).toHaveCount(0);
}

test('a double-click on a mark goes to the note and back', async ({ page }) => {
    test.setTimeout(60_000);
    await withNote(page);
    /* The caret is right behind the reference. */
    const mark = await caretBox(page);
    await page.keyboard.type(' two');
    await settle(page);
    await page.mouse.dblclick(mark.x - 2, mark.y + mark.height / 2);
    await expect(closeNote(page)).toBeVisible();
    await page.keyboard.type('my ');
    await expect(note(page)).toContainText('my note');

    await page.keyboard.press('Home');
    const own = await caretBox(page);
    await page.mouse.dblclick(own.x + 2, own.y + own.height / 2);
    await expect(closeNote(page)).toHaveCount(0);
    await page.keyboard.type('!');
    await expect(paragraph(page)).toHaveText(/^one1?! two$/);
});

test('Ctrl+F8, Escape and Close lead back behind the reference', async ({ page }) => {
    test.setTimeout(60_000);
    /* The whole page is in view: nothing scrolls. */
    await page.setViewportSize({ width: 1280, height: 1700 });
    await withNote(page);
    await page.keyboard.press('Control+F8');
    await expect(closeNote(page)).toBeVisible();
    await page.keyboard.type('a ');
    await page.keyboard.press('Control+F8');
    await expect(closeNote(page)).toHaveCount(0);
    await page.keyboard.type('1');

    /* Away from a reference it does nothing. */
    await page.keyboard.press('Control+F8');
    await page.keyboard.type('2');
    await expect(paragraph(page)).toHaveText(/^one1?12$/);

    /* Entered from anywhere, the note is left behind its reference. */
    await page.keyboard.press('ArrowLeft');
    await page.keyboard.press('ArrowLeft');
    await page.keyboard.press('Control+F8');
    await expect(closeNote(page)).toBeVisible();
    const inNote = await caretBox(page);
    await page.keyboard.press('Escape');
    await page.keyboard.press('Control+Home');
    await settle(page);
    await page.mouse.click(inNote.x + 3, inNote.y + inNote.height / 2);
    await closeNote(page).click();
    await expect(closeNote(page)).toHaveCount(0);
    await page.keyboard.type('x');
    await expect(paragraph(page)).toHaveText(/^one1?x12$/);
    await expect(note(page)).toContainText('a note');
});

test('resting on a reference shows its note', async ({ page }) => {
    test.setTimeout(60_000);
    await withNote(page);
    const mark = await caretBox(page);
    const tip = page.getByRole('tooltip');
    await page.mouse.move(mark.x - 2, mark.y + mark.height / 2, { steps: 3 });
    await expect(tip).toHaveText('note');
    await page.mouse.move(mark.x + 60, mark.y + mark.height / 2);
    await expect(tip).toHaveCount(0);
});

test('the view goes along to the note and back', async ({ page }) => {
    test.setTimeout(60_000);
    await page.setViewportSize({ width: 1280, height: 600 });
    await withNote(page);
    const inView = async () => {
        await expect
            .poll(async () => {
                const box = await caretBox(page);
                return box.y > 100 && box.y + box.height < 600;
            })
            .toBe(true);
        return caretBox(page);
    };
    const scroll = async () => (await viewportScroll(page)).scrollTop;
    await inView();
    const top = await scroll();
    await page.keyboard.press('Control+F8');
    await inView();
    const down = await scroll();
    expect(down).toBeGreaterThan(top);
    await page.keyboard.press('Control+F8');
    await inView();
    expect(await scroll()).toBeLessThan(down);
});
