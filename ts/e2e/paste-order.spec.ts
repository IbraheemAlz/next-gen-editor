import { test, expect, type Page } from '@playwright/test';
import { boot, documentText, ribbonTool, settle } from './helpers/editor';
import { textWithPictures, waitForImages } from './helpers/images';
import { expectNoMessage } from './helpers/messages';

/* Issue #675 — a paste goes in where the user asked for it, and what is typed
 * behind it goes behind it. Ctrl+Shift+V asked the browser for the clipboard
 * after the key, although the browser brings the text along with that key too:
 * the keys behind it came first, and without the permission nothing went in and
 * nobody said so.
 *
 * No test here has the permission to read the clipboard, except the one that
 * says so. */
test.use({ permissions: [] });

const banner = (page: Page) => page.locator('.ui-error-banner[role="alert"]');
const PIC = '\u{FFFC}';

/** Another program's copy: `plain` as text, `rich` as HTML. */
async function copyElsewhere(page: Page, plain: string, rich: string): Promise<void> {
    await page.evaluate(
        ([plain, rich]) => {
            const fill = (e: ClipboardEvent): void => {
                e.clipboardData!.setData('text/plain', plain!);
                e.clipboardData!.setData('text/html', rich!);
                e.preventDefault();
                e.stopImmediatePropagation();
            };
            window.addEventListener('copy', fill, { capture: true, once: true });
            if (!document.execCommand('copy')) throw new Error('the browser refused the copy');
        },
        [plain, rich],
    );
}

async function start(page: Page): Promise<void> {
    await boot(page);
    await page.keyboard.press('Control+a');
    await page.keyboard.press('Delete');
    await settle(page);
}

test('Ctrl+Shift+V pastes the text alone, without a permission, in front of the next key', async ({
    page,
}) => {
    await start(page);
    await copyElsewhere(page, 'plain', '<p><b>rich</b></p>');
    await page.keyboard.press('Control+Shift+V');
    await page.keyboard.press('x');
    await page.keyboard.press('Control+v');
    await page.keyboard.press('y');
    await settle(page);
    expect(await documentText(page)).toBe('plainxrichy');
    await expectNoMessage(banner(page));
});

test('the key, its paste event and the keys behind it in one go', async ({ page }) => {
    await start(page);
    await page.evaluate(() => {
        const input = document.querySelector('textarea[data-nge-hidden-input]')!;
        const init = { bubbles: true, cancelable: true };
        const mac = /Mac|iPhone|iPad/.test(navigator.platform);
        const type = (data: string): void =>
            void input.dispatchEvent(
                new InputEvent('beforeinput', { inputType: 'insertText', data, ...init }),
            );
        for (const shiftKey of [true, false]) {
            if (shiftKey) {
                const key = { key: 'V', code: 'KeyV', shiftKey, ctrlKey: !mac, metaKey: mac };
                const left = input.dispatchEvent(new KeyboardEvent('keydown', { ...key, ...init }));
                if (!left) throw new Error('the browser is not to answer this key');
            }
            const clipboardData = new DataTransfer();
            clipboardData.setData('text/plain', 'plain');
            clipboardData.setData('text/html', '<p>rich</p>');
            input.dispatchEvent(new ClipboardEvent('paste', { clipboardData, ...init }));
            type('x');
        }
    });
    expect(await documentText(page)).toBe('plainxrichx');
});

test('a screenshot, Enter and its caption: the picture stands in front of both', async ({
    page,
}) => {
    await start(page);
    await page.keyboard.type('above');
    await settle(page);
    await page.evaluate(async () => {
        const canvas = document.createElement('canvas');
        canvas.width = 1600;
        canvas.height = 900;
        canvas.getContext('2d')!.fillRect(0, 0, 1600, 900);
        const blob = await new Promise<Blob>((done) => canvas.toBlob((b) => done(b!), 'image/png'));
        const input = document.querySelector('textarea[data-nge-hidden-input]')!;
        const init = { bubbles: true, cancelable: true };
        const clipboardData = new DataTransfer();
        clipboardData.items.add(new File([blob], 'shot.png', { type: 'image/png' }));
        input.dispatchEvent(new ClipboardEvent('paste', { clipboardData, ...init }));
        const send = (inputType: string, data: string | null): void =>
            void input.dispatchEvent(new InputEvent('beforeinput', { inputType, data, ...init }));
        send('insertLineBreak', null);
        for (const letter of 'caption') send('insertText', letter);
    });
    await waitForImages(page, 1);
    await expect.poll(() => textWithPictures(page)).toBe(`above${PIC}\ncaption`);
});

test('the Paste button: what is typed comes behind, however slowly the browser reads', async ({
    page,
    context,
}) => {
    /* Nobody is asked anything, so the keys have no reason to go ahead. */
    await context.grantPermissions(['clipboard-read']);
    await page.addInitScript(() => {
        const read = new Promise<unknown[]>((done) => {
            (window as any).__answerRead = () => {
                const blob = new Blob(['pasted'], { type: 'text/plain' });
                done([new ClipboardItem({ 'text/plain': blob })]);
            };
        });
        Object.defineProperty(navigator.clipboard, 'read', { value: () => read });
    });
    await start(page);
    await (await ribbonTool(page, 'Home', 'Paste')).click();
    await page.keyboard.type('xy');
    await page.keyboard.press('Enter');
    /* Longer than a question nobody answers holds the keys (`LONGEST_WAIT_MS`). */
    await page.waitForTimeout(2_500);
    expect(await documentText(page), 'the keys wait').toBe('');
    await page.evaluate(() => (window as any).__answerRead());
    await expect.poll(() => documentText(page)).toBe('pastedxy\n');
});

test('a browser that sends no paste event and refuses the clipboard: said, and typing goes on', async ({
    page,
}) => {
    await page.addInitScript(() => {
        (window as any).__unhandled = [];
        window.addEventListener('unhandledrejection', (e) =>
            (window as any).__unhandled.push(String(e.reason)),
        );
        window.addEventListener('paste', (e) => {
            e.preventDefault();
            e.stopImmediatePropagation();
        }, true);
        const value = () => Promise.reject(new DOMException('denied', 'NotAllowedError'));
        Object.defineProperty(navigator.clipboard, 'read', { value });
        Object.defineProperty(navigator.clipboard, 'readText', { value });
    });
    await start(page);
    await page.keyboard.press('Control+Shift+V');
    await page.keyboard.type('xy');
    await expect(banner(page)).toContainText('did not let the page read the clipboard');
    await expect.poll(() => documentText(page)).toBe('xy');
    expect(await page.evaluate(() => (window as any).__unhandled)).toEqual([]);
});
