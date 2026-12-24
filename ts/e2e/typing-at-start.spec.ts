/* Issue #259 - what is typed at the start of a document is in that document.
 *
 * The text input dropped every letter, Enter and Shift+Enter until the page had
 * heard of a caret, and after File > Open nobody gave it the keys back. The
 * engine knows its own caret, so nothing has to wait for the page to know it
 * too; and a document that is on its way has the keys from the moment it was
 * chosen: what is typed while its file is read is never written into the one it
 * replaces.
 *
 * The keys go to whatever has the focus, as a user's do; no test puts it into
 * the text input. */
import { test, expect, type Page } from '@playwright/test';
import { boot, documentText, settle } from './helpers/editor';
import { documentXml, storedDocx } from './helpers/docx';

const TEXT = 'The document that was opened';
const DOCX = Buffer.from(
    storedDocx(documentXml(`<w:p><w:r><w:t>${TEXT}</w:t></w:r></w:p>`)),
);
const FILE = {
    name: 'opened.docx',
    mimeType: 'application/vnd.openxmlformats-officedocument.wordprocessingml.document',
    buffer: DOCX,
};

/** Every answer of the engine reaches the page `ms` later. Before {@link boot}. */
async function slowEngine(page: Page, ms: number): Promise<void> {
    await page.addInitScript((ms) => {
        window.Worker = class extends Worker {
            override set onmessage(fn: ((e: MessageEvent) => void) | null) {
                super.onmessage = fn && ((e) => void setTimeout(() => fn.call(this, e), ms));
            }
        };
    }, ms);
}

/** Letters, an Enter and a line break in the task in which the loading screen
 *  goes: nobody is faster. Before the page is loaded. */
async function typeWhenThePageAppears(page: Page): Promise<void> {
    await page.addInitScript(() => {
        const type = (inputType: string, data: string | null): void => {
            document.activeElement!.dispatchEvent(
                new InputEvent('beforeinput', { inputType, data, bubbles: true, cancelable: true }),
            );
        };
        let loading = false;
        new MutationObserver((_, observer) => {
            const covered = document.querySelector('.boot-overlay') !== null;
            loading ||= covered;
            if (!loading || covered) return;
            observer.disconnect();
            for (const letter of 'One') type('insertText', letter);
            type('insertLineBreak', null);
            type('insertText', 'T');
            document.activeElement!.dispatchEvent(
                new KeyboardEvent('keydown', {
                    key: 'Enter',
                    shiftKey: true,
                    bubbles: true,
                    cancelable: true,
                }),
            );
            type('insertText', 'wo');
        }).observe(document, { childList: true, subtree: true });
    });
}

/** The reading of every file waits for the function this answers with. */
async function slowDisk(page: Page): Promise<() => Promise<void>> {
    await page.evaluate(() => {
        const read = Blob.prototype.arrayBuffer;
        const w = window as unknown as { __reading: number; __read: () => void };
        w.__reading = 0;
        const wait = new Promise<void>((resolve) => (w.__read = resolve));
        Blob.prototype.arrayBuffer = async function () {
            w.__reading += 1;
            await wait;
            return read.call(this);
        };
    });
    return () => page.evaluate(() => (window as any).__read());
}

const reading = (page: Page) =>
    page.waitForFunction(() => (window as any).__reading > 0);

/** Every command that changes a document, in the order it was sent. */
async function recordEdits(page: Page): Promise<() => Promise<string[]>> {
    await page.evaluate(() => {
        const edits: string[] = ((window as any).__edits = []);
        (window as any).__engineClient.observeCommands({
            posted: (cmd: { type: string; text?: string }) => {
                if (/^(OPEN|CLOSE)_DOCUMENT$|^INSERT_TEXT$/.test(cmd.type)) {
                    edits.push(cmd.text ?? cmd.type);
                }
            },
            answered: () => undefined,
        });
    });
    return () => page.evaluate(() => (window as any).__edits as string[]);
}

test('what is typed the moment the page appears is there', async ({ page }) => {
    await slowEngine(page, 250);
    await typeWhenThePageAppears(page);
    await boot(page);
    /* The demo line of the test server stands behind it. */
    expect(await documentText(page)).toMatch(/^One\nT[\n\u2028]woHello world/);
});

