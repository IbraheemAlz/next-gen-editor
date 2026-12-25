import { test, expect, type Page } from '@playwright/test';
import { readFileSync } from 'node:fs';
import { fileURLToPath } from 'node:url';
import {
    boot,
    burst,
    documentText,
    ribbonTool,
    scrollViewportTo,
    settle,
    viewportScroll,
} from './helpers/editor';
import { answerWith, holdReplies, releaseReplies } from './helpers/print';
import { firePaste } from './helpers/clipboard';
import { openFile, reading, slowDisk } from './helpers/files';
import { expectNoMessage } from './helpers/messages';

/* Issue #399 - File > New and File > Close leave a blank document in the
 * window, and never throw unsaved work away without asking: Save, Don't save
 * or Cancel (File > Open asks the same, before the file picker). The new
 * document is a clean session: no undo history, no `beforeunload` prompt, no
 * "Recover previous document?" after a reload.
 *
 * Everything goes through the real menu and keyboard; `__engineClient` is only
 * read (`hasUnsavedChanges`). */

const PERF_50P = fileURLToPath(new URL('../../tests/perf/50p.docx', import.meta.url));
const FIXTURE = fileURLToPath(
    new URL('../../crates/format-docx/tests/fixtures/simple_text.docx', import.meta.url),
);

const input = (page: Page) => page.locator('textarea[data-nge-hidden-input]');
const dialog = (page: Page) => page.getByRole('dialog', { name: 'Save your changes?' });
const counter = (page: Page) => page.locator('.nge-page-counter__button');

async function fileMenu(page: Page, item: RegExp): Promise<void> {
    await page.locator('.nge-fm__trigger').click();
    await page.getByRole('menuitem', { name: item }).click();
}

async function typeInto(page: Page, text: string): Promise<void> {
    await input(page).focus();
    await page.keyboard.press('ControlOrMeta+a');
    await page.keyboard.type(text);
    await settle(page);
}

const unsaved = (page: Page): Promise<boolean> =>
    page.evaluate(() => (window as any).__engineClient.hasUnsavedChanges as boolean);

test('New with unsaved changes: Cancel and Escape keep the document', async ({ page }) => {
    await boot(page);
    await typeInto(page, 'Unsaved work');
    for (const leave of [
        () => page.getByRole('button', { name: 'Cancel' }).click(),
        () => page.keyboard.press('Escape'),
    ]) {
        await fileMenu(page, /^New/);
        await expect(dialog(page)).toBeVisible();
        await expect(dialog(page)).toContainText('has changes that are not saved');
        /* Enter saves: the answer that loses nothing. */
        await expect(page.getByRole('button', { name: 'Save', exact: true })).toBeFocused();
        await leave();
        await expect(dialog(page)).toHaveCount(0);
    }
    expect(await documentText(page)).toBe('Unsaved work');
    expect(await unsaved(page)).toBe(true);
});

test("New, Don't save: a blank page, and no Ctrl+Z brings the old document back", async ({
    page,
}) => {
    await boot(page);
    const dialogs: string[] = [];
    page.on('dialog', (d) => {
        dialogs.push(d.type());
        void d.accept();
    });
    await typeInto(page, 'Old document');
    await fileMenu(page, /^New/);
    await page.getByRole('button', { name: 'Don’t save' }).click();
    await expect(dialog(page)).toHaveCount(0);
    expect(await documentText(page)).toBe('');
    expect(await unsaved(page)).toBe(false);
    await expect(counter(page)).toHaveText('Page 1 of 1');

    /* A clean session: New once more asks nothing. */
    await fileMenu(page, /^New/);
    await settle(page);
    await expect(dialog(page)).toHaveCount(0);

    /* The document has the focus. */
    await expect(input(page)).toBeFocused();
    await page.keyboard.press('ControlOrMeta+z');
    expect(await documentText(page)).toBe('');
    await page.keyboard.type('New one');
    expect(await documentText(page)).toBe('New one');
    await page.keyboard.press('ControlOrMeta+z');
    await page.keyboard.press('ControlOrMeta+z');
    expect(await documentText(page), 'undo stops at the blank page').toBe('');
    await expect(page.locator('.a11y-mirror')).not.toContainText('Old document');

    /* Nor does a reload of a new document ask or offer anything. */
    await fileMenu(page, /^Close/);
    await page.getByRole('button', { name: 'Don’t save' }).click();
    await expect(dialog(page)).toHaveCount(0);
    await settle(page);
    await page.reload();
    await page.waitForFunction(() => (window as any).__paintIdle === true);
    expect(dialogs).toEqual([]);
    await expect(page.locator('[data-kinds~="previous-session"]')).toHaveCount(0);
});

