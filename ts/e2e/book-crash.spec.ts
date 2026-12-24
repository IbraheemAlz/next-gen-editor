import { expect, test } from '@playwright/test';
import { readZipEntry } from './helpers/docx';
import { settle } from './helpers/editor';
import { crash } from './helpers/event-log';
import { saveFile } from './helpers/files';
import {
    difference,
    goBehind,
    LONG,
    openBook,
    paragraphs,
} from './helpers/book-page';

/* The engine dies while somebody writes in the middle of a book of 300 pages. */

test('a crash in the middle of the book costs no word, and one goes on where one was', async ({
    page,
}) => {
    const { facts, source } = await openBook(page);
    const place = facts.places[7]!;
    await goBehind(page, place);
    await page.keyboard.type(' before the crash');
    await settle(page);
    const recovery = await crash(page, LONG.timeout);
    expect(recovery.packageLost ?? false).toBe(false);
    await settle(page);
    await page.keyboard.type(' and after it');
    await settle(page);

    const xml = readZipEntry(await saveFile(page), 'word/document.xml');
    const expected = paragraphs(source).map((line) =>
        line.replace(place, `${place} before the crash and after it`),
    );
    expect(difference(paragraphs(xml), expected)).toBeUndefined();
    const caret = (await page.locator('.caret').first().boundingBox())!;
    const view = (await page.locator('.editor-viewport').boundingBox())!;
    expect(caret.y).toBeGreaterThanOrEqual(view.y);
    expect(caret.y + caret.height).toBeLessThanOrEqual(view.y + view.height);
});
