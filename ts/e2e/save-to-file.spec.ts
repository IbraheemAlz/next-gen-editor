import { test, expect, type Page } from '@playwright/test';
import { boot, burst, documentText, settle } from './helpers/editor';
import {
    answerBoxes,
    asked,
    dropFromDisk,
    failWrites,
    holdWrites,
    onDisk,
    releaseWrites,
    textOnDisk,
    useDisk,
    written,
} from './helpers/disk';
import { documentXml, storedDocx } from './helpers/docx';
import { replyTo } from './helpers/replies';

/* Issue #895 - Save writes into the user's own file, and the document counts
 * as saved once that file is written: a cancelled box, a refused permission or
 * a failed write keeps the document, unsaved, and says why. Everything goes
 * through the real menu and keyboard; `__engineClient` is only read
 * (`hasUnsavedChanges`). */

const docx = (text: string) =>
    storedDocx(documentXml(`<w:p><w:r><w:t>${text}</w:t></w:r></w:p>`));
const REPORT = { 'Report.docx': docx('The report') };

const input = (page: Page) => page.locator('textarea[data-nge-hidden-input]');
const question = (page: Page) => page.getByRole('dialog', { name: 'Save your changes?' });
const alert = (page: Page) => page.locator('.nge-fm__error');
const says = (page: Page) => page.locator('.nge-fm__save');

async function fileMenu(page: Page, item: RegExp): Promise<void> {
    await page.locator('.nge-fm__trigger').click();
    await page.getByRole('menuitem', { name: item }).click();
}

async function open(page: Page, name: string): Promise<void> {
    await answerBoxes(page, name);
    /* The page reads the file first: the engine hears of it in its own time. */
    await replyTo(page, ['OPEN_DOCUMENT'], () => fileMenu(page, /^Open/));
    await settle(page);
}

/** Type at the start of the document, or over all of it. */
async function type(page: Page, text: string, where: 'Home' | 'a' = 'Home'): Promise<void> {
    await input(page).focus();
    await page.keyboard.press(`ControlOrMeta+${where}`);
    await page.keyboard.type(text);
    await settle(page);
}

const save = (page: Page) => page.keyboard.press('ControlOrMeta+s');

const unsaved = (page: Page): Promise<boolean> =>
    page.evaluate(() => (window as any).__engineClient.hasUnsavedChanges as boolean);

/** Fail the test when anything is downloaded. */
function noDownloads(page: Page): void {
    page.on('download', (d) => {
        throw new Error(`downloaded ${d.suggestedFilename()}`);
    });
}

test('Open, type, Ctrl+S: the file itself is written, and only then is the document saved', async ({
    page,
}) => {
    await useDisk(page, REPORT);
    noDownloads(page);
    await boot(page);
    await open(page, 'Report.docx');
    expect(await documentText(page)).toBe('The report');
    await type(page, 'One. ');
    expect(await unsaved(page)).toBe(true);

    await holdWrites(page);
    await save(page);
    await expect(says(page), 'a write that takes a while').toHaveText('Saving “Report.docx”…');
    expect(await unsaved(page), 'the engine has answered, the file is not there').toBe(true);
    await releaseWrites(page);
    await expect(says(page)).toHaveText('Saved “Report.docx”.');
    expect(await unsaved(page)).toBe(false);
    expect(await textOnDisk(page, 'Report.docx')).toBe('One. The report');
    /* The browser asks once whether this page may change the file. */
    expect(await asked(page)).toEqual(['open', 'change Report.docx?']);

    await type(page, 'Two. ');
    await fileMenu(page, /^Save Ctrl/);
    await expect.poll(() => textOnDisk(page, 'Report.docx')).toBe('Two. One. The report');
    expect(await asked(page)).toHaveLength(2);

    /* Saved: New does not ask. */
    await fileMenu(page, /^New/);
    await expect.poll(() => documentText(page)).toBe('');
    await expect(question(page)).toHaveCount(0);
});

