import { expect, test } from '@playwright/test';
import { readZipEntry } from './helpers/docx';
import { settle } from './helpers/editor';
import { saveFile } from './helpers/files';
import {
    difference,
    goBehind,
    headings,
    openBook,
    paragraphs,
    placedHeadings,
} from './helpers/book-page';

/* A book of 300 pages opens whole: its last page is there, its headings have
 * their numbers, and a save gives back what came in. In English and in Arabic. */

for (const lang of ['en', 'ar'] as const) {
    test(`the book opens whole and saves as it came (${lang})`, async ({ page }) => {
        const { facts, source } = await openBook(page, { lang });
        const counter = page.locator('.nge-page-counter');

        await page.keyboard.press('Control+End');
        await settle(page);
        await expect(counter).toHaveText(/^Page (\d+) of \1$/);
        const last = Number(/\d+$/.exec((await counter.textContent()) ?? '')?.[0]);
        expect(last).toBeGreaterThan(280);
        await expect(page.locator('.editor-page')).toHaveCount(last);

        const numbered = (await headings(page)).filter((h) => h.number !== '');
        expect(numbered.map((h) => `${h.number} ${h.text}`)).toEqual(
            facts.headings.map((h) => `${h.number} ${h.text}`),
        );
        /* One behind the other, from behind the front matter to the appendix. */
        const placed = (await placedHeadings(page, 2)).filter((h) => h.number !== '');
        const pages = placed.map((h) => h.page);
        expect(pages).toEqual([...pages].sort((a, b) => a - b));
        expect(pages[0]).toBeGreaterThan(5);
        expect(pages.at(-1)).toBeLessThan(last);

        /* Nobody has changed anything: the text is the file's, byte for byte. */
        const saved = readZipEntry(await saveFile(page), 'word/document.xml');
        expect(difference(paragraphs(saved), paragraphs(source))).toBeUndefined();
        expect(saved === source, 'word/document.xml is what it was').toBe(true);

        /* A word in the middle of it, in its own direction. */
        const place = facts.places[7]!;
        const typed = lang === 'ar' ? ' كلمة جديدة' : ' a new word';
        await goBehind(page, place);
        await page.keyboard.type(typed);
        await settle(page);
        const after = readZipEntry(await saveFile(page), 'word/document.xml');
        const expected = paragraphs(source).map((p) => p.replace(place, place + typed));
        expect(difference(paragraphs(after), expected)).toBeUndefined();
    });
}
