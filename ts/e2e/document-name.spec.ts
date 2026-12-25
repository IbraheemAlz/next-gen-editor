import { test, expect, type Page } from '@playwright/test';
import { boot, documentText, openTab, settle } from './helpers/editor';
import {
    answerBoxes,
    asked,
    holdWrites,
    releaseWrites,
    textOnDisk,
    useDisk,
    written,
} from './helpers/disk';
import { documentXml, storedDocx } from './helpers/docx';
import { eventLog } from './helpers/event-log';
import { downloaded, newDocument, openFile } from './helpers/files';
import { Walk } from './helpers/interface-walk';
import { replyTo } from './helpers/replies';

/* Issue #1186 - the document has a name one sees: in the line above the ribbon
 * and in the browser's tab, with what is not saved yet, and a click changes it.
 * Everything goes through the real mouse and keyboard. */

/* Many steps each: a busy machine needs more than the usual 30 s. */
test.describe.configure({ timeout: 90_000 });

const APP = 'Next-Gen Editor';
const WORD = 'application/vnd.openxmlformats-officedocument.wordprocessingml.document';
const docx = (text: string) =>
    storedDocx(documentXml(`<w:p><w:r><w:t>${text}</w:t></w:r></w:p>`));
const file = (name: string, text = 'The report') => ({
    name,
    mimeType: WORD,
    buffer: Buffer.from(docx(text)),
});

const input = (page: Page) => page.locator('textarea[data-nge-hidden-input]');
const name = (page: Page) => page.locator('.nge-docname__name');
const box = (page: Page) => page.getByRole('textbox', { name: 'Name of the document' });
const word = (page: Page) => page.locator('.nge-docname__state');
const save = (page: Page) => page.keyboard.press('ControlOrMeta+s');

/** Open a file of the disk with the menu and the browser's box. */
async function openFromDisk(page: Page, which: string): Promise<void> {
    await answerBoxes(page, which);
    await replyTo(page, ['OPEN_DOCUMENT'], async () => {
        await page.locator('.nge-fm__trigger').click();
        await page.getByRole('menuitem', { name: /^Open/ }).click();
    });
    await settle(page);
}

async function rename(page: Page, to: string): Promise<void> {
    await name(page).click();
    await expect(box(page)).toBeFocused();
    await page.keyboard.type(to);
    await page.keyboard.press('Enter');
}

async function typeAtStart(page: Page, text: string): Promise<void> {
    await input(page).focus();
    await page.keyboard.press('ControlOrMeta+Home');
    await page.keyboard.type(text);
    await settle(page);
}

test('a new document, a file, typing and saving: the name and the tab say it', async ({ page }) => {
    await boot(page);
    await newDocument(page);
    await expect(name(page)).toHaveText('Untitled document');
    await expect(word(page), 'nobody has written on it').toHaveCount(0);
    await expect(page).toHaveTitle(`Untitled document – ${APP}`);

    await page.keyboard.type('Hello');
    await expect(word(page)).toHaveText('Not saved');
    await expect(page).toHaveTitle(`*Untitled document – ${APP}`);

    const { name: as } = await downloaded(page, () => save(page));
    expect(as).toBe('document.docx');
    await expect(word(page)).toHaveText('Saved');
    await expect(name(page), 'as the file is called').toHaveText('document.docx');
    await expect(page).toHaveTitle(`document.docx – ${APP}`);

    await openFile(page, file('Report.docx'));
    await expect(name(page)).toHaveText('Report.docx');
    await expect(word(page)).toHaveText('Saved');
    await expect(page).toHaveTitle(`Report.docx – ${APP}`);
    await typeAtStart(page, 'x');
    await expect(word(page)).toHaveText('Not saved');
    await expect(page).toHaveTitle(`*Report.docx – ${APP}`);
});

