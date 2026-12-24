import { readFileSync } from 'node:fs';
import { fileURLToPath } from 'node:url';
import { test, expect, type Locator, type Page } from '@playwright/test';
import { boot, documentText, settle } from './helpers/editor';
import { documentXml, storedDocx } from './helpers/docx';
import { Walk } from './helpers/interface-walk';
import { replyTo } from './helpers/replies';

/* Issue #1188 - File > Recent files: what was opened or saved in this browser,
 * newest first. The files are the origin's own (`navigator.storage`), whose
 * handles the browser really keeps in its store; the boxes and the question
 * "May this page read it?", which nothing can drive, are answered here. */

/* Many steps each: a busy machine needs more than the usual 30 s. */
test.describe.configure({ timeout: 90_000 });

const docx = (text: string) =>
    storedDocx(documentXml(`<w:p><w:r><w:t>${text}</w:t></w:r></w:p>`));
/** Its password is `pass`. */
const ENCRYPTED = readFileSync(
    fileURLToPath(new URL('./fixtures/encrypted_agile.docx', import.meta.url)),
);

interface Disk {
    /** The files the next boxes are answered with. */
    boxes: string[];
    answer: PermissionState;
    asked: string[];
}
type Where = Window & { __disk: Disk };

async function useFiles(page: Page): Promise<void> {
    await page.addInitScript(() => {
        const disk: Disk = { boxes: [], answer: 'granted', asked: [] };
        /* A handle out of the store may do nothing until the user says so. */
        const allowed = new Set<string>();
        const box = async (mode: string, options?: { create: boolean }) => {
            const folder = await navigator.storage.getDirectory();
            const handle = await folder.getFileHandle(disk.boxes.shift()!, options);
            allowed.add(`${mode} ${handle.name}`);
            return handle;
        };
        Object.assign(window, {
            __disk: disk,
            showOpenFilePicker: async () => [await box('read')],
            showSaveFilePicker: () => box('readwrite', { create: true }),
        });
        Object.assign(FileSystemFileHandle.prototype, {
            async queryPermission(this: FileSystemFileHandle, { mode }: { mode: string }) {
                return allowed.has(`${mode} ${this.name}`) ? 'granted' : 'prompt';
            },
            async requestPermission(this: FileSystemFileHandle, { mode }: { mode: string }) {
                disk.asked.push(`${mode} ${this.name}`);
                if (!navigator.userActivation.isActive) {
                    throw new DOMException('Must be handling a user gesture', 'SecurityError');
                }
                if (disk.answer === 'granted') allowed.add(`${mode} ${this.name}`);
                return disk.answer;
            },
        });
    });
    await boot(page);
}

const put = (page: Page, name: string, content: Uint8Array): Promise<void> =>
    page.evaluate(
        async ([name, b64]) => {
            const folder = await navigator.storage.getDirectory();
            const out = await (await folder.getFileHandle(name, { create: true })).createWritable();
            await out.write(Uint8Array.from(atob(b64), (c) => c.charCodeAt(0)));
            await out.close();
        },
        [name, Buffer.from(content).toString('base64')] as const,
    );
const answer = (page: Page, given: Partial<Disk>): Promise<void> =>
    page.evaluate((given) => void Object.assign((window as unknown as Where).__disk, given), given);
const asked = (page: Page): Promise<string[]> =>
    page.evaluate(() => (window as unknown as Where).__disk.asked);

const input = (page: Page) => page.locator('textarea[data-nge-hidden-input]');
const item = (page: Page, name: string | RegExp) => page.getByRole('menuitem', { name });
const files = (page: Page): Locator =>
    page.getByRole('menu', { name: 'Recent files' }).locator('.nge-recent__row bdi');
const alert = (page: Page) => page.locator('.nge-fm__error');

const openMenu = (page: Page) => page.getByRole('button', { name: 'File', exact: true }).click();
async function showList(page: Page): Promise<void> {
    await openMenu(page);
    await item(page, 'Recent files').click();
}
const opening = async (page: Page, act: () => Promise<unknown>): Promise<void> => {
    await replyTo(page, ['OPEN_DOCUMENT'], act);
    await settle(page);
};
async function openFromBox(page: Page, name: string): Promise<void> {
    await answer(page, { boxes: [name] });
    await opening(page, async () => {
        await openMenu(page);
        await item(page, /^Open…/).click();
    });
}
const openFromList = (page: Page, name: string): Promise<void> =>
    opening(page, async () => {
        await showList(page);
        await files(page).getByText(name, { exact: true }).click();
    });

