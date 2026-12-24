import { test, expect, type Page } from '@playwright/test';
import { boot, settle } from './helpers/editor';
import { press } from './helpers/cells';
import { clickRect, images, waitForImages } from './helpers/images';
import { outline, savedXml } from './helpers/outline';
import { docxPackage, floatingPictureRun, png, REL, sectPr } from './helpers/picture-docx';
import { openDocx, p } from './helpers/tables';

/* Issue #1105 - a floating picture is anchored between two letters, and nothing
 * shows there. Deleting, cutting or typing over a word around it takes the
 * letters; the picture goes with its whole paragraph, or when it is selected
 * itself (Word for the web, measured 2026-12-24). Real keys, the saved
 * document. */

test.use({ viewport: { width: 1280, height: 1000 } });

const lines = async (page: Page): Promise<string[]> => outline(await savedXml(page));

const EMU = 12_700;

/** "Before", "one He", the picture, "ad two", "After". */
async function open(page: Page): Promise<void> {
    await boot(page);
    const run = (text: string) => `<w:r><w:t xml:space="preserve">${text}</w:t></w:r>`;
    const at = { x: 380 * EMU, y: 90 * EMU, cx: 72 * EMU, cy: 48 * EMU, id: 7 };
    const picture = floatingPictureRun('rId5', at);
    await openDocx(
        page,
        'float.docx',
        docxPackage({
            body: `${p('Before')}<w:p>${run('one He')}${picture}${run('ad two')}</w:p>${p('After')}${sectPr(1440)}`,
            docRels: [['rId5', `${REL}image`, 'media/image1.png']],
            media: [['word/media/image1.png', png(72, 48, [32, 176, 64])]],
        }),
    );
    await waitForImages(page, 1);
    await settle(page);
}

/** The word "Head" selected: from "one " with Shift and four arrows, the
 *  picture's place is crossed unseen. */
async function selectTheWord(page: Page): Promise<void> {
    await press(page, 'Control+Home');
    await press(page, 'ArrowDown');
    await press(page, 'Home');
    for (let i = 0; i < 4; i += 1) await page.keyboard.press('ArrowRight');
    for (let i = 0; i < 4; i += 1) await page.keyboard.press('Shift+ArrowRight');
    await settle(page);
}

const WHOLE = ['Before', 'one He[picture]ad two', 'After'];

test('a word goes and the picture anchored in it stays', async ({ page }) => {
    await open(page);
    expect(await lines(page)).toEqual(WHOLE);
    for (const key of ['Delete', 'Backspace']) {
        await selectTheWord(page);
        await press(page, key);
        expect(await lines(page)).toEqual(['Before', 'one [picture] two', 'After']);
        expect((await images(page)).length).toBe(1);
        await press(page, 'Control+z');
        expect(await lines(page)).toEqual(WHOLE);
    }
    /* Typed over. */
    await selectTheWord(page);
    await page.keyboard.type('new');
    await settle(page);
    expect(await lines(page)).toEqual(['Before', 'one new[picture] two', 'After']);
});

test('a word that is cut and pasted back does not bring a second picture', async ({
    page,
    context,
}) => {
    await context.grantPermissions(['clipboard-read', 'clipboard-write']);
    await open(page);
    await selectTheWord(page);
    await press(page, 'Control+x');
    await expect.poll(() => lines(page)).toEqual(['Before', 'one [picture] two', 'After']);
    await press(page, 'Control+v');
    await expect.poll(() => lines(page)).toEqual(['Before', 'one Head[picture] two', 'After']);
    expect((await images(page)).length).toBe(1);
});

test('the picture goes when it is the one selected, and with its paragraph', async ({ page }) => {
    await open(page);
    await clickRect(page, (await images(page))[0]!.rect);
    await press(page, 'Delete');
    expect(await lines(page)).toEqual(['Before', 'one Head two', 'After']);
    await press(page, 'Control+z');
    expect(await lines(page)).toEqual(WHOLE);
    /* The paragraph from its start to the start of the next one. */
    await press(page, 'Control+Home');
    await press(page, 'ArrowDown');
    await press(page, 'Home');
    await press(page, 'Shift+ArrowDown');
    await press(page, 'Shift+Home');
    await press(page, 'Delete');
    expect(await lines(page)).toEqual(['Before', 'After']);
    expect((await images(page)).length).toBe(0);
});