test('a click renames it: the next Save uses that name, and the keys go back to the page', async ({
    page,
}) => {
    await boot(page);
    await openFile(page, file('Report.docx'));
    await typeAtStart(page, '');
    await rename(page, 'Quarterly figures');
    await expect(name(page)).toHaveText('Quarterly figures.docx');
    await expect(word(page), 'no file is called so').toHaveText('Not saved');
    await expect(page).toHaveTitle(`*Quarterly figures.docx – ${APP}`);
    await expect(input(page)).toBeFocused();
    await page.keyboard.type('New. ');
    expect(await documentText(page)).toBe('New. The report');

    const { name: as } = await downloaded(page, () => save(page));
    expect(as).toBe('Quarterly figures.docx');
    await expect(word(page)).toHaveText('Saved');

    /* Escape gives up; a press on the page is as good as Enter. */
    await name(page).click();
    await page.keyboard.type('Wrong');
    await page.keyboard.press('Escape');
    await expect(name(page)).toHaveText('Quarterly figures.docx');
    await expect(word(page)).toHaveText('Saved');
    await expect(input(page)).toBeFocused();
    await name(page).click();
    await expect(box(page)).toHaveValue('Quarterly figures');
    await page.keyboard.press('End');
    await page.keyboard.type(' 2');
    const at = (await page.locator('.editor-page').first().boundingBox())!;
    await page.mouse.click(at.x + at.width / 2, at.y + 200);
    await expect(name(page)).toHaveText('Quarterly figures 2.docx');
    await expect(input(page)).toBeFocused();
});

test('with the keys alone, and only letters a file name may have', async ({ page }) => {
    await boot(page);
    await openFile(page, file('Report.docx'));
    await name(page).focus();
    await page.keyboard.press('Enter');
    await expect(box(page)).toBeFocused();
    await expect(box(page)).toHaveAccessibleDescription('The next Save uses this name.');
    await page.keyboard.type('Plan: A/B?');
    await expect(box(page)).toHaveValue('Plan AB');
    await expect(page.locator('.nge-docname').getByRole('alert')).toContainText(
        'cannot contain any of these',
    );
    await page.keyboard.press('ArrowLeft');
    await page.keyboard.type('*1');
    await expect(box(page), 'the caret stays where it was').toHaveValue('Plan A1B');
    await page.keyboard.press('Enter');
    await expect(name(page)).toHaveText('Plan A1B.docx');

    /* Nothing is no name. */
    await rename(page, ' ');
    await expect(name(page)).toHaveText('Plan A1B.docx');
});

test('its own file: a new name asks for a place, and the old file stays as it is', async ({
    page,
}) => {
    await useDisk(page, { 'Report.docx': docx('The report') });
    await boot(page);
    await openFromDisk(page, 'Report.docx');
    await expect(word(page)).toHaveText('Saved');
    await typeAtStart(page, 'New. ');

    /* Ctrl+S while the name is still being typed: that name counts. */
    await answerBoxes(page, 'Plan.docx');
    await name(page).click();
    await page.keyboard.type('Plan');
    await save(page);
    await expect(word(page)).toHaveText('Saved');
    await expect(name(page)).toHaveText('Plan.docx');
    await expect(page).toHaveTitle(`Plan.docx – ${APP}`);
    expect(await asked(page)).toEqual(['open', 'save Plan.docx']);
    expect(await textOnDisk(page, 'Plan.docx')).toBe('New. The report');
    expect(await textOnDisk(page, 'Report.docx')).toBe('The report');

    /* From now on it is that file. */
    await typeAtStart(page, 'More. ');
    await expect(word(page)).toHaveText('Not saved');
    await save(page);
    await expect(word(page)).toHaveText('Saved');
    expect(await written(page)).toEqual(['Plan.docx', 'Plan.docx']);
    expect(await asked(page)).toHaveLength(2);

    /* The user may take another name in the browser's box: that is its name. */
    await rename(page, 'Draft');
    await answerBoxes(page, 'Report.docx');
    await save(page);
    await expect(name(page)).toHaveText('Report.docx');
    await expect(word(page)).toHaveText('Saved');
});

test('its old name again: the same file, without a question', async ({ page }) => {
    await useDisk(page, { 'Report.docx': docx('The report') });
    await boot(page);
    await openFromDisk(page, 'Report.docx');
    await rename(page, 'Draft');
    await expect(word(page)).toHaveText('Not saved');
    await rename(page, 'Report');
    await expect(word(page)).toHaveText('Saved');
    await typeAtStart(page, 'x');
    await save(page);
    await expect(word(page)).toHaveText('Saved');
    expect(await asked(page)).toEqual(['open', 'change Report.docx?']);
});