test('what is typed while the file is written is not in it, and stays unsaved', async ({ page }) => {
    await useDisk(page, REPORT);
    await boot(page);
    await open(page, 'Report.docx');
    await type(page, 'Before. ');
    await holdWrites(page);
    await save(page);
    await expect(says(page)).toHaveText('Saving “Report.docx”…');
    await burst(page, ['L', 'a', 't', 'e', 'r', ' ']);
    await settle(page);
    await releaseWrites(page);
    await expect(says(page)).toHaveText('Saved “Report.docx”.');
    expect(await textOnDisk(page, 'Report.docx')).toBe('Before. The report');
    expect(await unsaved(page), 'the last words are in no file').toBe(true);
    await fileMenu(page, /^New/);
    await expect(question(page)).toContainText('“Report.docx” has changes');
    await page.getByRole('button', { name: 'Save', exact: true }).click();
    await expect.poll(() => documentText(page)).toBe('');
    expect(await textOnDisk(page, 'Report.docx')).toBe('Before. Later The report');
});

test('two saves in a row: one write after the other, the last one wins', async ({ page }) => {
    await useDisk(page, REPORT);
    await boot(page);
    await open(page, 'Report.docx');
    await type(page, 'One. ');
    await holdWrites(page);
    await save(page);
    await expect(says(page)).toHaveText('Saving “Report.docx”…');
    await type(page, 'Two. ');
    await save(page);
    await save(page);
    await releaseWrites(page);
    await expect.poll(() => written(page)).toEqual(['Report.docx', 'Report.docx']);
    expect(await textOnDisk(page, 'Report.docx')).toBe('Two. One. The report');
    await expect.poll(() => unsaved(page)).toBe(false);
});

const REFUSALS = [
    ['a refused permission', 'permission', '', 'the browser may not change it'],
    ['a full disk', 'close', 'QuotaExceededError', 'the disk is full'],
    ['a file another program holds', 'create', 'NoModificationAllowedError', 'another program'],
    ['a file that is gone', 'create', 'NotFoundError', 'is gone'],
] as const;
for (const [what, at, error, why] of REFUSALS) {
    test(`${what}: not saved, said until it is read, and New keeps the document`, async ({
        page,
    }) => {
        await useDisk(page, REPORT);
        noDownloads(page);
        await boot(page);
        await open(page, 'Report.docx');
        await type(page, 'Keep me. ');
        await failWrites(page, at, error);
        await save(page);
        await expect(alert(page)).toContainText(why);
        await expect(alert(page)).toContainText('“Report.docx”');
        expect(await unsaved(page)).toBe(true);
        expect(await textOnDisk(page, 'Report.docx'), 'the file is as it was').toBe('The report');
        await alert(page).getByRole('button', { name: 'Dismiss' }).click();
        await expect(alert(page)).toHaveCount(0);

        /* The file that is gone is forgotten: the next save asks for a place. */
        const gone = error === 'NotFoundError';
        if (gone) await answerBoxes(page, 'Elsewhere.docx');
        await fileMenu(page, /^New/);
        await page.getByRole('button', { name: 'Save', exact: true }).click();
        await expect(question(page).getByRole('alert')).toContainText(why);
        expect(await alert(page).count(), 'the box says it, nobody else').toBe(0);
        expect(await documentText(page)).toBe('Keep me. The report');

        /* Another place helps, and the document goes once it is in there. */
        await failWrites(page);
        await answerBoxes(page, 'Copy.docx');
        await page
            .getByRole('button', { name: gone ? 'Save' : 'Save as…', exact: true })
            .click();
        await expect(question(page)).toHaveCount(0);
        await expect.poll(() => documentText(page)).toBe('');
        expect(await textOnDisk(page, 'Copy.docx')).toBe('Keep me. The report');
        expect(await textOnDisk(page, 'Report.docx')).toBe('The report');
    });
}

