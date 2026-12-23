import { test, expect, type Page } from '@playwright/test';
import { boot } from './helpers/editor';
import { RED, clickRect, dispatch, insertPng, textWithPictures, waitForImages } from './helpers/images';
import {
    decide,
    decideAll,
    openThroughFileMenu,
    partXml,
    reviewRows,
    saveThroughFileMenu,
    setTracking,
} from './helpers/review';

/* Issue #804 — a picture inserted with Track Changes on was a plain change:
 * no row in the review pane, nothing to reject, no `<w:ins>` in the file.
 * Deleting one with a key marks it deleted and keeps it.
 *
 * Real UI: the toolbar's Insert image file input, a click on the picture,
 * the Delete key, the review toggle, the pane's buttons, File -> Save /
 * Open. `__dispatch` only seeds the text and lists the pictures. */

test.use({ viewport: { width: 1280, height: 1400 } });

const PIC = '\u{FFFC}';

/** `one two`, the caret between the words. */
async function seed(page: Page): Promise<void> {
    const at = { path: { steps: [{ kind: 'BLOCK', idx: 0 }] }, offset: 4 };
    await dispatch(page, { type: 'SELECT_ALL' });
    await dispatch(page, { type: 'INSERT_TEXT', at: undefined, text: 'one two' });
    await dispatch(page, { type: 'SET_SELECTION', range: { start: at, end: at }, caret: at });
}

const input = (page: Page) => page.locator('textarea[data-nge-hidden-input]');

test('an inserted picture is listed, rejected, accepted and saved as an insertion (#804)', async ({
    page,
}) => {
    test.setTimeout(90_000);
    await boot(page);
    await seed(page);
    await setTracking(page, true);
    await insertPng(page, RED);
    await waitForImages(page, 1);
    const rows = reviewRows(page);
    await expect(rows).toHaveCount(1);
    await expect(rows.first()).toContainText('Inserted');

    /* Reject takes the picture and leaves the text as it was. */
    await decide(rows.first(), 'Reject');
    await waitForImages(page, 0);
    await expect(rows).toHaveCount(0);
    expect(await textWithPictures(page)).toBe('one two');
    await input(page).focus();
    await page.keyboard.press('Control+z');
    await waitForImages(page, 1);
    await expect(rows).toHaveCount(1);

    /* The file carries the drawing's run inside `<w:ins>`. */
    const saved = await saveThroughFileMenu(page);
    expect(partXml(saved, 'word/document.xml')).toMatch(
        /<w:ins [^>]*><w:r>(?:(?!<\/w:ins>).)*<w:drawing>(?:(?!<\/w:ins>).)*<\/w:drawing><\/w:r><\/w:ins>/s,
    );
    await openThroughFileMenu(page, saved);
    await waitForImages(page, 1);
    await expect(rows).toHaveCount(1);

    /* Accept keeps it. */
    await decide(rows.first(), 'Accept');
    await expect(rows).toHaveCount(0);
    await waitForImages(page, 1);
    expect(await textWithPictures(page)).toBe(`one ${PIC}two`);
});

test('Delete on a selected picture marks it deleted and keeps it (#804)', async ({ page }) => {
    await boot(page);
    await seed(page);
    await insertPng(page, RED);
    const [img] = await waitForImages(page, 1);
    await setTracking(page, true);
    await clickRect(page, img!.rect);
    await expect(page.locator('.image-handles')).toHaveCount(1);
    await page.keyboard.press('Delete');

    const rows = reviewRows(page);
    await expect(rows).toHaveCount(1);
    await expect(rows.first()).toContainText('Deleted');
    await waitForImages(page, 1);
    expect(await textWithPictures(page)).toBe(`one ${PIC}two`);

    await decide(rows.first(), 'Reject');
    await expect(rows).toHaveCount(0);
    await waitForImages(page, 1);

    await clickRect(page, img!.rect);
    await page.keyboard.press('Backspace');
    await expect(rows).toHaveCount(1);
    await waitForImages(page, 1);
    await decideAll(page, 'Accept');
    await waitForImages(page, 0);
    expect(await textWithPictures(page)).toBe('one two');
});
