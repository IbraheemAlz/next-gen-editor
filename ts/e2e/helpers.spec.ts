import { readFileSync, watch, type FSWatcher } from 'node:fs';
import { dirname, join, parse } from 'node:path';
import { test, expect, type Page } from '@playwright/test';
import { clipboardFlavours, clipboardText, copied, firePaste } from './helpers/clipboard';
import { documentXml, storedDocx } from './helpers/docx';
import {
    boot,
    documentText,
    scrollViewportTo,
    settle,
    viewAtRest,
    viewportScroll,
} from './helpers/editor';
import { engineWorker, eventLog } from './helpers/event-log';
import { openFile, saveFile } from './helpers/files';

/* The waits every spec relies on, on a page that answers as late as it likes:
 * the shell is held at the point where it waits for the browser, and the
 * helper must still be waiting then (issues #961, #962, #951, #1043). */

const DOCX = 'application/vnd.openxmlformats-officedocument.wordprocessingml.document';

const docx = (text: string) => ({
    name: 'late.docx',
    mimeType: DOCX,
    buffer: Buffer.from(storedDocx(documentXml(`<w:p><w:r><w:t>${text}</w:t></w:r></w:p>`))),
});

/** The shell's calls of `name` on `owner` wait until `letGo`. */
async function hold(page: Page, owner: 'Blob' | 'Clipboard', name: string) {
    await page.evaluate(
        ({ owner, name }) => {
            const proto = (window as any)[owner].prototype;
            const native = proto[name];
            const held = ((window as any).__late = { asked: false, letGo: () => {} });
            const gate = new Promise<void>((resolve) => (held.letGo = resolve));
            proto[name] = async function (...args: unknown[]) {
                held.asked = true;
                await gate;
                return native.apply(this, args);
            };
        },
        { owner, name },
    );
    return {
        asked: () => page.waitForFunction(() => (window as any).__late.asked),
        letGo: () => page.evaluate(() => (window as any).__late.letGo()),
    };
}

/** `act` is still not done once the shell hangs, and done once it goes on. */
async function waitsFor(
    page: Page,
    gate: { asked(): Promise<unknown>; letGo(): Promise<void> },
    act: () => Promise<unknown>,
): Promise<void> {
    let done = false;
    const acting = act().then(() => (done = true));
    await gate.asked();
    await settle(page);
    expect(done, 'returned while the shell was still waiting').toBe(false);
    await gate.letGo();
    await acting;
}

test('openFile returns with the new document, however late the shell reads the file', async ({
    page,
}) => {
    await boot(page);
    await openFile(page, docx('the old document'));
    await waitsFor(page, await hold(page, 'Blob', 'arrayBuffer'), () =>
        openFile(page, docx('the new document')),
    );
    await expect(page.locator('.a11y-mirror')).toHaveText('the new document', { timeout: 1 });
    expect(await documentText(page)).toBe('the new document');
});

test('openFile says why a file was refused', async ({ page }) => {
    await boot(page);
    await expect(
        openFile(page, { name: 'broken.docx', mimeType: DOCX, buffer: Buffer.from('PK\x03\x04 no') }),
    ).rejects.toThrow(/File > Open was refused: /);
});

test('copied waits for this copy, whatever the test before left on the clipboard', async ({
    page,
    context,
}) => {
    await context.grantPermissions(['clipboard-read', 'clipboard-write']);
    await boot(page);
    const text = await documentText(page);
    await page.locator('textarea[data-nge-hidden-input]').focus();
    const copy = async () => {
        const clip = await copied(page, async () => {
            /* Without the copy the shell makes ahead of the key (issue #57). */
            await page.evaluate(() => (window as any).__clipboardPrefetch.invalidate());
            await page.keyboard.press('Control+c');
        });
        expect(clip['text/plain']).toBe(text);
    };
    await page.keyboard.press('Control+a');
    await copy();
    await waitsFor(page, await hold(page, 'Clipboard', 'write'), copy);
});