/* Issue #1022. */
test('File > New > Save, then Cancel in the browser’s box: the document stays, and so does the question', async ({
    page,
}) => {
    await useDisk(page);
    noDownloads(page);
    await boot(page);
    await type(page, 'Do not lose me', 'a');
    await fileMenu(page, /^New/);
    await page.getByRole('button', { name: 'Save', exact: true }).click();
    await expect(question(page).getByRole('alert')).toHaveText(
        'The document is not saved: you chose no place for it.',
    );
    expect(await asked(page)).toEqual(['save document.docx']);
    expect(await documentText(page)).toBe('Do not lose me');
    expect(await unsaved(page)).toBe(true);

    await answerBoxes(page, 'Mine.docx');
    await page.getByRole('button', { name: 'Save', exact: true }).click();
    await expect(question(page)).toHaveCount(0);
    await expect.poll(() => documentText(page)).toBe('');
    expect(await textOnDisk(page, 'Mine.docx')).toBe('Do not lose me');
    /* It is in a file for certain: nothing to recover. */
    await settle(page);
    await expect(page.locator('[data-kind="previous-session"]')).toHaveCount(0);
});

test('Save as: the menu, Ctrl+Shift+S and F12 ask for a place, and Save goes there from then on', async ({
    page,
}) => {
    await useDisk(page, REPORT);
    noDownloads(page);
    await boot(page);
    await open(page, 'Report.docx');
    await type(page, 'x');
    await answerBoxes(page, 'Menu.docx', 'Keys.docx', 'F12.docx');
    await fileMenu(page, /^Save as/);
    await expect(says(page)).toHaveText('Saved “Menu.docx”.');
    await page.keyboard.press('ControlOrMeta+Shift+S');
    await expect(says(page)).toHaveText('Saved “Keys.docx”.');
    await page.keyboard.press('F12');
    await expect(says(page)).toHaveText('Saved “F12.docx”.');
    expect(await asked(page)).toEqual([
        'open',
        'save Report.docx',
        'save Menu.docx',
        'save Keys.docx',
    ]);
    expect(await unsaved(page)).toBe(false);

    await type(page, 'y');
    await save(page);
    await expect.poll(() => written(page)).toEqual(['Menu.docx', 'Keys.docx', 'F12.docx', 'F12.docx']);
    expect(await textOnDisk(page, 'F12.docx')).toBe('yxThe report');
    expect(await textOnDisk(page, 'Report.docx'), 'the file it came from').toBe('The report');

    /* A box that is cancelled changes nothing, not even where Save goes. */
    await type(page, 'z');
    await page.keyboard.press('F12');
    await expect(alert(page)).toContainText('you chose no place for it');
    expect(await unsaved(page)).toBe(true);
    await save(page);
    await expect.poll(() => textOnDisk(page, 'F12.docx')).toBe('zyxThe report');
    await expect(alert(page), 'saved after all').toHaveCount(0);
});

test('a text or web page is never overwritten: it is saved as a new Word file', async ({ page }) => {
    const sources = { 'notes.txt': 'Plain notes', 'page.html': '<p>A web page</p>' };
    await useDisk(
        page,
        Object.fromEntries(Object.entries(sources).map(([n, t]) => [n, Buffer.from(t)])),
    );
    await boot(page);
    for (const [name, content] of Object.entries(sources)) {
        await open(page, name);
        await type(page, '! ');
        const target = name.replace(/\..*$/, '.docx');
        await answerBoxes(page, target);
        await save(page);
        await expect(says(page)).toHaveText(`Saved “${target}”.`);
        expect((await asked(page)).at(-1)).toBe(`save ${target}`);
        expect((await onDisk(page, name)).toString()).toBe(content);
        expect(await textOnDisk(page, target)).toMatch(/^! /);
    }
});

