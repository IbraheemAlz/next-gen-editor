import { test, expect } from '@playwright/test';
import { boot } from './helpers/editor';
import { waitForImages } from './helpers/images';
import { emf, filled, written } from './helpers/metafiles';
import { docxPackage, pictureRun, REL, sectPr } from './helpers/picture-docx';
import { openDocx } from './helpers/tables';

/* Issue #1408 — a drawing is played up to a limit. One with more in it ends
 * early on the page and looks complete: the notice about the file says so. */

/** A red box, and one line of so many letters: 4,096 are kept. */
const letter = (letters: number): Uint8Array =>
    docxPackage({
        body: `<w:p>${pictureRun('rId5')}</w:p>${sectPr(1440)}`,
        docRels: [['rId5', `${REL}image`, 'media/image1.emf']],
        media: [
            [
                'word/media/image1.emf',
                emf(200, 100, [
                    ...filled([208, 32, 32], [0, 0, 100, 100]),
                    ...written('a'.repeat(letters), [32, 64, 208], 105, 4, 1),
                ]),
            ],
        ],
    });

test('a drawing of which the page shows only a part is named when the file opens', async ({ page }) => {
    await boot(page);
    const notice = page.locator('.nge-open-warnings');

    await openDocx(page, 'whole.docx', letter(4_096));
    await waitForImages(page, 1);
    await expect(notice).toHaveCount(0);

    await openDocx(page, 'long.docx', letter(4_097));
    await waitForImages(page, 1);
    await expect(notice).toHaveAttribute('data-kinds', 'CutShort');
    await expect(notice).toContainText('They end early here; the file keeps all of them.');
    await notice.locator('.nge-open-warnings__toggle').click();
    await expect(notice.locator('[data-kind="CutShort"]')).toContainText('(a drawing)');
});
