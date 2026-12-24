import { expect, test, type Page } from '@playwright/test';
import { readFileSync } from 'node:fs';
import { fileURLToPath } from 'node:url';
import { boot, documentText, openTab, setClock, settle } from './helpers/editor';
import { INSERTS } from './helpers/inserts';
import { outline, savedXml } from './helpers/outline';
import { decideAll, setTracking } from './helpers/review';
import { block, caretRectAt, client, openDocx } from './helpers/tables';

/* Issue #1046 - what the ribbon puts in takes the place of what is selected,
 * as typing does, and over the prompt of a content control it is the content
 * of the control. The words are selected with a real double click, the control
 * with a real click into its prompt. */

/** Wide enough for every tool of the Insert tab: they are clicked where they are. */
test.use({ viewport: { width: 2100, height: 1200 } });

/** What replaces the selection; what goes behind it or beside it (a note's
 *  number, a text box) is not among them. */
const REPLACING = ['a page number', 'a horizontal line', 'a symbol', 'an equation', 'a chart'];

const insert = (name: string) => {
    const row = INSERTS.find(([what]) => what === name);
    if (row === undefined) throw new Error(`no insert ${name}`);
    return row;
};

/** Where a letter of the first line is, with the caret put to its end again. */
async function spot(page: Page, line: number, at: number): Promise<{ x: number; y: number }> {
    const r = await caretRectAt(page, block(line), at);
    return client(page, r.x + 3, r.y + r.h / 2);
}

async function type(page: Page, text: string): Promise<void> {
    await boot(page);
    await page.locator('textarea[data-nge-hidden-input]').focus();
    await page.keyboard.press('ControlOrMeta+a');
    await page.keyboard.type(text);
    await settle(page);
}

test.describe('over a double-clicked word', () => {
    for (const name of REPLACING) {
        test(`${name} takes its place, and Undo brings it back`, async ({ page }) => {
            await type(page, 'one two three');
            const word = await spot(page, 0, 5);
            const [, tab, clicks, after] = insert(name);
            await openTab(page, tab);
            await page.mouse.dblclick(word.x, word.y);
            await settle(page);
            for (const click of clicks) await page.locator(click).first().click();
            await settle(page);
            /* The space behind the word stays, as when one types over it. */
            await expect
                .poll(async () => outline(await savedXml(page)))
                .toEqual(after('one ', ' three'));
            /* The box with the symbols stays open for the next one. */
            const symbols = page.locator('.nge-symbols__box');
            if (await symbols.isVisible()) await page.keyboard.press('Escape');
            await expect(symbols).toHaveCount(0);
            await page.keyboard.press('ControlOrMeta+z');
            await settle(page);
            expect(outline(await savedXml(page))).toEqual(['one two three']);
        });
    }
});

test('a date over an Arabic word, recorded, accepted and taken back', async ({ page }) => {
    await setClock(page, [2026, 12, 25]);
    await type(page, 'الموعد غدا صباحا');
    const word = await spot(page, 0, 'الموعد غ'.length);
    await setTracking(page, true);
    await openTab(page, 'Insert');
    await page.mouse.dblclick(word.x, word.y);
    await settle(page);
    await page.locator('button[title^="Insert a dynamic field"]').click();
    await page.getByRole('menuitem', { name: 'Date, Gregorian', exact: true }).click();
    await settle(page);
    const recorded = await savedXml(page);
    expect(recorded).toMatch(/<w:ins [\s\S]*DATE[\s\S]*<\/w:ins>/);
    expect(recorded).toMatch(/<w:del [\s\S]*غدا[\s\S]*<\/w:del>/);
    await decideAll(page, 'Reject');
    expect(outline(await savedXml(page))).toEqual(['الموعد غدا صباحا']);
    await page.locator('textarea[data-nge-hidden-input]').focus();
    await page.keyboard.press('ControlOrMeta+z');
    await decideAll(page, 'Accept');
    expect(outline(await savedXml(page))).toEqual(['الموعد [field]25 ديسمبر 2026 صباحا']);
});

const CONTROLS = readFileSync(
    fileURLToPath(
        new URL('../../crates/format-docx/tests/fixtures/content_controls.docx', import.meta.url),
    ),
);
/** The line `Name: [Enter your full name] (required)`. */
const NAME = 7;

test('the date over the prompt of a control is what the control holds', async ({ page }) => {
    await setClock(page, [2026, 12, 25]);
    await boot(page);
    await openDocx(page, 'controls.docx', CONTROLS);
    await expect.poll(() => documentText(page), { timeout: 15_000 }).toContain('Every kind');
    const line = page.locator('.a11y-mirror p').nth(NAME);
    await expect(line).toHaveText('Name: Enter your full name (required)');
    await openTab(page, 'Insert');
    /* A place in a prompt is told as its end: the click goes from the label
     * into it. */
    const label = await spot(page, NAME, 'Name:'.length);
    await page.mouse.click(label.x + 40, label.y);
    await settle(page);
    await expect(page.locator('.nge-content-control__title')).toHaveText('Name');
    await page.locator('button[title^="Insert a dynamic field"]').click();
    await page.getByRole('menuitem', { name: 'Date', exact: true }).click();
    await settle(page);
    await expect(line).toHaveText('Name: 12/25/2026 (required)');
    const saved = await savedXml(page);
    const control = saved.match(/<w:sdt><w:sdtPr><w:alias w:val="Name"\/>[\s\S]*?<\/w:sdt>/)?.[0];
    expect(control).toContain('DATE');
    expect(control).toContain('12/25/2026');
    expect(control).not.toContain('showingPlcHdr');
    expect(control).not.toContain('PlaceholderText');
    /* The caret is behind the date, in the control still. */
    await page.keyboard.type('!');
    await settle(page);
    await expect(line).toHaveText('Name: 12/25/2026! (required)');
    for (let i = 0; i < 2; i += 1) await page.keyboard.press('ControlOrMeta+z');
    await expect(line).toHaveText('Name: Enter your full name (required)');
});