test('what was opened and saved is listed, newest first, and opens again after a reload', async ({
    page,
}) => {
    /* Two starts of the editor, and seven files. */
    test.setTimeout(240_000);
    await useFiles(page);
    await openMenu(page);
    await expect(item(page, 'Recent files')).toBeDisabled();
    await expect(item(page, 'Recent files')).toHaveAttribute(
        'title',
        'Files you open or save appear here',
    );
    await page.keyboard.press('Escape');

    await put(page, 'One.docx', docx('The first'));
    await put(page, 'Two.docx', docx('The second'));
    await openFromBox(page, 'One.docx');
    await openFromBox(page, 'Two.docx');
    await answer(page, { boxes: ['Three.docx'] });
    await page.keyboard.press('F12');
    await expect(page.locator('.nge-fm__save')).toHaveText('Saved “Three.docx”.');
    await showList(page);
    await expect(files(page)).toHaveText(['Three.docx', 'Two.docx', 'One.docx']);

    await page.reload();
    await page.waitForFunction(() => (window as any).__paintIdle === true);
    await openFromList(page, 'One.docx');
    expect(await documentText(page)).toBe('The first');
    /* The browser asks: the list is no permission. */
    expect(await asked(page)).toEqual(['read One.docx']);
    await showList(page);
    await expect(files(page)).toHaveText(['One.docx', 'Three.docx', 'Two.docx']);
    await page.keyboard.press('Escape');
    await page.keyboard.press('Escape');

    /* It is the file itself: Save writes into it. */
    await input(page).focus();
    await page.keyboard.press('ControlOrMeta+a');
    await page.keyboard.type('Changed');
    await page.keyboard.press('ControlOrMeta+s');
    await expect(page.locator('.nge-fm__save')).toHaveText('Saved “One.docx”.');
    expect(await asked(page)).toEqual(['read One.docx', 'readwrite One.docx']);
    await openFromList(page, 'Two.docx');
    await openFromList(page, 'One.docx');
    expect(await documentText(page)).toBe('Changed');
});

test('with the keys alone: open one, take one off, clear the list', async ({ page }) => {
    await useFiles(page);
    for (const name of ['A.docx', 'B.docx', 'C.docx']) {
        await put(page, name, docx(`Text of ${name}`));
        await openFromBox(page, name);
    }
    const focused = page.locator('.nge-recent [role="menuitem"]:focus');
    const openList = async () => {
        await page.getByRole('button', { name: 'File', exact: true }).focus();
        await page.keyboard.press('Enter');
        await page.keyboard.press('r');
        await expect(item(page, 'Recent files')).toBeFocused();
        await page.keyboard.press('ArrowRight');
        await expect(focused).toHaveText(/C\.docx/);
    };
    await openList();
    await page.keyboard.press('ArrowDown');
    await expect(focused).toHaveText(/B\.docx/);
    await page.keyboard.press('Delete');
    await expect(files(page)).toHaveText(['C.docx', 'A.docx']);
    await expect(focused).toHaveText(/A\.docx/);
    await opening(page, () => page.keyboard.press('Enter'));
    await expect(input(page)).toBeFocused();
    await page.keyboard.type('In it: ');
    expect(await documentText(page)).toBe('In it: Text of A.docx');
    await page.keyboard.press('ControlOrMeta+s');
    await expect(page.locator('.nge-fm__save')).toHaveText('Saved “A.docx”.');

    /* The cross does the same for the pointer; the last one closes the menu. */
    await showList(page);
    await expect(files(page)).toHaveText(['A.docx', 'C.docx']);
    await page.getByTitle('Remove from the list').first().click();
    await expect(files(page)).toHaveText(['C.docx']);
    await expect(focused).toHaveText(/C\.docx/);
    await page.keyboard.press('End');
    await expect(focused).toHaveText('Clear the list');
    await page.keyboard.press('Enter');
    await expect(page.getByRole('menu')).toHaveCount(0);
    await openMenu(page);
    await expect(item(page, 'Recent files')).toBeDisabled();
});

test('a file that is gone, and one the browser may not read, say so and change nothing', async ({
    page,
}) => {
    await useFiles(page);
    await put(page, 'Gone.docx', docx('Not for long'));
    await put(page, 'Kept.docx', docx('Still here'));
    await openFromBox(page, 'Gone.docx');
    await openFromBox(page, 'Kept.docx');
    await page.evaluate(async () =>
        (await navigator.storage.getDirectory()).removeEntry('Gone.docx'),
    );
    await showList(page);
    await files(page).getByText('Gone.docx').click();
    await expect(alert(page)).toContainText('“Gone.docx” is not there any more.');
    expect(await documentText(page)).toBe('Still here');
    await alert(page).getByRole('button', { name: 'Remove from the list' }).click();
    await expect(alert(page)).toHaveCount(0);
    await showList(page);
    await expect(files(page)).toHaveText(['Kept.docx']);
    await page.keyboard.press('Escape');
    await page.keyboard.press('Escape');

    await page.reload();
    await page.waitForFunction(() => (window as any).__paintIdle === true);
    await answer(page, { answer: 'denied' });
    const before = await documentText(page);
    await showList(page);
    await files(page).getByText('Kept.docx').click();
    await expect(alert(page)).toContainText('“Kept.docx” was not opened: the browser may not read it.');
    await expect(alert(page).getByRole('button', { name: 'Remove from the list' })).toHaveCount(0);
    expect(await documentText(page)).toBe(before);
});

