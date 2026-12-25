import { test, expect, type Page } from '@playwright/test';
import { goBehind } from './helpers/book-page';
import { book, clickPage, keys, note, para, start, type } from './helpers/combo-pages';
import { ribbonTool, settle } from './helpers/editor';
import { toldSelection, watchSelection } from './helpers/selection';

/* Issue #1354 - Ctrl+Z leads to where the step was made, whatever is open: the
 * header, the note or the text box closes for a step of the text, another note
 * opens for one of its own, and the view goes there. It used to keep what was
 * open and its caret: the text changed where nobody looked, and the next letters
 * went into the header. Measured in Word for the web and Google Docs on
 * 25 December 2026, with this journey; Ctrl+Y does the same (issue #1259).
 *
 * Real clicks and keys. The engine's rule and its native tests:
 * `Engine::restore_undo_caret`, `undo_place_tests.rs`. */

test.use({ viewport: { width: 1280, height: 900 } });

const said = (word: string, n: number): string =>
    `<w:r><w:t xml:space="preserve">Somebody said ${word}</w:t></w:r>${note(n)}<w:r><w:t xml:space="preserve"> once</w:t></w:r>`;

/** Three pages: a note on the first and on the last, one header. */
const DOCUMENT = book(
    [
        {
            body: [
                para('Report of the year'),
                para('تقرير السنة'),
                `<w:p>${said('island', 1)}</w:p>`,
                para('The second page', '<w:pageBreakBefore/>'),
                `<w:p><w:pPr><w:pageBreakBefore/></w:pPr>${said('harbour', 2)}</w:p>`,
                para('The end'),
            ].join(''),
            headers: { default: 'HEAD' },
        },
    ],
    { footnotes: ['note one', 'note two'] },
);

/** The caret behind `word`: a click there. */
async function behind(page: Page, word: string): Promise<void> {
    await goBehind(page, word);
    const box = (await page.locator('.editor-page .caret').boundingBox())!;
    await page.mouse.click(box.x + box.width / 2, box.y + box.height / 2);
    await settle(page);
}

const enterHeader = async (page: Page): Promise<void> => {
    await clickPage(page, 0, 300, 60, { double: true });
    await keys(page, 'End');
};

/** Into the note, by a double click on its mark behind `word`. */
async function enterNote(page: Page, word: string): Promise<void> {
    await goBehind(page, word);
    const box = (await page.locator('.editor-page .caret').boundingBox())!;
    await page.mouse.dblclick(box.x + 3, box.y + box.height / 3);
    await settle(page);
    await keys(page, 'End');
}

/** Insert > Text box at the caret, with `BOX` in it, open. */
async function addBox(page: Page): Promise<void> {
    await (await ribbonTool(page, 'Insert', 'Insert text box')).click();
    await settle(page);
    await type(page, 'BOX');
}

/** What is open: the header, a note by its number, a box; `''` for the text. */
async function open(page: Page): Promise<string> {
    const { editing_story: story } = await toldSelection(page);
    if (!story) return '';
    return story.area === 'Footnote' ? `Footnote ${story.rid}` : story.area;
}

/** The caret is on page `n` (from 0), and one sees it. */
async function caretInView(page: Page, n: number): Promise<void> {
    await expect(page.locator(`.editor-page[data-page-index="${n}"] .caret`)).toBeInViewport();
}

const mirror = (page: Page) => page.locator('.a11y-mirror');
const line = (page: Page, nth: number) => page.locator('.a11y-mirror > p').nth(nth);

for (const [part, enter] of [
    ['Header', enterHeader],
    ['Footnote 1', (page: Page) => enterNote(page, 'island')],
    ['Footnote 2', (page: Page) => enterNote(page, 'harbour')],
] as const) {
    for (const [nth, word, more] of [
        [0, 'Report', ' three'],
        [1, 'تقرير', ' جديد'],
    ] as const) {
        const reads = nth === 0 ? 'left to right' : 'right to left';
        test(`a step of the text, ${reads}, with ${part} open`, async ({ page }) => {
            await start(page, DOCUMENT);
            await watchSelection(page);
            const was = (await line(page, nth).textContent())!;
            await behind(page, word);
            await type(page, more);
            await expect(line(page, nth)).toHaveText(was.replace(word, word + more));
            await enter(page);
            expect(await open(page)).toBe(part);

            await keys(page, 'ControlOrMeta+z');
            expect(await open(page), 'it closes').toBe('');
            await expect(page.locator('.story-band')).toHaveCount(0);
            await expect(line(page, nth)).toHaveText(was);
            await caretInView(page, 0);
            await type(page, '#');
            await expect(line(page, nth)).toHaveText(was.replace(word, `${word}#`));
        });
    }
}