test('New, Save: the changes are saved first, then the page is blank', async ({ page }) => {
    await boot(page);
    await openFile(page, FIXTURE);
    await settle(page);
    await typeInto(page, 'Kept in the file');
    await fileMenu(page, /^New/);
    await expect(dialog(page)).toContainText('“simple_text.docx” has changes');
    const download = page.waitForEvent('download');
    await page.keyboard.press('Enter');
    const file = await download;
    expect(file.suggestedFilename()).toBe('simple_text.docx');
    await expect(dialog(page)).toHaveCount(0);
    expect(await documentText(page)).toBe('');

    /* The file really holds the text. */
    const saved = readFileSync(await file.path());
    await openFile(page, {
        name: 'again.docx',
        mimeType: 'application/vnd.openxmlformats-officedocument.wordprocessingml.document',
        buffer: saved,
    });
    await settle(page);
    expect(await documentText(page)).toContain('Kept in the file');

    /* And a new document is not called after the old one. */
    await fileMenu(page, /^New/);
    await settle(page);
    const second = page.waitForEvent('download');
    await fileMenu(page, /^Save/);
    expect((await second).suggestedFilename()).toBe('document.docx');
});

test('New, Save, Cancel, then New again: the slow save answers the first question only', async ({
    page,
}) => {
    await boot(page);
    await typeInto(page, 'First draft');
    await holdReplies(page, 'SAVE_DOCUMENT');
    await fileMenu(page, /^New/);
    await expect(page.getByRole('button', { name: 'Save', exact: true })).toBeFocused();
    await page.keyboard.press('Enter');
    await expect(page.getByRole('button', { name: 'Saving…' })).toBeVisible();
    await page.getByRole('button', { name: 'Cancel' }).click();
    await expect(dialog(page)).toHaveCount(0);

    await typeInto(page, 'Written after that save');
    await fileMenu(page, /^New/);
    await expect(dialog(page)).toBeVisible();
    await releaseReplies(page);
    await settle(page);
    await expect(dialog(page), 'the second question is still open').toBeVisible();
    expect(await documentText(page)).toBe('Written after that save');

    await page.getByRole('button', { name: 'Don’t save' }).click();
    await expect(dialog(page)).toHaveCount(0);
    expect(await documentText(page)).toBe('');
});

test('a save that fails keeps the document and says why; Close asks in its own words', async ({
    page,
}) => {
    await boot(page);
    await typeInto(page, 'Do not lose me');
    await answerWith(page, 'SAVE_DOCUMENT', {
        type: 'ERROR',
        message: 'SaveDocument: the disk is full',
        kind: 'Internal',
        command: 'SAVE_DOCUMENT',
    });
    await fileMenu(page, /^Close/);
    await expect(dialog(page)).toContainText('Closing it leaves an empty document');
    await page.keyboard.press('Enter');
    await expect(dialog(page).getByRole('alert')).toHaveText(
        'The document could not be saved: the disk is full',
    );
    await expectNoMessage(page.locator('.nge-fm__error'));
    await page.keyboard.press('Escape');
    expect(await documentText(page)).toBe('Do not lose me');

    await fileMenu(page, /^Close/);
    await expect(dialog(page).getByRole('alert'), 'the old error is gone').toHaveCount(0);
    await page.getByRole('button', { name: 'Don’t save' }).click();
    await expect(dialog(page)).toHaveCount(0);
    expect(await documentText(page)).toBe('');
});

