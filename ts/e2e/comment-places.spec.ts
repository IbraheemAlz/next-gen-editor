import { test, expect, type Locator, type Page } from '@playwright/test';
import { storyCommentsDocx } from './helpers/comment-docx';
import { boot, ribbonTool, rightToLeftHost, settle } from './helpers/editor';
import { saveFile } from './helpers/files';
import { openThroughFileMenu, partXml } from './helpers/review';

/* Where a comment stands. Issue #264 - a file brings comments into its header
 * and its notes: the column lists them with their place, goes there, and what
 * is done with them is in the saved part. Issue #1166 - all of it works while a
 * header is open. Issue #692 - a comment whose text is deleted stays and says
 * so. Issue #465 - the line and the highlight of a comment, right to left too.
 * Real clicks and keys; `__dispatch` only reads the selection back. */

const cards = (page: Page): Locator => page.locator('.nge-cm__card');
const card = (page: Page, text: string): Locator => cards(page).filter({ hasText: text });
const place = (of: Locator): Locator => of.locator('.nge-cm__place');
const input = (page: Page): Locator => page.locator('textarea[data-nge-hidden-input]');
const button = (of: Locator, name: string): Locator =>
    of.getByRole('button', { name, exact: true });

async function selectedText(page: Page): Promise<string> {
    return page.evaluate(async () => {
        const clip = await (window as any).__dispatch({
            type: 'GET_SELECTION_AS_CLIPBOARD',
            include_docx: false,
        });
        return clip.plain as string;
    });
}

/** Go to a comment through its card. What is there: the text that is selected
 *  now, or the line from the caret on. */
async function goTo(page: Page, text: string): Promise<string> {
    await button(card(page, text), 'Go to comment').click();
    await expect(card(page, text)).toHaveClass(/nge-cm__card--active/);
    const selected = await selectedText(page);
    if (selected !== '') return selected;
    await input(page).focus();
    await page.keyboard.press('Shift+End');
    await settle(page);
    return selectedText(page);
}

/** What of `line`, the whole document, its one comment is on. */
async function commentedText(page: Page, line: string): Promise<string> {
    const [row] = await page.evaluate(() => (window as any).__engineClient.commentsSnapshot());
    return Buffer.from(line).subarray(row.start_offset, row.end_offset).toString();
}

/** `line` as the whole document. */
async function typed(page: Page, line: string): Promise<void> {
    await input(page).focus();
    await page.keyboard.press('ControlOrMeta+a');
    await page.keyboard.press('Delete');
    await page.keyboard.type(line);
}

/** Write `comment` about what is selected through Review > New Comment. */
async function comments(page: Page, comment: string): Promise<void> {
    await settle(page);
    await (await ribbonTool(page, 'Review', 'New comment')).click();
    await page.getByPlaceholder('Comment text…').fill(comment);
    await page.getByRole('button', { name: 'Comment', exact: true }).click();
    await expect(card(page, comment)).toBeVisible();
}

const forward = (line: string): string => (/[\u0600-\u06ff]/.test(line) ? 'Left' : 'Right');

/** Type `line` and comment its last word. */
async function commented(page: Page, line: string, comment: string): Promise<void> {
    await typed(page, line);
    const back = forward(line) === 'Left' ? 'Right' : 'Left';
    await page.keyboard.press(`ControlOrMeta+Shift+Arrow${back}`);
    await comments(page, comment);
}

test.describe('comments of a header and a note (#264, #1166)', () => {
    test.beforeEach(async ({ page }) => {
        await boot(page);
        await openThroughFileMenu(page, storyCommentsDocx());
        await expect(cards(page)).toHaveCount(3);
    });

    test('are listed with their place, and a click on the card goes there', async ({ page }) => {
        await expect(cards(page).locator('.nge-cm__text')).toHaveText([
            'about 0',
            'about 1',
            'about 2',
        ]);
        await expect(place(card(page, 'about 0'))).toHaveCount(0);
        await expect(place(card(page, 'about 1'))).toHaveText('Header');
        await expect(place(card(page, 'about 2'))).toHaveText('Footnote 1');

        expect(await goTo(page, 'about 1')).toBe('head');
        await expect(page.locator('.story-band')).toHaveCount(1);
        await expect(await ribbonTool(page, 'Review', 'New comment')).toBeDisabled();
        expect(await goTo(page, 'about 2')).toBe('foot');
        expect(await goTo(page, 'about 0')).toMatch(/^body/);
        await expect(page.locator('.story-band')).toHaveCount(0);
        await expect(await ribbonTool(page, 'Review', 'New comment')).toBeEnabled();
    });

    test('stay on their words, and are answered, corrected and resolved there', async ({
        page,
    }) => {
        await goTo(page, 'about 1');
        await input(page).focus();
        await page.keyboard.press('Home');
        await page.keyboard.type('see ');
        expect(await goTo(page, 'about 1')).toBe('head');

        const it = card(page, 'about 1');
        await button(it, 'Reply to comment').click();
        await it.getByPlaceholder('Reply…').fill('an answer');
        await button(it, 'Reply').click();
        await expect(it.locator('.nge-cm__reply')).toHaveText(/an answer/);
        await button(it, 'Resolve comment').click();
        await expect(it).toHaveClass(/nge-cm__card--resolved/);
        await button(it, 'Edit comment').click();
        await page.keyboard.type(' and more');
        await page.keyboard.press('ControlOrMeta+Enter');
        await expect(card(page, 'about 1 and more')).toHaveCount(1);
        await expect(page.locator('.story-band')).toHaveCount(1);

        const saved = await saveFile(page);
        const header = partXml(saved, 'word/header1.xml');
        expect(header).toContain('see ');
        expect(header).toMatch(
            /<w:commentRangeStart w:id="1"\/><w:commentRangeStart w:id="3"\/><w:r><w:t[^>]*>head<\/w:t><\/w:r><w:commentRangeEnd w:id="1"\/>/,
        );
        expect(header.match(/<w:commentReference /g)).toHaveLength(2);
        expect(partXml(saved, 'word/commentsExtended.xml')).toMatch(
            /w15:paraId="00000002"[^>]* w15:done="1"/,
        );
        await openThroughFileMenu(page, saved);
        await expect(cards(page)).toHaveCount(3);
        const again = card(page, 'about 1 and more');
        await expect(place(again)).toHaveText('Header');
        await expect(again.locator('.nge-cm__reply')).toHaveText(/an answer/);
        await expect(again).toHaveClass(/nge-cm__card--resolved/);
        expect(await goTo(page, 'about 1 and more')).toBe('head');
    });

    test('leave no mark behind when they are deleted', async ({ page }) => {
        await goTo(page, 'about 2');
        for (const text of ['about 1', 'about 0'])
            await button(card(page, text), 'Delete comment').click();
        await expect(cards(page)).toHaveCount(1);
        const saved = await saveFile(page);
        for (const part of ['document', 'header1'])
            expect(partXml(saved, `word/${part}.xml`), part).not.toContain('<w:comment');
        expect(partXml(saved, 'word/footnotes.xml').match(/<w:comment/g)).toHaveLength(3);
        expect(partXml(saved, 'word/comments.xml').match(/<w:comment /g)).toHaveLength(1);
    });
});

