import { test, expect, type Page } from '@playwright/test';
import { boot, documentText } from './helpers/editor';
import { buildDoc, docSprm } from './helpers/doc';
import { openFile, saveFile } from './helpers/files';
import { expectNoMessage } from './helpers/messages';
import { decide, decideAll, partXml, reviewRows } from './helpers/review';

/* Issue #1081 - a Word 97-2003 document (`.doc`) somebody reviewed opens with
 * its tracked changes: the review pane names who made each one, deleted text
 * is marked and goes when the change is accepted. It used to come in as
 * ordinary text. The file is built in memory (`helpers/doc.ts`) and opened
 * through File -> Open. */

const gone = docSprm.deleted(1, new Date(2003, 11, 3, 6, 18));
const added = docSprm.inserted(2, new Date(2003, 11, 4, 6, 18));

const REVIEWED = buildDoc(
    [
        { runs: [{ text: 'The price is ' }, { text: 'not ', chpx: gone }, { text: 'fixed.' }] },
        { runs: [{ text: 'It holds' }, { text: ' until June', chpx: added }, { text: '.' }] },
        { runs: [{ text: 'A new paragraph.', chpx: added }], markChpx: added },
        { runs: [{ text: 'The end.' }] },
    ],
    undefined,
    ['Unknown', 'Reviewer One', 'مراجع'],
);

async function openReviewed(page: Page): Promise<void> {
    await boot(page);
    await openFile(page, {
        name: 'reviewed.doc',
        mimeType: 'application/msword',
        buffer: Buffer.from(REVIEWED),
    });
    await expect(page.locator('.a11y-mirror > p')).toHaveCount(4, { timeout: 15_000 });
    await expectNoMessage(page.locator('.nge-fm__error'));
}

test('the changes of a .doc are listed with their authors and decided one by one', async ({
    page,
}) => {
    test.setTimeout(60_000);
    await openReviewed(page);
    const deleted = reviewRows(page).filter({ hasText: 'Reviewer One' });
    await expect(deleted).toHaveCount(1);
    await expect(reviewRows(page).filter({ hasText: 'مراجع' }).first()).toBeVisible();
    /* Nothing was left out, so nothing is warned of. */
    await expect(page.locator('.nge-open-warnings')).toHaveCount(0);

    await decide(deleted, 'Accept');
    await expect(deleted).toHaveCount(0);
    await expect(page.locator('.a11y-mirror > p').first()).toHaveText('The price is fixed.');
    await page.keyboard.press('Control+z');
    await expect(deleted).toHaveCount(1);
});

for (const [what, text] of [
    ['Accept', 'The price is fixed.\nIt holds until June.\nA new paragraph.\nThe end.'],
    ['Reject', 'The price is not fixed.\nIt holds.\nThe end.'],
] as const) {
    test(`${what} all of a reviewed .doc leaves one side's text`, async ({ page }) => {
        test.setTimeout(60_000);
        await openReviewed(page);
        await decideAll(page, what);
        expect((await documentText(page)).trimEnd()).toBe(text);
    });
}

test('the .docx saved from a reviewed .doc holds its changes', async ({ page }) => {
    test.setTimeout(60_000);
    await openReviewed(page);
    const xml = partXml(await saveFile(page), 'word/document.xml');
    expect(xml).toMatch(/<w:del [^>]*w:author="Reviewer One" w:date="2003-12-03T06:18:00Z"/);
    expect(xml).toMatch(/<w:delText[^>]*>not <\/w:delText>/);
    expect(xml).toMatch(/<w:ins [^>]*w:author="مراجع" w:date="2003-12-04T06:18:00Z"/);
});
