import { test, expect, type Page } from '@playwright/test';
import { boot, settle } from './helpers/editor';
import { docxPackage, pictureRun, png, REL, sectPr, type Rel } from './helpers/picture-docx';
import { prints, recordPrints } from './helpers/print';
import { openFile } from './helpers/files';

/* Issue #190 - what a PDF could not carry is said, once per kind, after an
 * export and after a print; before, a blank rectangle looked like a complete
 * file. The document is opened through the File menu and holds two pictures in
 * formats a PDF has no filter for (an EMF, an SVG), a truncated PNG, and a
 * good one. */

const text = (s: string): Uint8Array => new TextEncoder().encode(s);

/** The start of an enhanced metafile: record type 1, the ` EMF` signature. */
function emf(): Uint8Array {
    const bytes = new Uint8Array(108);
    const view = new DataView(bytes.buffer);
    view.setUint32(0, 1, true);
    view.setUint32(4, 108, true);
    view.setUint32(40, 0x464d4520, true);
    return bytes;
}

function pictureDocument(pictures: Picture[]): Uint8Array {
    const rels: Rel[] = pictures.map(([name], i) => [`rId${i + 5}`, `${REL}image`, `media/${name}`]);
    return docxPackage({
        body:
            '<w:p><w:r><w:t>Pictures</w:t></w:r></w:p>' +
            rels.map(([id]) => `<w:p>${pictureRun(id)}</w:p>`).join('') +
            sectPr(1440),
        docRels: rels,
        media: pictures.map(([name, bytes]) => [`word/media/${name}`, bytes]),
    });
}

const good = png(64, 32, [32, 176, 64]);

type Picture = [name: string, bytes: Uint8Array];

async function open(page: Page, name: string, pictures: Picture[]): Promise<void> {
    await openFile(page, {
        name,
        mimeType: 'application/vnd.openxmlformats-officedocument.wordprocessingml.document',
        buffer: Buffer.from(pictureDocument(pictures)),
    });
    /* The file is read, and the File menu closed, after the line above has
       returned: a menu opened before that would close again. */
    await expect(page.locator('.a11y-mirror p')).toHaveCount(pictures.length + 1);
    await settle(page);
}

async function exportPdf(page: Page): Promise<string> {
    await page.locator('.nge-fm__trigger').click();
    await page.getByRole('menuitem', { name: /^Export/ }).click();
    await page.getByRole('menuitem', { name: /^PDF…/ }).click();
    const download = page.waitForEvent('download');
    await page.getByRole('menuitem', { name: /PDF\/A-2u/ }).click();
    return (await download).suggestedFilename();
}

const notice = (page: Page) => page.locator('.nge-recovery-banner [data-kind="export-notes"]');

test('an export and a print say what the PDF does not show; a complete one says nothing', async ({
    page,
}) => {
    await recordPrints(page);
    await boot(page);
    await page.keyboard.press('Control+Shift+D');
    const row = page.locator('.nge-hud__export-notes');
    await open(
        page,
        'pictures.docx',
        [
            ['image1.emf', emf()],
            ['image2.svg', text('<svg xmlns="http://www.w3.org/2000/svg" width="8" height="8"/>')],
            ['image3.png', good.slice(0, good.length - 24)],
            ['image4.png', good],
        ],
    );
    await expect(notice(page), 'nothing was exported yet').toHaveCount(0);

    expect(await exportPdf(page)).toBe('pictures.pdf');
    await expect(notice(page)).toBeVisible();
    await expect(notice(page).locator('li')).toHaveText([
        /^2 pictures are in a format a PDF cannot carry \(EMF, SVG\)\.$/,
        /^1 picture is damaged/,
    ]);
    await expect(row).toContainText('PictureFormatUnsupported ×2 [EMF, SVG]');

    /* Dismissed, it stays away - until the next PDF that lacks something. */
    await page.locator('.nge-recovery-banner').getByRole('button', { name: /dismiss/i }).click();
    await expect(notice(page)).toHaveCount(0);
    await page.keyboard.press('ControlOrMeta+p');
    await expect.poll(() => prints(page)).toEqual({ page: 0, frames: 1 });
    await expect(notice(page).locator('li')).toHaveCount(2);

    /* A complete PDF clears it. */
    await open(page, 'good.docx', [['image1.png', good]]);
    await expect(notice(page), 'another document').toHaveCount(0);
    expect(await exportPdf(page)).toBe('good.pdf');
    await expect(row).toHaveText('complete');
    await expect(notice(page)).toHaveCount(0);
});