test('so it is in a document that was opened while the editor was loading', async ({ page }) => {
    let release: () => void = () => undefined;
    const held = new Promise<void>((resolve) => (release = resolve));
    await page.route('**/fonts/*.ttf', async (route) => {
        await held;
        await route.continue();
    });
    await slowEngine(page, 250);
    await typeWhenThePageAppears(page);
    await page.goto('/');
    await page.waitForFunction(() => (window as any).__engineReady === true);
    await page.evaluate(
        async (bytes) =>
            (window as any).__engineClient.openDocument(new Uint8Array(bytes), 'docx', 'early.docx'),
        [...DOCX],
    );
    release();
    await page.waitForFunction(() => (window as any).__paintIdle === true);
    expect(await documentText(page)).toMatch(/^One\nT[\n\u2028]woThe document that was opened$/);
});

for (const by of ['mouse', 'keyboard'] as const) {
    test(`File > Open with the ${by}: the keys go to the document that comes`, async ({ page }) => {
        await boot(page);
        const old = await documentText(page);
        const edits = await recordEdits(page);
        const read = await slowDisk(page);

        const picker = page.waitForEvent('filechooser');
        const trigger = page.locator('.nge-fm__trigger');
        const open = page.getByRole('menuitem', { name: /^Open/ });
        if (by === 'mouse') {
            await trigger.click();
            await open.click();
        } else {
            await trigger.focus();
            await page.keyboard.press('Enter');
            await page.keyboard.press('ArrowDown');
            await expect(open).toBeFocused();
            await page.keyboard.press('Enter');
        }
        await (await picker).setFiles(FILE);
        await reading(page);

        /* The old document is still on the page, and nothing is written there. */
        await page.keyboard.type('New ');
        await page.keyboard.press('Shift+Enter');
        await settle(page);
        expect(await edits()).toEqual([]);
        expect(await page.locator('.a11y-mirror').innerText()).toContain(old.slice(0, 11));

        await read();
        await expect(page.locator('.a11y-mirror')).toContainText(TEXT);
        await page.keyboard.type('and more: ');
        await settle(page);
        expect((await edits()).slice(0, 5)).toEqual(['OPEN_DOCUMENT', 'N', 'e', 'w', ' ']);
        expect(await documentText(page)).toMatch(/^New [\n\u2028]and more: The document that was opened$/);
    });
}

test('a file that cannot be opened gives the keys back to the document that stays', async ({
    page,
}) => {
    await boot(page);
    const read = await slowDisk(page);
    await page.locator('.nge-fm__trigger').click();
    const picker = page.waitForEvent('filechooser');
    await page.getByRole('menuitem', { name: /^Open/ }).click();
    await (await picker).setFiles({ ...FILE, buffer: Buffer.from('no document') });
    await reading(page);
    await page.keyboard.type('Still ');
    await read();
    await expect(page.locator('.nge-fm__error')).toBeVisible();
    await page.keyboard.type('here. ');
    expect(await documentText(page)).toMatch(/^Still here\. Hello world/);
});

test('New: what is typed while the old document is put away is in the new one', async ({
    page,
}) => {
    await boot(page);
    /* A document that was only downloaded is kept for once (#1022), which takes
       a moment. */
    await page.keyboard.type('Old. ');
    const download = page.waitForEvent('download');
    await page.keyboard.press('ControlOrMeta+s');
    await download;
    await expect.poll(() => page.evaluate(() => (window as any).__engineClient.hasUnsavedChanges)).toBe(false);
    const edits = await recordEdits(page);
    await page.evaluate(() => {
        const client = (window as any).__engineClient;
        const aside = client.setSessionAside.bind(client);
        client.setSessionAside = async () => {
            await new Promise<void>((resolve) => ((window as any).__putAway = resolve));
            return aside();
        };
    });
    await page.locator('.nge-fm__trigger').click();
    await page.getByRole('menuitem', { name: /^New/ }).click();
    await page.waitForFunction(() => (window as any).__putAway !== undefined);
    await page.keyboard.type('First words');
    await settle(page);
    expect(await edits()).toEqual([]);
    await page.evaluate(() => (window as any).__putAway());
    await expect.poll(async () => (await edits())[0]).toBe('CLOSE_DOCUMENT');
    await settle(page);
    expect(await documentText(page)).toBe('First words');
});