test('a key typed just before the click still counts as unsaved', async ({ page }) => {
    await boot(page);
    await input(page).focus();
    expect(await unsaved(page)).toBe(false);
    /* One task: no reply can land between the key and the menu item. */
    await burst(page, [
        'x',
        { click: '.nge-fm__trigger' },
        { click: '.nge-fm__menu [data-nge-command="CLOSE_DOCUMENT"]' },
    ]);
    await expect(dialog(page)).toBeVisible();
    await page.keyboard.press('Escape');
    expect(await documentText(page)).toContain('x');
});

test('Open asks before the file picker, and only when something is unsaved', async ({ page }) => {
    await boot(page);
    /* Nothing unsaved: straight to the picker. */
    const first = page.waitForEvent('filechooser');
    await fileMenu(page, /^Open/);
    await (await first).setFiles(FIXTURE);
    await settle(page);
    const opened = await documentText(page);
    expect(opened).not.toBe('');

    await typeInto(page, 'Typed over it');
    let choosers = 0;
    page.on('filechooser', () => choosers++);
    await fileMenu(page, /^Open/);
    await expect(dialog(page)).toContainText('The file you open takes its place');
    expect(choosers).toBe(0);
    const second = page.waitForEvent('filechooser');
    await page.getByRole('button', { name: 'Don’t save' }).click();
    await (await second).setFiles(FIXTURE);
    await settle(page);
    expect(await documentText(page)).toBe(opened);
});

/* Issue #1436 - from a share or a stick a file takes its time, and the document
 * is there until it comes. */
const chooseText = async (page: Page, name: string, text: string): Promise<void> => {
    const box = page.waitForEvent('filechooser');
    await fileMenu(page, /^Open/);
    await (await box).setFiles({ name, mimeType: 'text/plain', buffer: Buffer.from(text) });
};

test('what was changed while the file was read is asked about, once', async ({ page }) => {
    await boot(page);
    await input(page).focus();
    await page.keyboard.press('ControlOrMeta+a');
    const read = await slowDisk(page);
    await chooseText(page, 'Letter.txt', 'The letter');
    await reading(page);
    /* With the mouse: the keys are for the file by now. */
    await (await ribbonTool(page, 'Home', 'Bold')).click();
    await expect.poll(() => unsaved(page)).toBe(true);
    await expect(dialog(page)).toHaveCount(0);

    await read();
    await expect(dialog(page)).toContainText('The file you open takes its place');
    expect(await documentText(page)).toContain('Hello world');
    await page.getByRole('button', { name: 'Don’t save' }).click();
    await expect.poll(() => documentText(page)).toBe('The letter');
    await expect(dialog(page)).toHaveCount(0);
    expect(await unsaved(page)).toBe(false);
});

test('of two files the one that was chosen last is opened, whichever is read first', async ({
    page,
}) => {
    await boot(page);
    const read = await slowDisk(page, 'First.txt');
    await chooseText(page, 'First.txt', 'The first one');
    await reading(page);
    await chooseText(page, 'Second.txt', 'The second one');
    await expect(page.locator('.a11y-mirror')).toContainText('The second one');

    await page.keyboard.type('Still ');
    await read();
    /* The keys go on when nothing is on its way any more. */
    await expect(page.locator('.a11y-mirror')).toContainText('Still');
    expect(await documentText(page)).toBe('Still The second one');
    await expect(dialog(page)).toHaveCount(0);
});

test('scrolling through a long document while a file is read is no change of it', async ({ page }) => {
    test.setTimeout(90_000);
    await boot(page);
    await openFile(page, PERF_50P);
    const read = await slowDisk(page);
    await chooseText(page, 'Letter.txt', 'The letter');
    await reading(page);
    /* On and on: the engine always has some of it before it. */
    await page.evaluate(() => {
        const view = document.querySelector<HTMLElement>('.editor-viewport')!;
        let steps = 0;
        const step = (): void => {
            view.scrollTop += 120;
            if (++steps === 5) (window as any).__scrolling = true;
            if (view.isConnected && !(window as any).__still) requestAnimationFrame(step);
        };
        step();
    });
    await page.waitForFunction(() => (window as any).__scrolling);
    await read();
    await expect(page.locator('.a11y-mirror')).toContainText('The letter');
    await page.evaluate(() => ((window as any).__still = true));
    await expect(dialog(page)).toHaveCount(0);
});