test('a file dropped on the page is saved in place like one from Open', async ({ page }) => {
    await useDisk(page, REPORT);
    noDownloads(page);
    await boot(page);
    await dropFromDisk(page, 'Report.docx');
    await expect.poll(() => documentText(page)).toBe('The report');
    await type(page, 'Dropped. ');
    await save(page);
    await expect(says(page)).toHaveText('Saved “Report.docx”.');
    expect(await asked(page)).toEqual(['change Report.docx?']);
    expect(await textOnDisk(page, 'Report.docx')).toBe('Dropped. The report');
});

test('no other document is ever written into the file: New, a host’s own open, a recovered one', async ({
    page,
}) => {
    await useDisk(page, REPORT);
    await boot(page);
    /* An unsaved document that a reload sets aside. */
    page.on('dialog', (d) => void d.accept());
    await type(page, 'Set aside');
    await page.reload();
    await page.waitForFunction(() => (window as any).__paintIdle === true);

    const openReport = () => open(page, 'Report.docx');
    const others: [string, () => Promise<unknown>][] = [
        ['New', () => fileMenu(page, /^New/)],
        [
            'the host',
            () =>
                page.evaluate(
                    (bytes) =>
                        (window as any).__engineClient.openDocument(new Uint8Array(bytes), 'docx'),
                    [...docx('From the host')],
                ),
        ],
        ['Recover', () => page.getByRole('button', { name: 'Recover', exact: true }).click()],
    ];
    for (const [name, other] of others) {
        await openReport();
        await other();
        await expect(page.locator('.a11y-mirror'), name).not.toContainText('The report');
        const before = (await asked(page)).length;
        await save(page);
        await expect(alert(page), `${name}: Save asks for a place`).toContainText('no place');
        expect((await asked(page)).slice(before)).toEqual(['save document.docx']);
        expect(await textOnDisk(page, 'Report.docx')).toBe('The report');
        await alert(page).getByRole('button', { name: 'Dismiss' }).click();
    }
    expect(await written(page)).toEqual([]);
});

test('a crash that lost nothing: Save still goes into the file', async ({ page }) => {
    await useDisk(page, REPORT);
    await boot(page);
    await open(page, 'Report.docx');
    await type(page, 'Before the crash. ');
    await page.evaluate(async () => {
        await (window as any).__engineClient.armTrap(1);
        await (window as any).__dispatch({ type: 'PING' }).catch(() => undefined);
    });
    await page.waitForFunction(() => (window as any).__recovered === true, undefined, {
        timeout: 20_000,
    });
    expect(await documentText(page)).toBe('Before the crash. The report');
    expect(await unsaved(page)).toBe(true);
    await save(page);
    await expect(says(page)).toHaveText('Saved “Report.docx”.');
    expect(await asked(page)).toEqual(['open', 'change Report.docx?']);
    expect(await textOnDisk(page, 'Report.docx')).toBe('Before the crash. The report');
    expect(await unsaved(page)).toBe(false);
});

test('Open after a long save: one more click, never nothing', async ({ page }) => {
    await useDisk(page, REPORT);
    await boot(page);
    await type(page, 'x');
    /* The browser forgets a click after a few seconds; a save may take longer. */
    const forget = (forgotten: boolean) =>
        page.evaluate((forgotten) => {
            Object.defineProperty(navigator, 'userActivation', {
                configurable: true,
                value: { isActive: !forgotten },
            });
        }, forgotten);
    await fileMenu(page, /^Open/);
    await holdWrites(page);
    await answerBoxes(page, 'Mine.docx', 'Report.docx');
    await page.getByRole('button', { name: 'Save', exact: true }).click();
    await expect(says(page)).toHaveText('Saving “Mine.docx”…');
    await forget(true);
    await releaseWrites(page);
    await expect(says(page)).toContainText('The browser needs one more click');
    expect(await asked(page)).toEqual(['save document.docx']);
    await forget(false);
    await page.getByRole('button', { name: 'Choose a file…' }).click();
    await expect.poll(() => documentText(page)).toBe('The report');
    await expect(says(page)).not.toContainText('one more click');
});
