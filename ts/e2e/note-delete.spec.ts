import { expect, test, type Page } from '@playwright/test';
import { boot, ribbonTool, settle } from './helpers/editor';
import { newDocument, openFile, saveFile } from './helpers/files';
import { insertPng, RED } from './helpers/images';
import { decideAll, setTracking } from './helpers/review';
import { DOCX_MIME, openTableMenu, pickTableSize } from './helpers/tables';
import { zipEntries } from './zip-append';

/* Issue #1117 — who deletes the number of a note deletes the note, and what
 * stood in it does not travel in the file: neither its words nor its picture.
 * Real keys and buttons, and the file as File > Save hands it out. Every way a
 * number can go: `note_delete_tests.rs`. */

const SECRET = 'Confidential';

const notes = (page: Page) =>
    page.locator('.a11y-mirror').locator('[role="doc-footnote"], [role="doc-endnotes"] li');

/** A note behind the caret, and the caret behind its number. */
async function writeNote(page: Page, kind: string, text: string, picture = false): Promise<void> {
    await (await ribbonTool(page, 'References', `Insert ${kind}`)).click();
    const close = page.getByRole('button', { name: `Close ${kind} editing` });
    await expect(close).toBeVisible();
    await page.keyboard.type(text);
    if (picture) {
        await insertPng(page, RED);
        /* It is selected, and its tab opens with it. */
        await expect(page.getByRole('tab', { name: 'Picture', selected: true })).toBeVisible();
    }
    await settle(page);
    await (await ribbonTool(page, 'References', `Close ${kind} editing`)).click();
    await expect(close).toHaveCount(0);
    await settle(page);
}

/** The saved file, part by part, each as text; without the part that says when
 *  and how often it was saved (#1068), which every save writes anew. */
async function saved(page: Page): Promise<Record<string, string>> {
    const parts = zipEntries(await saveFile(page));
    parts.delete('docProps/core.xml');
    return Object.fromEntries(
        [...parts].map(([name, read]) => [name, Buffer.from(read()).toString('latin1')]),
    );
}

const saying = (parts: Record<string, string>, words: string): string[] =>
    Object.keys(parts)
        .filter((name) => parts[name]!.includes(words))
        .sort();

for (const kind of ['footnote', 'endnote']) {
    test(`a deleted ${kind} is not in the saved file, nor is its picture`, async ({ page }) => {
        test.setTimeout(90_000);
        await boot(page);
        await newDocument(page);
        await page.keyboard.type('one');
        await writeNote(page, kind, 'Kept');
        await page.keyboard.type(' two');
        await writeNote(page, kind, SECRET, true);
        await expect(notes(page)).toHaveCount(2);

        /* The same in the document made here and in the file opened again. */
        const file = { name: 'notes.docx', mimeType: DOCX_MIME, buffer: await saveFile(page) };
        for (const reopen of [false, true]) {
            if (reopen) await openFile(page, file);
            const before = await saved(page);
            expect(saying(before, SECRET)).toEqual([`word/${kind}s.xml`]);
            expect(Object.keys(before)).toContain('word/media/image1.png');
            expect(Object.keys(before)).toContain(`word/_rels/${kind}s.xml.rels`);

            await page.keyboard.press('Control+End');
            await page.keyboard.press('Backspace');
            await expect(notes(page)).toHaveCount(1);
            await settle(page);
            const after = await saved(page);
            expect(saying(after, SECRET)).toEqual([]);
            expect(saying(after, 'Kept')).toEqual([`word/${kind}s.xml`]);
            const gone = Object.keys(before).filter((name) => !(name in after));
            expect(gone.sort()).toEqual([
                `word/_rels/${kind}s.xml.rels`,
                'word/media/image1.png',
            ]);
            expect(after['[Content_Types].xml']).not.toContain('png');

            /* One step back, and it is all there again. */
            await page.keyboard.press('Control+z');
            await expect(notes(page)).toHaveCount(2);
            await settle(page);
            expect(await saved(page)).toEqual(before);
        }
    });
}