test('after New, the view starts at the top and a long new document lays out as it is scrolled', async ({
    page,
}) => {
    test.setTimeout(90_000);
    await boot(page);
    await openFile(page, PERF_50P);
    await settle(page);
    await scrollViewportTo(page, 40_000);
    await fileMenu(page, /^New/);
    await expect(counter(page)).toHaveText('Page 1 of 1');
    expect((await viewportScroll(page)).scrollTop).toBe(0);

    /* A paste long enough for many pages. The lazy layout must follow the
       scroll again: how deep it once went belonged to the old document. */
    await firePaste(page, {
        'text/plain': Array.from({ length: 600 }, (_, i) => `Line ${i + 1} of the new document`).join('\n'),
    });
    await settle(page);
    await page.keyboard.press('ControlOrMeta+Home');
    await settle(page);
    await expect
        .poll(
            async () => {
                await page.evaluate(() => {
                    const v = document.querySelector<HTMLElement>('.editor-viewport')!;
                    v.scrollTop = v.scrollHeight;
                });
                return counter(page).innerText();
            },
            { timeout: 30_000 },
        )
        /* The caret stayed at the top; without a "+" that is all of them. */
        .toMatch(/^Page 1 of \d+$/);
    await expect(page.locator('.a11y-mirror')).toContainText('Line 600 of the new document');
});

/** Let go of a file over the page. */
async function drop(page: Page, path: string, name: string): Promise<void> {
    await page.evaluate(
        ({ bytes, name }) => {
            const files = new DataTransfer();
            files.items.add(new File([new Uint8Array(bytes)], name));
            document.querySelector('.editor-viewport')!.dispatchEvent(
                new DragEvent('drop', {
                    bubbles: true,
                    cancelable: true,
                    dataTransfer: files,
                }),
            );
        },
        { bytes: [...readFileSync(path)], name },
    );
}

test('a file dropped on the page asks first, then opens like File > Open', async ({ page }) => {
    await boot(page);
    await typeInto(page, 'Unsaved work');
    await drop(page, FIXTURE, 'Dropped.docx');
    await expect(dialog(page)).toBeVisible();
    await page.keyboard.press('Escape');
    expect(await documentText(page), 'Cancel keeps the document').toBe('Unsaved work');

    await drop(page, FIXTURE, 'Dropped.docx');
    await page.getByRole('button', { name: 'Don’t save' }).click();
    await expect.poll(() => documentText(page)).not.toBe('Unsaved work');
    /* It is the open document in every way: a save carries its name. */
    const download = page.waitForEvent('download');
    await page.keyboard.press('ControlOrMeta+s');
    expect((await download).suggestedFilename()).toBe('Dropped.docx');

    /* A file that is no document is refused in words, and changes nothing. */
    const text = await documentText(page);
    await drop(page, PERF_50P.replace(/50p\.docx$/, '../../README.md'), 'Broken.docx');
    await expect(page.locator('.nge-fm__error')).toBeVisible();
    expect(await documentText(page)).toBe(text);
});

/* Issue #1000. */
test('a file dropped while a dialog is open does nothing: the dialog is about this document', async ({
    page,
}) => {
    await boot(page);
    await typeInto(page, 'Unsaved work');
    await (await ribbonTool(page, 'Layout', 'Page setup')).click();
    const setup = page.getByRole('dialog', { name: 'Page Setup' });
    await expect(setup).toBeVisible();
    await drop(page, FIXTURE, 'Behind.docx');
    await settle(page);
    await expect(setup).toBeVisible();
    await expect(dialog(page)).toHaveCount(0);
    expect(await documentText(page)).toBe('Unsaved work');
});

test('a file that cannot be read says so, and the document stays', async ({ page }) => {
    await boot(page);
    await typeInto(page, 'Still here');
    await page.evaluate(() => {
        File.prototype.arrayBuffer = () => Promise.reject(new DOMException('gone', 'NotFoundError'));
    });
    await page.locator('.nge-fm input[type="file"]').setInputFiles(FIXTURE);
    await expect(page.locator('.nge-fm__error')).toContainText('“simple_text.docx” could not be read.');
    expect(await documentText(page)).toBe('Still here');
});
