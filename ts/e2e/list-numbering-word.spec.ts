import { test, expect, type Page } from '@playwright/test';
import { readFileSync } from 'node:fs';
import { fileURLToPath } from 'node:url';
import { boot, ribbonTool, settle } from './helpers/editor';
import { readZipEntry } from './helpers/docx';
import { packageMarkers, type ListLine } from './helpers/lists';

/* Issues #803 / #765 / #746 — the numbers the editor shows are the numbers
 * Word shows for the saved file.
 *
 * Word keeps ONE counter per abstract definition; a `<w:num>` over it starts
 * again only through its own `<w:startOverride>`, once. The editor counted
 * per num: two lists it made over one definition were 1 2 3 and 1 2 3 on
 * screen, and 1 2 3 and 4 5 6 in Word. And a list switched on in an opened
 * document wrote `numbering.xml` anew, without what the editor does not
 * model (`w:lvlJc`, `w:suff`, the marker's bold, colour and size, …).
 *
 * The editor's side is read off the accessibility tree (what a list shows);
 * Word's side is `packageMarkers`, which counts the downloaded package on
 * its own. Everything goes through the real UI: keys, the toolbar, the File
 * menu's file input and its Save. */

const DOCX = 'application/vnd.openxmlformats-officedocument.wordprocessingml.document';
const INPUT = 'textarea[data-nge-hidden-input]';

const fixture = (name: string): Uint8Array =>
    new Uint8Array(
        readFileSync(fileURLToPath(new URL(`../../crates/format-docx/tests/fixtures/${name}`, import.meta.url))),
    );

async function open(page: Page, bytes: Uint8Array, last: string): Promise<void> {
    await page.locator('.nge-fm input[type="file"]').setInputFiles({
        name: 'lists.docx',
        mimeType: DOCX,
        buffer: Buffer.from(bytes),
    });
    await expect(page.locator('.a11y-mirror')).toContainText(last, { timeout: 15_000 });
    await page.locator(INPUT).focus();
}

/** File → Save, the downloaded package's bytes. */
async function save(page: Page): Promise<Uint8Array> {
    await settle(page);
    const download = page.waitForEvent('download', { timeout: 20_000 });
    await page.locator('.nge-fm__trigger').click();
    await page.locator('.nge-fm__item[data-nge-command="SAVE_DOCUMENT"]').first().click();
    const bytes = new Uint8Array(readFileSync(await (await download).path()));
    await page.locator(INPUT).focus();
    return bytes;
}

/** Click a toolbar button, then give the keyboard back to the editor. */
async function toolbar(page: Page, name: string): Promise<void> {
    await settle(page);
    await (await ribbonTool(page, 'Home', name)).click();
    await settle(page);
    await page.locator(INPUT).focus();
}

/** What the editor shows: every paragraph's text and list marker. */
async function shown(page: Page): Promise<ListLine[]> {
    return page.evaluate(() =>
        [...document.querySelectorAll('.a11y-mirror p')].map((p) => ({
            text: p.textContent ?? '',
            marker:
                p.parentElement?.getAttribute('role') === 'listitem'
                    ? (p.parentElement.querySelector(':scope > .a11y-marker')?.textContent ?? '?').trim()
                    : null,
        })),
    );
}

const markers = (lines: ListLine[]): Array<string | null> => lines.map((l) => l.marker);

/** The editor shows `want`, and so does Word for the file it saves. */
async function expectMarkers(page: Page, want: Array<string | null>): Promise<Uint8Array> {
    await expect.poll(async () => markers(await shown(page))).toEqual(want);
    const saved = await save(page);
    expect(markers(packageMarkers(saved)), readZipEntry(saved, 'word/numbering.xml')).toEqual(want);
    return saved;
}

