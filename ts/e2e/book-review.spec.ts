import { expect, test } from '@playwright/test';
import { readZipEntry } from './helpers/docx';
import { settle } from './helpers/editor';
import { saveFile } from './helpers/files';
import { decideAll } from './helpers/review';
import { difference, openBook, paragraphs } from './helpers/book-page';

/* A book that came back from its reader: 400 tracked changes (one more or less:
 * not every paragraph has room for one) and 60 comments. */

test('Accept All and Reject All in a whole book leave the text that was meant', async ({ page }) => {
    const { facts, source } = await openBook(page, { review: true });
    expect(facts.changes).toBeGreaterThan(390);
    const accepted = paragraphs(source);
    const rejected = paragraphs(
        source
            .replace(/<w:ins [\s\S]*?<\/w:ins>/g, '')
            .replace(/<w:delText(?=[ >])/g, '<w:t')
            .replaceAll('</w:delText>', '</w:t>'),
    );
    expect(difference(accepted, rejected)).toBeDefined();

    for (const [what, expected] of [
        ['Accept', accepted],
        ['Reject', rejected],
    ] as const) {
        await decideAll(page, what);
        const xml = readZipEntry(await saveFile(page), 'word/document.xml');
        expect(difference(paragraphs(xml), expected), what).toBeUndefined();
        expect(xml.match(/<w:(ins|del|rPrChange) /g), what).toBeNull();
        /* The comments are not changes: every one stays. */
        expect(xml.match(/<w:commentReference /g), what).toHaveLength(facts.comments);
        await page.keyboard.press('Control+z');
        await settle(page);
    }
    const back = readZipEntry(await saveFile(page), 'word/document.xml');
    expect(back.match(/<w:(ins|del|rPrChange) /g)).toHaveLength(facts.changes);
    expect(difference(paragraphs(back), accepted)).toBeUndefined();
});