test('a note goes with the row it is referred to from, and with an accepted deletion', async ({
    page,
}) => {
    test.setTimeout(90_000);
    await boot(page);
    await newDocument(page);
    await page.keyboard.type('Kept text');
    await writeNote(page, 'footnote', 'Kept');
    await page.keyboard.press('Enter');
    await pickTableSize(page, 2, 2);
    await settle(page);
    await page.locator('textarea[data-nge-hidden-input]').focus();
    await page.keyboard.type('cell');
    await writeNote(page, 'footnote', SECRET);
    await expect(notes(page)).toHaveCount(2);

    await openTableMenu(page);
    await page.getByRole('menuitem', { name: 'Delete row' }).click();
    await expect(notes(page)).toHaveCount(1);
    expect(saying(await saved(page), SECRET)).toEqual([]);
    await page.locator('textarea[data-nge-hidden-input]').focus();
    await page.keyboard.press('Control+z');
    await expect(notes(page)).toHaveCount(2);
    expect(saying(await saved(page), SECRET)).toEqual(['word/footnotes.xml']);

    /* In review mode the number is only struck: the file keeps the note until
       somebody accepts. */
    await page.locator('textarea[data-nge-hidden-input]').focus();
    await setTracking(page, true);
    await page.keyboard.press('Backspace');
    await settle(page);
    expect(saying(await saved(page), SECRET)).toEqual(['word/footnotes.xml']);
    await decideAll(page, 'Accept');
    await expect(notes(page)).toHaveCount(1);
    const left = await saved(page);
    expect(saying(left, SECRET)).toEqual([]);
    expect(saying(left, 'Kept')).toEqual(['word/document.xml', 'word/footnotes.xml']);
});

/* Issue #1191 - the number in front of a note is no text: Backspace stops
 * behind it, as in Word. */
for (const [kind, number] of [
    ['footnote', '1'],
    ['endnote', 'i'],
]) {
    test(`Backspace stops at the number of a new ${kind}`, async ({ page }) => {
        await boot(page);
        await newDocument(page);
        await page.keyboard.type('text');
        await (await ribbonTool(page, 'References', `Insert ${kind}`)).click();
        await expect(page.getByRole('button', { name: `Close ${kind} editing` })).toBeVisible();
        await page.keyboard.type('ab');
        const note = notes(page).locator('p').first();
        await expect(note).toHaveText(`${number} ab`);
        for (let press = 0; press < 6; press++) await page.keyboard.press('Backspace');
        await expect(note).toHaveText(`${number}`);
        await page.keyboard.type('new');
        await expect(note).toHaveText(`${number}new`);
    });

    test(`a ${kind} written anew after Ctrl+A keeps its number`, async ({ page }) => {
        await boot(page);
        await newDocument(page);
        await page.keyboard.type('text');
        await (await ribbonTool(page, 'References', `Insert ${kind}`)).click();
        await expect(page.getByRole('button', { name: `Close ${kind} editing` })).toBeVisible();
        await page.keyboard.type('ab');
        const note = notes(page).locator('p').first();
        await expect(note).toHaveText(`${number} ab`);
        await page.keyboard.press('Control+a');
        await page.keyboard.type('new');
        await expect(note).toHaveText(`${number} new`);
        /* As large as the text was, and not raised like the number. */
        const part = (await saved(page))[`word/${kind}s.xml`]!;
        const run = /<w:r>(?:(?!<w:r>).)*new<\/w:t><\/w:r>/s.exec(part)?.[0];
        expect(run).toBeDefined();
        expect(run).not.toMatch(/vertAlign|rStyle/);
        await page.keyboard.press('Control+a');
        await page.keyboard.press('Delete');
        await expect(note).toHaveText(`${number}`);
        await page.keyboard.press('Control+z');
        await expect(note).toHaveText(`${number} new`);
    });
}
