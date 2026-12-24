import { expect, test } from '@playwright/test';
import { readZipEntry } from './helpers/docx';
import { settle } from './helpers/editor';
import { saveFile } from './helpers/files';
import { goBehind, openBook, paragraphs, placedHeadings } from './helpers/book-page';

/* The pages of a book of 300: the contents name the right ones, and a change of
 * all of them can be taken back. */

test('the contents name the page each of 252 headings stands on', async ({ page }) => {
    const { facts } = await openBook(page);
    /* What stands in the file is "1" everywhere, and a page more in chapter 2
       moves the pages of ten chapters. */
    await goBehind(page, facts.places[1]!);
    await page.keyboard.press('Control+Enter');
    await page.keyboard.press('Control+a');
    await page.keyboard.press('F9');
    await settle(page);

    const headings = (await placedHeadings(page)).filter((h) => h.number !== '');
    expect(headings).toHaveLength(facts.headings.length);
    const front = headings[0]!.page - 1;
    const xml = readZipEntry(await saveFile(page), 'word/document.xml');
    const contents = paragraphs(xml)
        .slice(0, 2 * headings.length)
        .map((line) => /^(.*)\t(\d+)$/.exec(line.trim()))
        .flatMap((row) => (row ? [`${row[1]!.replace(/\s+/g, ' ')} ... ${row[2]}`] : []));
    expect(contents.slice(0, headings.length)).toEqual(
        headings.map((h) => `${h.number} ${h.text} ... ${h.page - front}`),
    );
});

test('wider margins and a chapter in landscape, taken back, leave every page as it was', async ({
    page,
}) => {
    const { facts } = await openBook(page);
    /* Chapters and sections: where they stand says where the pages end. */
    const places = () => placedHeadings(page, 2);
    const before = await places();
    await goBehind(page, facts.places[7]!);
    const setup = (change: object) =>
        page.evaluate(async (change) => {
            const reply = await (window as any).__dispatch({ type: 'SET_PAGE_SETUP', ...change });
            if (reply.type === 'ERROR') throw new Error(reply.message);
        }, change);

    await setup({ apply_to: 'WholeDocument', margins: { left_pt: 108, right_pt: 108 } });
    const wide = await places();
    expect(wide.map((h) => h.text)).toEqual(before.map((h) => h.text));
    /* Less room on each page: the last chapter begins later. */
    expect(wide.at(-1)!.page).toBeGreaterThan(before.at(-1)!.page + 10);
    await goBehind(page, facts.places[7]!);
    await setup({ apply_to: 'Selection', orientation: 'Landscape' });
    const across = await places();
    expect(across.at(-1)!.page).toBeGreaterThan(wide.at(-1)!.page + 10);

    await page.evaluate(() =>
        (document.querySelector('textarea[data-nge-hidden-input]') as HTMLElement).focus(),
    );
    await page.keyboard.press('Control+z');
    await page.keyboard.press('Control+z');
    await settle(page);
    expect(await places()).toEqual(before);
});
