import { test, expect, type Page } from '@playwright/test';
import { copied, editorPage, pasteKeys } from './helpers/clipboard';
import { settle } from './helpers/editor';
import { savedMarkers, shownMarkers } from './helpers/lists';

/* Issue #1244 — an item cut from one list and pasted between two items of
 * another list of the document counts there. It used to keep its own list
 * (and level), so "a two" stood between "1. b one" and "2. b two" as "3.".
 *
 * Every step is a real key. The numbers are the ones Word shows for the file
 * that is saved, and the ones the accessibility mirror shows. */

const LINES = ['A', 'a one', 'a two', 'a three', 'B', 'b one', 'b two', 'End'];

/** The caret in front of line `line`. */
async function goTo(page: Page, line: number): Promise<void> {
    await page.keyboard.press('Control+Home');
    for (let i = 0; i < line; i++) await page.keyboard.press('ArrowDown');
    await page.keyboard.press('Home');
}

async function twoLists(page: Page, second: string): Promise<void> {
    for (const [i, line] of LINES.entries()) {
        if (i > 0) await page.keyboard.press('Enter');
        await page.keyboard.type(line);
    }
    for (const [from, count, key] of [
        [1, 3, 'Control+/'],
        [5, 2, second],
    ] as const) {
        await goTo(page, from);
        for (let i = 1; i < count; i++) await page.keyboard.press('Shift+ArrowDown');
        await page.keyboard.press('Shift+End');
        await page.keyboard.press(key);
    }
    await settle(page);
}

/** `1. a one, 2. a two`: the numbers of the saved file, which the page shows
 *  too. */
async function items(page: Page): Promise<string> {
    const said = (lines: Awaited<ReturnType<typeof savedMarkers>>): string =>
        lines.flatMap((l) => (l.marker === null ? [] : [`${l.marker} ${l.text}`])).join(', ');
    const saved = said(await savedMarkers(page));
    await expect.poll(async () => said(await shownMarkers(page))).toBe(saved);
    return saved;
}

for (const [kind, key, mark] of [
    ['numbered', 'Control+/', ''],
    ['bulleted', 'Control+.', '\u2022'],
] as const) {
    test(`an item cut and pasted into a ${kind} list counts there`, async ({ context }) => {
        const page = await editorPage(context);
        await twoLists(page, key);
        await goTo(page, 2);
        await page.keyboard.press('Shift+ArrowDown');
        await copied(page, () => page.keyboard.press('Control+x'));
        await goTo(page, 5);
        await pasteKeys(page);
        const n = (i: number): string => mark || `${i}.`;
        expect(await items(page)).toBe(
            `1. a one, 2. a three, ${n(1)} b one, ${n(2)} a two, ${n(3)} b two`,
        );
    });
}

test('the text of an item goes into an empty item of the other list', async ({ context }) => {
    const page = await editorPage(context);
    await twoLists(page, 'Control+/');
    await goTo(page, 2);
    await page.keyboard.press('Shift+End');
    await copied(page, () => page.keyboard.press('Control+c'));
    await goTo(page, 5);
    await page.keyboard.press('End');
    await page.keyboard.press('Enter');
    await pasteKeys(page);
    expect(await items(page)).toBe('1. a one, 2. a two, 3. a three, 1. b one, 2. a two, 3. b two');
});