test('a step of the text with a text box open', async ({ page }) => {
    await start(page, DOCUMENT);
    await watchSelection(page);
    await behind(page, 'second');
    await addBox(page);
    await keys(page, 'Escape', 'Escape', 'Control+Home', 'End');
    await type(page, ' three');
    /* Into the box: a click on its first line. */
    const box = page.locator('.a11y-mirror [role="group"]');
    await expect(box).toHaveText('BOX');
    await goBehind(page, 'BOX');
    const at = (await page.locator('.editor-page .caret').boundingBox())!;
    await keys(page, 'Escape', 'Escape');
    await page.mouse.click(at.x + 1, at.y + at.height / 2);
    await settle(page);
    await toldSelection(page);
    await keys(page, 'End');
    expect(await open(page)).toBe('TextBox');

    await keys(page, 'ControlOrMeta+z');
    expect(await open(page)).toBe('');
    await expect(line(page, 0)).toHaveText('Report of the year');
    await caretInView(page, 0);
    await type(page, '#');
    await expect(line(page, 0)).toHaveText('Report of the year#');
    await expect(box).toHaveText('BOX');
});

/* Word's own journey, from the end of the document. */
test('three steps in three places, back and forth', async ({ page }) => {
    await start(page, DOCUMENT);
    await watchSelection(page);
    await behind(page, 'Report');
    await type(page, ' four');
    await enterHeader(page);
    await type(page, ' hh');
    await keys(page, 'Escape');
    await enterNote(page, 'harbour');
    await type(page, ' nn');
    await keys(page, 'Escape');
    await behind(page, 'The end');
    await toldSelection(page);

    const header = mirror(page).locator('[role="banner"]').first();
    const second = mirror(page).locator('[role="doc-footnote"]').nth(1);
    await expect(second).toContainText('note two nn');
    await keys(page, 'ControlOrMeta+z');
    expect(await open(page)).toBe('Footnote 2');
    await expect(second).not.toContainText('nn');
    await caretInView(page, 2);

    await expect(header).toHaveText('HEAD hh');
    await keys(page, 'ControlOrMeta+z');
    expect(await open(page)).toBe('Header');
    await expect(header).toHaveText('HEAD');
    await caretInView(page, 0);

    await keys(page, 'ControlOrMeta+z');
    expect(await open(page)).toBe('');
    await expect(line(page, 0)).toHaveText('Report of the year');
    await caretInView(page, 0);

    await keys(page, 'ControlOrMeta+y');
    expect(await open(page)).toBe('');
    await expect(line(page, 0)).toHaveText('Report four of the year');
    await keys(page, 'ControlOrMeta+y');
    expect(await open(page)).toBe('Header');
    await expect(header).toHaveText('HEAD hh');
    await keys(page, 'ControlOrMeta+y');
    expect(await open(page)).toBe('Footnote 2');
    await caretInView(page, 2);
    await type(page, '#');
    await expect(second).toContainText('note two nn#');
});

test('a step of another note opens that note, and Escape goes back to the text', async ({ page }) => {
    await start(page, DOCUMENT);
    await watchSelection(page);
    await enterNote(page, 'island');
    await type(page, ' aaa');
    await keys(page, 'Escape');
    await enterNote(page, 'harbour');
    expect(await open(page)).toBe('Footnote 2');

    await keys(page, 'ControlOrMeta+z');
    expect(await open(page)).toBe('Footnote 1');
    await caretInView(page, 0);
    await type(page, '#');
    const notes = mirror(page).locator('[role="doc-footnote"]');
    await expect(notes.nth(0)).toContainText('note one#');
    await expect(notes.nth(1)).toContainText('note two');
    await toldSelection(page);
    await keys(page, 'Escape');
    expect(await open(page)).toBe('');
});
