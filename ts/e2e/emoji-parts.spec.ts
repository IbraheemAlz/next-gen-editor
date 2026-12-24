import { test, expect, type Page } from '@playwright/test';
import { boot, documentText, settle } from './helpers/editor';
import { caretBox } from './helpers/images';

/* Issue #908 - the emoji face is 11 MB. It comes in files of at most 2 MB, and
 * a document fetches the ones that have its emoji: a person with a rocket is
 * one picture, so ONE file has to have both. The evidence for one picture is
 * the caret's way over it, that of any emoji. */

/** The emoji files fetched so far, by number, with their sizes. */
function watchEmoji(page: Page): Map<string, number> {
    const files = new Map<string, number>();
    page.on('response', (r) => {
        const part = /NotoColorEmoji-(\d+)\.ttf/.exec(r.url())?.[1];
        if (part) files.set(part, Number(r.headers()['content-length']));
    });
    return files;
}

/** Type `emoji` and answer how far the caret went. */
async function typed(page: Page, emoji: string): Promise<number> {
    const from = (await caretBox(page))!.x;
    await page.keyboard.insertText(emoji);
    await settle(page);
    await page.evaluate(() => (window as any).__fontRegistry.settled());
    await settle(page);
    return (await caretBox(page))!.x - from;
}

test('an emoji brings the one file that has it', async ({ page }) => {
    const files = watchEmoji(page);
    await boot(page);
    await page.locator('textarea[data-nge-hidden-input]').focus();
    await page.keyboard.press('ControlOrMeta+a');
    await page.keyboard.insertText('Hi ');
    const smile = await typed(page, '\u{1F600}');
    expect([...files.keys()]).toEqual(['1']);

    /* What people use most is in the same file. */
    for (const emoji of ['\u{1F44D}\u{1F3FD}', '\u2764\uFE0F', '1\uFE0F\u20E3', '\u{1F389}']) {
        expect(await typed(page, emoji), emoji).toBeCloseTo(smile, 1);
    }
    expect([...files.keys()]).toEqual(['1']);

    const others = ['\u{1F469}\u200D\u{1F680}', '\u{1F1F8}\u{1F1E6}'];
    for (const [i, emoji] of others.entries()) {
        expect(await typed(page, emoji), emoji).toBeCloseTo(smile, 1);
        expect(files.size, 'one more file').toBe(2 + i);
    }
    for (const size of files.values()) expect(size).toBeLessThanOrEqual(2_000_000);
    await expect(page.locator('[data-kind="missing-font"]')).toHaveCount(0);
    expect(await documentText(page)).toContain(others.join(''));
});

test('a sequence nobody draws as one is its pictures, and no notice', async ({ page }) => {
    await boot(page);
    await page.locator('textarea[data-nge-hidden-input]').focus();
    await page.keyboard.press('ControlOrMeta+a');
    await page.keyboard.insertText('Hi ');
    const smile = await typed(page, '\u{1F600}');
    const both = await typed(page, '\u{1F469}\u200D\u{1F418}');
    expect(both).toBeCloseTo(2 * smile, 1);
    await expect(page.locator('[data-kind="missing-font"]')).toHaveCount(0);
});

/* The picker shows the system's emoji where it has some; its list of fonts
 * ends in this family. */
test('the font of Insert > Emoji has the same files, each when it is shown', async ({ page }) => {
    const files = watchEmoji(page);
    await boot(page);
    const show = (text: string) =>
        page.evaluate((t) => {
            const shown = document.createElement('span');
            shown.style.fontFamily = '"NGE Emoji"';
            shown.textContent = t;
            document.body.append(shown);
        }, text);
    await show('\u2764\uFE0F');
    await expect.poll(() => [...files.keys()], 'two files have a heart').toEqual(['1']);
    await show('\u{1F1F8}\u{1F1E6}');
    await expect.poll(() => files.size).toBe(2);
});