test('a comment whose text is deleted stays and says so (#692)', async ({ page }) => {
    await boot(page);
    await commented(page, 'alpha beta gamma', 'why gamma?');
    const it = card(page, 'why gamma?');
    await expect(place(it)).toHaveCount(0);
    await button(it, 'Resolve comment').click();
    await expect(page.locator('.nge-comment-highlight--resolved')).toHaveCount(1);

    await input(page).focus();
    await page.keyboard.press('End');
    for (let i = 0; i < 'gamma'.length; i++) await page.keyboard.press('Backspace');
    await expect(place(it)).toHaveText('This comment is not on any text.');
    await page.keyboard.press('ControlOrMeta+z');
    await expect(place(it)).toHaveCount(0);
    expect(await goTo(page, 'why gamma?')).toBe('gamma');
});

test('a comment made at a bare caret is on the word there (#1229)', async ({ page }) => {
    await boot(page);
    for (const [line, word] of [
        ['alpha beta gamma', 'beta'],
        ['هذا نص عربي', 'نص'],
    ] as const) {
        await typed(page, line);
        await page.keyboard.press('ControlOrMeta+Home');
        await page.keyboard.press(`ControlOrMeta+Arrow${forward(line)}`);
        await comments(page, `on ${word}`);
        expect(await commentedText(page, line)).toBe(word);
        expect(await goTo(page, `on ${word}`)).toMatch(new RegExp(`^${word}`));
        await expect(place(card(page, `on ${word}`))).toHaveCount(0);
        await button(card(page, `on ${word}`), 'Delete comment').click();
        await expect(cards(page)).toHaveCount(0);
    }
});

/** The highlight's box and the points of its line, in window px. */
async function drawn(page: Page) {
    const line = page.locator('path.nge-comment-connector');
    await expect(line).toHaveCount(1);
    const highlight = (await page.locator('.nge-comment-highlight').boundingBox())!;
    const d = (await line.getAttribute('d'))!;
    return { highlight, points: d.match(/-?[\d.]+/g)!.map(Number) };
}

test.describe('the line and the highlight of a comment (#465)', () => {
    test('the line begins at the first letter, in Arabic at the right', async ({ page }) => {
        await boot(page);
        await commented(page, 'هذا نص', 'لماذا؟');
        await expect(async () => {
            const { highlight, points } = await drawn(page);
            expect(Math.abs(points[0]! - (highlight.x + highlight.width))).toBeLessThan(2);
        }).toPass({ timeout: 20_000 });
    });

    test('a column at the left gets it at its right edge', async ({ page }) => {
        await rightToLeftHost(page);
        await boot(page);
        await commented(page, 'alpha beta gamma', 'why gamma?');
        /* The column that opens moves the page, and what is drawn on it comes
           a moment later. */
        await expect(async () => {
            const { highlight, points } = await drawn(page);
            expect(Math.abs(points[0]! - highlight.x)).toBeLessThan(2);
            const column = (await page.locator('.nge-cm').boundingBox())!;
            expect(column.x).toBeLessThan(highlight.x);
            expect(Math.abs(points[4]! - (column.x + column.width))).toBeLessThan(2);
        }).toPass({ timeout: 20_000 });
    });

    test('a click on the far half of its last letter makes it the active one', async ({ page }) => {
        await boot(page);
        await commented(page, 'alpha beta gamma', 'why gamma?');
        const it = card(page, 'why gamma?');
        await goTo(page, 'why gamma?');
        const box = (await page.locator('.nge-comment-highlight').boundingBox())!;
        await page.mouse.click(box.x + box.width - 2, box.y + box.height / 2);
        await settle(page);
        expect(await selectedText(page)).toBe('');
        await expect(it).toHaveClass(/nge-cm__card--active/);
        /* The keyboard goes by the text: in front of the comment is outside. */
        await page.keyboard.press('Home');
        await expect(it).not.toHaveClass(/nge-cm__card--active/);
    });
});
