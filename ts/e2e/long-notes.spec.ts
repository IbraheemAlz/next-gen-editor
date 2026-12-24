import { test, expect, type Page } from '@playwright/test';
import { book, keys, lines, note, pages, para, start, type } from './helpers/combo-pages';

/* Issue #1079 - a footnote longer than a page has the pages between to itself:
 * the text goes on where the note ends. By keyboard, read off the pages of the
 * exported PDF. */

const WORDS = 2400;
const long = Array.from({ length: WORDS }, (_, i) => `w${i + 1}`).join(' ');
const body = para('first').replace('</w:p>', `${note(1)}</w:p>`) + lines('line', 5);

/** Per page: does it show text, does it show the note. */
const shown = async (page: Page): Promise<Array<[boolean, boolean]>> =>
    (await pages(page)).map((p) => [/first|line/.test(p), /w\d/.test(p)]);

test('the text goes on where a long note ends', async ({ page }) => {
    await start(page, book([{ body }], { footnotes: [long] }));
    const before = await pages(page);
    expect(before.length).toBeGreaterThan(3);
    expect(before[0]).toContain('first');
    const last = before.at(-1)!;
    for (const what of [`w${WORDS}`, 'line 1', 'line 5']) expect(last).toContain(what);
    const between = Array.from({ length: before.length - 2 }, () => [false, true]);
    expect(await shown(page)).toEqual([[true, true], ...between, [true, true]]);

    /* What is typed there stands there, and the caret with it. */
    await keys(page, 'Control+End');
    await type(page, ' more');
    await expect(
        page.locator(`.editor-page[data-page-index="${before.length - 1}"] .caret`),
    ).toHaveCount(1);
    expect((await pages(page)).at(-1)).toContain('line 5 more');

    /* Without the note the text is one page again, and Undo brings both back. */
    await keys(page, 'Control+Home', 'End', 'Shift+ArrowLeft', 'Delete');
    expect(await shown(page)).toEqual([[true, false]]);
    await keys(page, 'Control+z');
    expect(await shown(page)).toEqual([[true, true], ...between, [true, true]]);
});