test('two numbered lists typed in a new document are 1 2 3 and 1 2 3 in Word', async ({ page }) => {
    test.setTimeout(90_000);
    await boot(page);
    await page.locator(INPUT).focus();
    await page.keyboard.press('Control+A');
    await page.keyboard.press('Delete');
    const list = async (...items: string[]): Promise<void> => {
        await toolbar(page, 'Numbered list');
        for (const [i, item] of items.entries()) {
            if (i > 0) await page.keyboard.press('Enter');
            await page.keyboard.type(item);
        }
    };
    await list('one', 'two', 'three');
    /* Enter in an empty item leaves the list. */
    await page.keyboard.press('Enter');
    await page.keyboard.press('Enter');
    await page.keyboard.type('plain');
    await page.keyboard.press('Enter');
    await list('four', 'five', 'six');

    const both = ['1.', '2.', '3.', null, '1.', '2.', '3.'];
    const saved = await expectMarkers(page, both);
    expect(packageMarkers(saved).map((l) => l.text)).toEqual(['one', 'two', 'three', 'plain', 'four', 'five', 'six']);

    /* A third list, a bulleted one switched to numbers and back off: what
       nothing uses is not in the file (#746). */
    await page.keyboard.press('Enter');
    await page.keyboard.press('Enter');
    await page.keyboard.type('last');
    await toolbar(page, 'Bulleted list');
    await toolbar(page, 'Numbered list');
    await toolbar(page, 'Remove list');
    const again = await expectMarkers(page, [...both, null]);
    expect(readZipEntry(again, 'word/numbering.xml')).toBe(readZipEntry(saved, 'word/numbering.xml'));

    /* The saved file opens with the same numbers. */
    await open(page, again, 'last');
    await expect.poll(async () => markers(await shown(page))).toEqual([...both, null]);
});

test('nums over one definition show what Word draws, and an edit keeps its count', async ({ page }) => {
    test.setTimeout(90_000);
    const bytes = fixture('shared_abstract_numbering.docx');
    /* Read off Word's own rendering of these definitions: num 1 twice, num 2
       (no override) goes on, num 3 starts at 1, num 1 comes back, num 3 comes
       back, num 4 starts at 7, num 2 goes on; a legal level under a roman
       one with a level that never restarts; letters past z. */
    const nums = ['1.', '2.', '3.', '4.', '1.', '2.', '3.', '4.', '7.', '8.'];
    const rest = [
        ...['I.', '1.1', '(1)', '(2)', '1.2', '(3)', 'II.', '2.1', '(4)'],
        ...['y.', 'z.', 'aa.', 'bb.', 'cc.', null],
    ];
    expect(markers(packageMarkers(bytes))).toEqual([...nums, ...rest]);

    await boot(page);
    await open(page, bytes, 'Plain end');
    const saved = await expectMarkers(page, [...nums, ...rest]);
    expect(readZipEntry(saved, 'word/document.xml')).toBe(readZipEntry(bytes, 'word/document.xml'));

    /* One more item of num 1 at the top. */
    await page.keyboard.press('Control+Home');
    await page.keyboard.press('Enter');
    const moved = ['1.', '2.', '3.', '4.', '5.', '1.', '2.', '3.', '4.', '7.', '8.'];
    const edited = await expectMarkers(page, [...moved, ...rest]);
    expect(readZipEntry(edited, 'word/numbering.xml')).toBe(readZipEntry(bytes, 'word/numbering.xml'));
});

for (const [name, afterNums] of [
    ['rich_numbering.docx', '<w:numIdMacAtCleanup'],
    ['web_numbering.docx', '</w:numbering>'],
] as const) {
    test(`a list switched on in ${name} is added to its numbering part`, async ({ page }) => {
        test.setTimeout(90_000);
        await boot(page);
        const bytes = fixture(name);
        const source = readZipEntry(bytes, 'word/numbering.xml');
        await open(page, bytes, 'Plain end');
        await page.keyboard.press('Control+End');
        await toolbar(page, 'Numbered list');
        await expect.poll(async () => (await shown(page)).at(-1)).toEqual({ text: 'Plain end', marker: '1.' });
        const part = readZipEntry(await save(page), 'word/numbering.xml');

        /* One definition and one num more; every byte of the source stays. */
        const at = [source.indexOf('<w:num '), source.indexOf(afterNums)] as const;
        const [head, middle, tail] = [source.slice(0, at[0]), source.slice(at[0], at[1]), source.slice(at[1])];
        expect(part.startsWith(head), part).toBe(true);
        expect(part.endsWith(tail), part).toBe(true);
        const added = part.slice(head.length, part.length - tail.length).split(middle);
        expect(added, part).toHaveLength(2);
        expect(added[0]).toMatch(/^<w:abstractNum [\s\S]*<\/w:abstractNum>$/);
        expect(added[1]).toMatch(/^<w:num [\s\S]*<\/w:num>$/);

        await toolbar(page, 'Remove list');
        await expect.poll(async () => (await shown(page)).at(-1)).toEqual({ text: 'Plain end', marker: null });
        expect(readZipEntry(await save(page), 'word/numbering.xml')).toBe(source);
    });
}
