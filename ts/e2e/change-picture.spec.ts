import { expect, test, type Page } from '@playwright/test';
import { boot, settle } from './helpers/editor';
import { savedPackage } from './helpers/combo';
import {
    clickRect,
    expectPainted,
    GREEN,
    images,
    insertPng,
    RED,
    waitForImages,
} from './helpers/images';
import { REL, docxPackage, pictureRun, png, sectPr } from './helpers/picture-docx';
import { tool, undoButton } from './helpers/picture-tools';
import { openThroughFileMenu, partXml, saveThroughFileMenu } from './helpers/review';

/* Issue #1237 — another file in the place of a picture, through the browser's
 * own file box: from the ribbon, from the menu of the page, and for the frame
 * of a picture that was only linked. */

/** A picture file in {@link GREEN}. */
const green = (width: number, height: number) => ({
    name: 'other.png',
    mimeType: 'image/png',
    buffer: Buffer.from(png(width, height, [0x20, 0xb0, 0x40])),
});

/** `ask` opens the box, and `file` is chosen in it. */
async function choose(
    page: Page,
    ask: () => Promise<void>,
    file: { name: string; mimeType: string; buffer: Buffer },
): Promise<void> {
    const box = page.waitForEvent('filechooser');
    await ask();
    const chooser = await box;
    expect(chooser.isMultiple()).toBe(false);
    await chooser.setFiles(file);
}

const onRibbon = async (page: Page, tab?: 'Shape'): Promise<void> =>
    (await tool(page, 'Change Picture', tab)).click();

/** The names of the picture files in a package. */
const files = (docx: Uint8Array): string[] => [
    ...new Set(Buffer.from(docx).toString('latin1').match(/word\/media\/\w+\.png/g)),
];

test('another file takes the place of a picture, one step to undo', async ({ page }) => {
    await boot(page);
    await insertPng(page, RED, { width: 160, height: 100 });
    const [was] = await waitForImages(page, 1);
    await expectPainted(page, was!.rect, RED);
    await clickRect(page, was!.rect);
    await choose(page, () => onRibbon(page), green(100, 150));

    const heights = async () => (await images(page)).map((im) => im.height_emu);
    await expect.poll(heights).toEqual([(was!.width_emu * 3) / 2]);
    const [now] = await images(page);
    expect(now!.width_emu).toBe(was!.width_emu);
    expect(now!.path).toEqual(was!.path);
    await expectPainted(page, now!.rect, GREEN);
    /* It is still the selected one, and the keys are the document's. */
    await expect(page.locator('.image-handles')).toBeVisible();
    await expect(page.locator('textarea[data-nge-hidden-input]')).toBeFocused();
    expect(files(await savedPackage(page))).toHaveLength(1);

    await undoButton(page).click();
    await expect.poll(heights).toEqual([was!.height_emu]);
    await expectPainted(page, was!.rect, RED);

    /* From the menu of the page; a file that is no picture changes nothing and
       is named. */
    const fromMenu = async (): Promise<void> => {
        await clickRect(page, (await images(page))[0]!.rect, { button: 'right' });
        await page.getByRole('menuitem', { name: /^Change picture…/ }).click();
    };
    const buffer = Buffer.from('no picture');
    await choose(page, fromMenu, { name: 'notes.png', mimeType: 'image/png', buffer });
    await expect(page.getByText(/notes\.png/).first()).toBeVisible();
    await settle(page);
    expect(await heights()).toEqual([was!.height_emu]);
    await choose(page, fromMenu, green(100, 200));
    await expect.poll(heights).toEqual([was!.width_emu * 2]);
});

test('the frame of a linked picture gets a file, and the link is gone', async ({ page }) => {
    const linked = pictureRun('rId5').replace('r:embed', 'r:link');
    await boot(page);
    await openThroughFileMenu(
        page,
        docxPackage({
            body: `<w:p>${linked}</w:p>${sectPr(1440)}`,
            docRels: [['rId5', `${REL}image`, 'https://pictures.example/a.png', 'External']],
        }),
    );
    const [frame] = await waitForImages(page, 1);
    expect(frame!.media_key).toBe('');
    await clickRect(page, frame!.rect);
    await choose(page, () => onRibbon(page, 'Shape'), green(100, 100));
    await expect.poll(async () => (await images(page))[0]!.height_emu).toBe(frame!.width_emu);
    await expectPainted(page, (await images(page))[0]!.rect, GREEN);

    const saved = await saveThroughFileMenu(page);
    expect(partXml(saved, 'word/document.xml')).not.toContain('r:link');
    expect(partXml(saved, 'word/_rels/document.xml.rels')).not.toContain('pictures.example');
    expect(files(saved)).toHaveLength(1);
});