test('unsaved words are asked about first, also when the file chosen is the open one', async ({
    page,
}) => {
    await useFiles(page);
    await put(page, 'Mine.docx', docx('Old'));
    await put(page, 'Other.docx', docx('Other'));
    await openFromBox(page, 'Other.docx');
    await openFromBox(page, 'Mine.docx');
    await input(page).focus();
    await page.keyboard.press('ControlOrMeta+End');
    await page.keyboard.type(' and new');
    const question = page.getByRole('dialog', { name: 'Save your changes?' });
    await showList(page);
    await files(page).getByText('Other.docx').click();
    await question.getByRole('button', { name: 'Cancel' }).click();
    expect(await documentText(page)).toBe('Old and new');

    /* Its own file: what was read of it before the save is void. */
    await showList(page);
    await files(page).getByText('Mine.docx').click();
    await opening(page, () => question.getByRole('button', { name: 'Save', exact: true }).click());
    await expect(alert(page)).toHaveCount(0);
    expect(await documentText(page)).toBe('Old and new');
});

test('a file with a password is not listed', async ({ page }) => {
    await useFiles(page);
    await put(page, 'Plain.docx', docx('Plain'));
    await put(page, 'Secret.docx', ENCRYPTED);
    await openFromBox(page, 'Plain.docx');
    await openFromBox(page, 'Secret.docx');
    const asks = page.getByRole('dialog', { name: 'Password required' });
    await asks.getByRole('textbox').fill('pass');
    await opening(page, () => page.keyboard.press('Enter'));
    await expect(asks).toHaveCount(0);
    await showList(page);
    await expect(files(page)).toHaveText(['Plain.docx']);
});

test('a file that is saved with a password is listed no more', async ({ page }) => {
    await useFiles(page);
    await put(page, 'Plain.docx', docx('Plain'));
    await openFromBox(page, 'Plain.docx');
    await showList(page);
    await expect(files(page)).toHaveText(['Plain.docx']);
    await page.keyboard.press('Escape');
    await item(page, /^Encrypt with password/).click();
    const box = page.getByRole('dialog', { name: 'Encrypt Document' });
    await box.getByLabel('Password', { exact: true }).fill('Sesame');
    await box.getByLabel('Reenter password').fill('Sesame');
    await page.keyboard.press('Enter');
    await expect(box).toBeHidden();
    await page.keyboard.press('ControlOrMeta+s');
    await expect(page.locator('.nge-fm__save')).toHaveText('Saved “Plain.docx”.');
    await openMenu(page);
    await expect(item(page, 'Recent files')).toBeDisabled();
});

test('in the Arabic interface it opens to the left, and long names lose their middle', async ({
    page,
}) => {
    await page.addInitScript(() => localStorage.setItem('nge.language', 'ar'));
    await page.setViewportSize({ width: 1280, height: 800 });
    await useFiles(page);
    const long = 'A very long name of a quarterly report for the whole company 2026.docx';
    await put(page, 'تقرير المبيعات.docx', docx('أهلا'));
    await put(page, long, docx('Long'));
    const file = page.getByRole('button', { name: 'ملف', exact: true });
    for (const name of ['تقرير المبيعات.docx', long]) {
        await answer(page, { boxes: [name] });
        await opening(page, async () => {
            await file.click();
            await item(page, /^فتح…/).click();
        });
    }
    await file.click();
    await item(page, 'الملفات الأخيرة').click();
    const list = page.getByRole('menu', { name: 'الملفات الأخيرة' });
    await expect(list.locator('bdi')).toHaveText([
        /^A very long name.+….+2026\.docx$/,
        'تقرير المبيعات.docx',
    ]);
    await expect(list.getByRole('menuitem').first()).toHaveAttribute('title', long);
    const walk = new Walk(page);
    await walk.look('recent files');
    /* The names of files and fonts are nobody's words. */
    expect(walk.found.filter((f) => !/\.docx|nge-font__origin/.test(f))).toEqual([]);
    const box = (await list.boundingBox())!;
    const parent = (await page.locator('.nge-fm__menu').first().boundingBox())!;
    expect(box.x).toBeGreaterThanOrEqual(0);
    expect(box.x + box.width).toBeLessThanOrEqual(parent.x + 1);
});

test('a browser without handles to files has no such item', async ({ page }) => {
    await boot(page);
    await openMenu(page);
    await expect(item(page, /^Open…/)).toBeVisible();
    await expect(item(page, 'Recent files')).toHaveCount(0);
});