test('renamed while the old file is being written: the new name stays', async ({ page }) => {
    await useDisk(page, { 'Report.docx': docx('The report') });
    await boot(page);
    await openFromDisk(page, 'Report.docx');
    await typeAtStart(page, 'x');
    await holdWrites(page);
    await save(page);
    await expect(page.locator('.nge-fm__save')).toHaveText('Saving “Report.docx”…');
    await rename(page, 'Plan');
    await releaseWrites(page);
    await expect(page.locator('.nge-fm__save')).toHaveText('Saved “Report.docx”.');
    await expect(name(page)).toHaveText('Plan.docx');
    await expect(word(page)).toHaveText('Not saved');
    await answerBoxes(page, 'Plan.docx');
    await save(page);
    await expect(word(page)).toHaveText('Saved');
    expect(await textOnDisk(page, 'Plan.docx')).toBe('xThe report');
});

test('another document takes the name away, after the question about the first', async ({
    page,
}) => {
    await boot(page);
    await openFile(page, file('Report.docx'));
    await rename(page, 'Plan');
    await page.locator('.nge-fm__trigger').click();
    await page.getByRole('menuitem', { name: /^New/ }).click();
    const question = page.getByRole('dialog', { name: 'Save your changes?' });
    await expect(question).toContainText('Plan.docx');
    await page.getByRole('button', { name: 'Don’t save' }).click();
    await expect(name(page)).toHaveText('Untitled document');
    await expect(word(page)).toHaveCount(0);
});

/** Leave without a save, once the log has the name; back in the next page. */
async function reload(page: Page, noted: string): Promise<void> {
    const told = async () => {
        const { documentName, clean } = await eventLog(page);
        return { documentName, clean };
    };
    await expect.poll(told).toEqual({ documentName: noted, clean: false });
    await page.reload();
    await page.waitForFunction(() => (window as any).__paintIdle === true);
}

/* Issue #1258 - only the page knew it, and the next one is another. */
test('a document that comes back has its name, of several the right one', async ({ page }) => {
    page.on('dialog', (d) => void d.accept());
    await boot(page);
    await openFile(page, file('Report.docx'));
    await typeAtStart(page, 'New. ');
    await reload(page, 'Report.docx');
    await expect(name(page), 'the next page has a document of its own').toHaveText(
        'Untitled document',
    );
    await openFile(page, file('old.docx', 'Minutes'));
    await rename(page, 'خطة العمل');
    await typeAtStart(page, 'x');
    await reload(page, 'خطة العمل.docx');

    const kept = page.locator('.nge-recovery-banner__choices');
    const names = kept.locator('.nge-kept-document__name');
    await expect(names).toHaveText(['خطة العمل.docx', 'Report.docx']);
    await expect(names.nth(0)).toHaveCSS('direction', 'rtl');
    await kept.nth(1).getByRole('button', { name: 'Recover' }).click();
    await expect(name(page)).toHaveText('Report.docx', { timeout: 30_000 });
    await expect(word(page)).toHaveText('Not saved');
    await expect(page).toHaveTitle(`*Report.docx – ${APP}`);
    await settle(page);
    expect(await documentText(page)).toBe('New. The report');
    const { name: as } = await downloaded(page, () => save(page));
    expect(as).toBe('Report.docx');
    await expect(word(page)).toHaveText('Saved');

    await kept.getByRole('button', { name: 'Recover' }).first().click();
    await expect(name(page)).toHaveText('خطة العمل.docx', { timeout: 30_000 });
    await expect(word(page)).toHaveText('Not saved');
});

test('a page loaded anew with its document shows the name again', async ({ page }) => {
    await boot(page);
    await openFile(page, file('Report.docx'));
    await typeAtStart(page, 'New. ');
    await page.evaluate(() => (window as any).__engineClient.prepareCarryOver());
    await page.reload();
    await expect(name(page)).toHaveText('Report.docx', { timeout: 30_000 });
    await expect(word(page)).toHaveText('Not saved');
    await expect(page).toHaveTitle(`*Report.docx – ${APP}`);
});