test.describe('with a clipboard', () => {
    test.beforeEach(async ({ page, context }) => {
        await context.grantPermissions(['clipboard-read', 'clipboard-write']);
        await boot(page);
    });

    test('firePaste returns with the pasted text, however late the clipboard answers', async ({
        page,
    }) => {
        await documentText(page);
        await page.evaluate(() => navigator.clipboard.writeText('from the clipboard'));
        await waitsFor(page, await hold(page, 'Clipboard', 'read'), () => firePaste(page));
        expect(await documentText(page)).toBe('from the clipboard');
    });

    test('a copy that lands between the two steps of a read is "not there yet"', async ({ page }) => {
        await page.evaluate(async () => {
            await navigator.clipboard.writeText('old');
            const read = Clipboard.prototype.read;
            Clipboard.prototype.read = async function () {
                Clipboard.prototype.read = read;
                const items = await read.call(this);
                await this.writeText('new');
                return items;
            };
        });
        expect(await clipboardFlavours(page)).toEqual({});
        expect(await clipboardText(page)).toBe('new');
    });

    test('any other refusal of the clipboard fails the test', async ({ page }) => {
        await page.evaluate(() => {
            Clipboard.prototype.read = async () => {
                throw new DOMException('no permission', 'NotAllowedError');
            };
        });
        await expect(clipboardText(page)).rejects.toThrow(/no permission/);
    });
});

test('eventLog holds the last edit, however long the worker takes to write it', async ({ page }) => {
    await boot(page);
    const before = await eventLog(page);
    expect(before.clean).toBe(true);
    const worker = await engineWorker(page);
    await worker.evaluate(() => {
        for (const method of ['put', 'add'] as const) {
            const write = IDBObjectStore.prototype[method];
            IDBObjectStore.prototype[method] = function (this: IDBObjectStore, ...row) {
                const until = performance.now() + 500;
                const holdOn = (): void => {
                    if (performance.now() < until) this.count().onsuccess = holdOn;
                };
                holdOn();
                return write.apply(this, row);
            };
        }
    });
    await page.evaluate(() => {
        void (window as any).__dispatch({ type: 'INSERT_TEXT', at: undefined, text: 'x' });
    });
    const after = await eventLog(page);
    expect(after.clean).toBe(false);
    expect(Math.max(...after.commands)).toBeGreaterThan(Math.max(...before.commands));
});

test('viewAtRest returns after the scroll an answer brings', async ({ page }) => {
    await boot(page);
    /* As a caret reveal does where frames are paused: 120 ms after the answer. */
    await page.evaluate(() => {
        const view = document.querySelector<HTMLElement>('.editor-viewport')!;
        void (window as any)
            .__dispatch({ type: 'PING' })
            .then(() => setTimeout(() => (view.scrollTop = 100), 120));
    });
    await viewAtRest(page);
    expect((await viewportScroll(page)).scrollTop).toBe(100);
});

test('scrollViewportTo proves that the view stayed, up as well as down', async ({ page }) => {
    await boot(page);
    for (const [from, to] of [[0, 200], [200, 0]] as const) {
        await scrollViewportTo(page, from);
        /* What a late caret reveal does: the view is taken back, once. */
        await page.evaluate((from) => {
            const view = document.querySelector<HTMLElement>('.editor-viewport')!;
            view.addEventListener('scroll', () => (view.scrollTop = from), { once: true });
        }, from);
        await scrollViewportTo(page, to);
        expect((await viewportScroll(page)).scrollTop, `from ${from}`).toBe(to);
    }
});

/* Chrome writes a download into the desktop's Downloads folder, syncs it to the
 * disk and moves it to Playwright's folder, from where it goes with the page. On
 * a busy disk that was 20 to 60 s for the save and up to 17 s for closing the
 * page (issue #1043). `playwright.config.ts` makes both one folder in memory. */
test('a save does not wait for the disk', async ({ page }) => {
    test.skip(process.platform !== 'linux', 'the folder is set the Linux way (xdg-user-dirs)');
    const desktop = String(test.info().project.use.launchOptions?.env?.['XDG_CONFIG_HOME']);
    const [, downloads = ''] = /^XDG_DOWNLOAD_DIR="(.+)"$/m.exec(
        readFileSync(join(desktop, 'user-dirs.dirs'), 'utf8'),
    )!;
    expect(dirname(downloads)).toBe(desktop);
    await boot(page);
    const written = new Set<string>();
    /* Linux gives one user 128 of these, and every Chrome takes some: beside
       many other browsers one may have to wait for its turn. */
    let watcher: FSWatcher | undefined;
    await expect(() => {
        watcher = watch(downloads, (_, name) => written.add(String(name)));
    }).toPass({ timeout: 60_000 });
    const download = page.waitForEvent('download');
    expect((await saveFile(page)).subarray(0, 2).toString()).toBe('PK');
    const { dir, base } = parse(await (await download).path());
    expect(dir, 'where Playwright keeps it').toBe(downloads);
    /* A save of another run beside this one can show up here as well. */
    const parts = () => [...written].filter((name) => !name.startsWith(base));
    await expect.poll(parts, 'where Chrome writes it first').not.toEqual([]);
    watcher?.close();
});
