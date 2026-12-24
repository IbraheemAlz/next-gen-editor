/* Issue #878 - in a right-to-left host the interface mirrors, its English words
 * do not: "Page Setup…" is not "…Page Setup". Measured where the browser draws
 * the letters, in whatever is open, so a new menu or notice is measured too. */
import { expect, test, type Page } from '@playwright/test';
import { documentXml, storedDocx } from './helpers/docx';
import { boot, openTab, ribbonTool, rightToLeftHost, settle, type RibbonTab } from './helpers/editor';
import { insertPng } from './helpers/images';
import { block, caretRectAt, openDocx } from './helpers/tables';

test.beforeEach(({ page }) => rightToLeftHost(page));

/** The English texts in sight in which a character stands to the left of the
 *  one before it, and the empty boxes whose hint would be drawn that way. */
const misread = (page: Page): Promise<string[]> =>
    page.evaluate(() => {
        const found: string[] = [];
        /* Said by a screen reader, seen by nobody. */
        const unseen = (el: Element | null): boolean => {
            if (el === null) return false;
            const { clip, clipPath } = getComputedStyle(el);
            return clip !== 'auto' || clipPath !== 'none' || unseen(el.parentElement);
        };
        const range = document.createRange();
        const texts = document.createTreeWalker(document.body, NodeFilter.SHOW_TEXT);
        while (texts.nextNode()) {
            const node = texts.currentNode as Text;
            const host = node.parentElement!;
            if (!/[a-z]/i.test(node.data) || /[\u0590-\u08ff]/.test(node.data)) continue;
            if (host.closest('.a11y-mirror, select') || !host.checkVisibility() || unseen(host)) continue;
            let last: DOMRect | undefined;
            for (let i = 0; i < node.length; i += 1) {
                range.setStart(node, i);
                range.setEnd(node, i + 1);
                const at = range.getBoundingClientRect();
                if (at.width === 0) continue;
                if (last && Math.abs(at.top - last.top) < 3 && at.left < last.left - 0.5) {
                    found.push(node.data.trim());
                    break;
                }
                last = at;
            }
        }
        for (const box of document.querySelectorAll<HTMLInputElement>('[placeholder]')) {
            const mark = /[a-z].*\W$/i.test(box.placeholder) && box.checkVisibility();
            if (mark && getComputedStyle(box, '::placeholder').unicodeBidi !== 'plaintext')
                found.push(box.placeholder);
        }
        return found;
    });

test('every tab of the ribbon and what opens from it', async ({ page }) => {
    await boot(page);
    const all: Record<string, string[]> = {};
    const look = async (where: string): Promise<void> => {
        const texts = await misread(page);
        if (texts.length > 0) all[where] = texts;
    };
    let opened = 0;
    const lookThrough = async (tab: string): Promise<void> => {
        await openTab(page, tab as RibbonTab);
        await look(tab);
        const openers = page.locator('.nge-ribbon [aria-haspopup]:visible:enabled');
        for (let i = 0; i < (await openers.count()); i += 1) {
            await openers.nth(i).click();
            opened += await page.locator('.nge-ribbon [aria-expanded="true"][aria-haspopup]').count();
            await look(`${tab}, ${await openers.nth(i).getAttribute('aria-label')}`);
            await page.keyboard.press('Escape');
        }
    };
    const tabs = await page.locator('.nge-ribbon').getByRole('tab').allTextContents();
    for (const tab of tabs) await lookThrough(tab);
    expect(opened, 'menus and boxes looked at').toBeGreaterThan(30);
    /* A selected picture has a tab of its own. */
    await insertPng(page, 'teal');
    await lookThrough('Picture');
    expect(all).toEqual({});
});

test('dialogs, boxes on the page and hints', async ({ page }) => {
    await boot(page);
    const run = (text: string) => `<w:r><w:t xml:space="preserve">${text}</w:t></w:r>`;
    const list =
        '<w:sdt><w:sdtPr><w:dropDownList/></w:sdtPr>' +
        `<w:sdtContent>${run('nothing')}</w:sdtContent></w:sdt>`;
    await openDocx(
        page,
        'texts.docx',
        storedDocx(
            documentXml(
                `<w:p><w:hyperlink w:anchor="nowhere">${run('A dead link')}</w:hyperlink></w:p>` +
                    `<w:p><w:pPr><w:bidi/></w:pPr>${run('\u0627\u062e\u062a\u0631 ')}${list}</w:p>`,
            ),
        ),
    );

    await (await ribbonTool(page, 'Layout', 'Page setup')).click();
    await expect(page.locator('.nge-dialog')).toBeVisible();
    expect(await misread(page), 'a dialog').toEqual([]);
    await page.keyboard.press('Escape');

    await caretRectAt(page, block(0), 4);
    await settle(page);
    await page.keyboard.press('Alt+Enter');
    await expect(page.locator('.nge-linkcard')).toContainText('This place is not in the document');
    expect(await misread(page), 'the card of a link').toEqual([]);
    await page.keyboard.press('Escape');

    /* In a right-to-left paragraph the list is one too, in any host. */
    await caretRectAt(page, block(1), 12);
    await page.locator('.nge-content-control__open').click();
    await expect(page.locator('.nge-content-control__list')).toHaveText('The list has no items.');
    expect(await misread(page), 'a list without items').toEqual([]);
    await page.keyboard.press('Escape');

    await caretRectAt(page, block(0), 4);
    await (await ribbonTool(page, 'Review', 'New comment')).click();
    await expect(page.getByPlaceholder('Comment text…')).toBeVisible();
    expect(await misread(page), 'the hint in an empty box').toEqual([]);
});

test("the shell's own message", async ({ page }) => {
    await page.addInitScript(() => {
        const no = () => Promise.reject(new DOMException('no', 'NotAllowedError'));
        Object.assign(Clipboard.prototype, { read: no, readText: no });
    });
    await boot(page);
    await (await ribbonTool(page, 'Home', 'Paste')).click();
    await expect(page.locator('.ui-error-banner')).toContainText('in the document.');
    expect(await misread(page)).toEqual([]);
});

test('the loading screen, and what stands there when the start fails', async ({ page }) => {
    let fail = (): void => undefined;
    const held = new Promise<void>((resolve) => (fail = resolve));
    await page.route('**/*.wasm*', async (route) => {
        await held;
        await route.abort();
    });
    await page.goto('/');
    const screen = page.locator('.boot-overlay');
    await expect(screen).toHaveText('Loading editor…');
    expect(await misread(page)).toEqual([]);
    fail();
    await expect(screen).toContainText('The editor could not be loaded.');
    expect(await misread(page)).toEqual([]);
});