test('an Arabic name keeps its own direction, in the line, the box and the tab', async ({
    page,
}) => {
    const arabic = 'تقرير 2026.docx';
    await boot(page);
    await openFile(page, file(arabic));
    await expect(name(page)).toHaveText(arabic);
    expect(await name(page).locator('bdi').evaluate((el) => el.matches(':dir(rtl)'))).toBe(true);
    /* The page is left to right around it: isolated, "2026.docx" stays its. */
    await expect(page).toHaveTitle(`\u2068${arabic}\u2069 – ${APP}`);
    await name(page).click();
    await expect(box(page)).toHaveCSS('direction', 'rtl');
    await page.keyboard.type('Plan');
    await expect(box(page)).toHaveCSS('direction', 'ltr');
    await page.keyboard.press('ControlOrMeta+a');
    await page.keyboard.type('خطة العمل');
    await expect(box(page)).toHaveCSS('direction', 'rtl');
    await page.keyboard.press('Enter');
    const { name: as } = await downloaded(page, () => save(page));
    expect(as).toBe('خطة العمل.docx');
});

test('the words of the Arabic interface', async ({ page }) => {
    await page.addInitScript(() => localStorage.setItem('nge.language', 'ar'));
    await boot(page);
    const walk = new Walk(page);
    await expect(name(page)).toHaveText('مستند بلا عنوان');
    await typeAtStart(page, 'س');
    await expect(word(page)).toHaveText('غير محفوظ');
    await walk.look('not saved');
    await name(page).click();
    await page.keyboard.insertText('خطة/1');
    await expect(page.locator('.nge-docname').getByRole('alert')).toBeVisible();
    await walk.look('a letter no file name can have');
    await page.keyboard.press('Enter');
    await expect(name(page)).toHaveText('خطة1.docx');
    await walk.look('another name');
    expect(walk.found).toEqual([]);

    await openFile(page, file('Report.docx'));
    await expect(word(page)).toHaveText('محفوظ');
    await name(page).click();
    await expect(page.getByRole('textbox', { name: 'اسم المستند' })).toHaveValue('Report');
});

test('a long name loses its middle, and nothing beside it its place', async ({ page }) => {
    const long =
        'Annual report of the northern region for the board and its three committees, ' +
        'final version 2026.docx';
    const overlaps = () =>
        page.evaluate(() => {
            const all = [
                ...document.querySelectorAll('.nge-ribbon__tab, .nge-ribbon__strip .nge-btn'),
            ]
                .map((el) => ({ el, box: el.getBoundingClientRect() }))
                .filter(({ box }) => box.width > 0);
            const state = document.querySelector('.nge-docname__state');
            if (state) all.push({ el: state, box: state.getBoundingClientRect() });
            return all.flatMap((a, i) =>
                all
                    .slice(i + 1)
                    .filter(
                        (b) =>
                            a.box.left < b.box.right - 0.5 &&
                            b.box.left < a.box.right - 0.5 &&
                            a.box.top < b.box.bottom - 0.5 &&
                            b.box.top < a.box.bottom - 0.5,
                    )
                    .map((b) => `${a.el.textContent} on ${b.el.textContent}`),
            );
        });
    await page.setViewportSize({ width: 1280, height: 720 });
    await boot(page);
    await openFile(page, file(long));
    await expect(name(page)).toHaveText(/^Annual report.*….*2026\.docx$/);
    await expect(name(page)).toHaveAccessibleName(`Name of the document: ${long}`);
    await expect(name(page)).toHaveAttribute('title', new RegExp(`^\u2068${long}\u2069\n`));
    expect(await overlaps()).toEqual([]);
    const at1280 = (await name(page).textContent())!.length;

    /* A second word at the end of the line, and a narrower window. */
    await page.setViewportSize({ width: 1000, height: 720 });
    await expect
        .poll(async () => (await name(page).textContent())!.length)
        .toBeLessThan(at1280);
    expect(await overlaps()).toEqual([]);

    /* No room for one: the tabs and the buttons keep theirs. */
    await page.setViewportSize({ width: 700, height: 720 });
    await expect(name(page)).toHaveCount(0);
    expect(await overlaps()).toEqual([]);
    await openTab(page, 'View');
    await page.setViewportSize({ width: 1280, height: 720 });
    await expect.poll(async () => (await name(page).textContent())!.length).toBe(at1280);
});
