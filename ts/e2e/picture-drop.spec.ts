import { test, expect, type Page } from '@playwright/test';
import { boot, documentText, openTab, settle } from './helpers/editor';
import { pageCard } from './helpers/bands';
import { protectionSettingsXml } from './helpers/docx';
import { REL, docxPackage, png, sectPr } from './helpers/picture-docx';
import { outline, savedXml } from './helpers/outline';
import { PLACES, open } from './helpers/picture-places';
import {
    GREEN,
    RED,
    dispatch,
    expectPainted,
    images,
    textWithPictures,
    waitForImages,
    type Img,
} from './helpers/images';

/* Issue #897 — picture files let go of over the page go in where they are let
 * go of, several one behind the other; the toolbar's picker takes several too
 * and, like a paste, works wherever the caret is. The drop is a real
 * `DragEvent` with files, on what is under the pointer. */

test.use({ viewport: { width: 1280, height: 1600 } });

interface Dropped {
    name: string;
    bytes: Uint8Array;
    type?: string;
}
const red: Dropped = { name: 'red.png', bytes: png(80, 40, [208, 32, 32]) };
const green: Dropped = { name: 'green.png', bytes: png(80, 40, [32, 176, 64]) };

async function drop(page: Page, at: { x: number; y: number }, files: Dropped[]): Promise<void> {
    await page.evaluate(
        ({ at, files }) => {
            const data = new DataTransfer();
            for (const f of files) {
                data.items.add(new File([new Uint8Array(f.bytes)], f.name, { type: f.type }));
            }
            const init = {
                bubbles: true,
                cancelable: true,
                clientX: at.x,
                clientY: at.y,
                dataTransfer: data,
            };
            const under = document.elementFromPoint(at.x, at.y)!;
            under.dispatchEvent(new DragEvent('dragover', init));
            under.dispatchEvent(new DragEvent('drop', init));
        },
        { at, files: files.map((f) => ({ ...f, bytes: [...f.bytes], type: f.type ?? 'image/png' })) },
    );
}

/** Choose `files` in the toolbar's picker. */
async function choose(page: Page, files: Dropped[]): Promise<void> {
    await openTab(page, 'Insert');
    const chooser = page.waitForEvent('filechooser');
    await page.getByRole('button', { name: 'Insert image' }).click();
    await (await chooser).setFiles(
        files.map((f) => ({ name: f.name, mimeType: f.type ?? 'image/png', buffer: Buffer.from(f.bytes) })),
    );
}

/** The start page with nothing on it but `text`. */
async function start(page: Page, text: string): Promise<void> {
    await boot(page);
    await page.keyboard.press('ControlOrMeta+a');
    await page.keyboard.type(text);
}

/** The middle of the caret, which `keys` put somewhere. */
async function caretAfter(page: Page, keys: string[]): Promise<{ x: number; y: number }> {
    for (const key of keys) await page.keyboard.press(key);
    await settle(page);
    const caret = (await page.locator('.caret').first().boundingBox())!;
    return { x: caret.x + caret.width / 2, y: caret.y + caret.height / 2 };
}

const banner = (page: Page) => page.locator('[data-kind="paste-notes"]');
const colour = async (page: Page, img: Img, hex: string): Promise<void> =>
    expectPainted(page, img.rect, hex);

test('a picture dropped between two words goes in there, selected, as one step', async ({ page }) => {
    await start(page, 'left right');
    const between = await caretAfter(page, ['Home', ...Array<string>(5).fill('ArrowRight')]);
    await page.keyboard.press('End');
    await drop(page, between, [red]);
    const [img] = await waitForImages(page, 1);
    await expect(page.locator('.image-handles')).toBeVisible();
    await colour(page, img!, RED);
    expect(outline(await savedXml(page))).toEqual(['left [picture]right']);
    /* What is typed next goes behind it. */
    await page.keyboard.type('and ');
    expect(outline(await savedXml(page))).toEqual(['left [picture]and right']);
    await page.keyboard.press('ControlOrMeta+z');
    await page.keyboard.press('ControlOrMeta+z');
    await settle(page);
    expect(await images(page)).toHaveLength(0);
    expect(await documentText(page)).toBe('left right');
});

test('several files go in one behind the other, and one undo takes them all', async ({ page }) => {
    await start(page, 'two');
    await drop(page, await caretAfter(page, ['End']), [red, green]);
    const [first, second] = await waitForImages(page, 2);
    await colour(page, first!, RED);
    await colour(page, second!, GREEN);
    expect(await textWithPictures(page)).toBe('two\u{FFFC}\u{FFFC}');
    await page.keyboard.press('ControlOrMeta+z');
    await settle(page);
    expect(await images(page)).toHaveLength(0);
});

test('dropped into a table cell a picture is made to fit it', async ({ page }) => {
    await boot(page);
    await open(page, PLACES[0]!.docx());
    const [there] = await waitForImages(page, 1);
    /* One cell to the left of the picture that is there: 4 000 twips. */
    const [x, y] = await inside(page, there!);
    await drop(page, { x: x - 4000 / 15, y }, [
        { name: 'wide.png', bytes: png(1200, 60, [208, 32, 32]) },
    ]);
    const all = await waitForImages(page, 2);
    const put = all.find((i) => i.rect.x < there!.rect.x)!;
    expect(put.path.steps.map((s) => s.kind)).toEqual(['BLOCK', 'CELL', 'BLOCK']);
    /* 4 000 twips of cell, less its margins. */
    expect(put.width_emu).toBeLessThanOrEqual(4000 * 635);
    expect(put.width_emu).toBeGreaterThan(3500 * 635);
});

test('while a header is edited a drop goes into it, and one on the text back to the text', async ({
    page,
}) => {
    await boot(page);
    const docx = docxPackage({
        body: `<w:p><w:r><w:t>Body</w:t></w:r></w:p>${sectPr(2880)}`,
    });
    await open(page, docx);
    const card = await pageCard(page, 0);
    const middle = (card.left + card.right) / 2;
    await page.mouse.dblclick(middle, card.top + 60);
    await expect(page.locator('.story-band')).toHaveCount(1);
    await drop(page, { x: middle, y: card.top + 60 }, [red]);
    const [inHeader] = await waitForImages(page, 1);
    expect(inHeader!.story_rid).toBeTruthy();
    await colour(page, inHeader!, RED);
    await expect(page.locator('.image-handles')).toBeVisible();

    /* The toolbar's picker works here too: the first picture takes the place
       of the selected one (#965), the other one goes behind it. */
    await choose(page, [green, red]);
    const two = await waitForImages(page, 2);
    await colour(page, two[0]!, GREEN);
    await colour(page, two[1]!, RED);
    expect(two.map((i) => i.at)).toEqual([0, 3]);

    await drop(page, { x: middle, y: card.top + 192 + 10 }, [green]);
    await expect(page.locator('.story-band')).toHaveCount(0);
    const [inBody] = await waitForImages(page, 1);
    expect(inBody!.story_rid ?? '').toBe('');
    expect(await textWithPictures(page)).toBe('Body\u{FFFC}');
});

test('pictures go into a footnote and a text box through the toolbar', async ({ page }) => {
    for (const place of [PLACES[2]!, PLACES[3]!]) {
        await boot(page);
        await open(page, place.docx());
        await place.enter(page);
        if (place.story) {
            const box = (await images(page)).find((i) => i.story_rid === place.story)!;
            await page.mouse.click(...(await inside(page, box)));
            await page.keyboard.press('ArrowRight');
        }
        const before = (await images(page)).length;
        await choose(page, [red]);
        await expect.poll(async () => (await images(page)).length).toBe(before + 1);
        await expect(page.locator('.image-handles')).toBeVisible();
        await page.keyboard.press('Delete');
        await expect.poll(async () => (await images(page)).length, place.name).toBe(before);
    }
});

async function inside(page: Page, img: Img): Promise<[number, number]> {
    const card = await pageCard(page, 0);
    const ratio = await page.evaluate(() => window.devicePixelRatio);
    return [card.left + (img.rect.x + img.rect.w / 2) / ratio, card.top + (img.rect.y + img.rect.h / 2) / ratio];
}

test('a file that is no picture is named, the others go in', async ({ page }) => {
    await start(page, 'x');
    const at = await caretAfter(page, ['End']);
    await drop(page, at, [
        red,
        { name: 'scan.bmp', bytes: Uint8Array.from([0x42, 0x4d, 0, 0]), type: 'image/bmp' },
        { name: 'broken.png', bytes: png(4, 4, [0, 0, 0]).slice(0, 40) },
    ]);
    await waitForImages(page, 1);
    await expect(banner(page)).toContainText('2 files were not inserted');
    await expect(banner(page)).toContainText('scan.bmp');
    await expect(banner(page)).toContainText('is not a picture the editor can insert');
    await expect(banner(page)).toContainText('is empty or damaged');

    await drop(page, at, [{ name: 'notes.zip', bytes: Uint8Array.from([1]), type: 'application/zip' }]);
    await expect(page.locator('.nge-fm__error')).toContainText(
        'is neither a document nor a picture the editor can open',
    );
    expect(await images(page)).toHaveLength(1);
});

test('a protected document says why it takes no picture', async ({ page }) => {
    await boot(page);
    const docx = docxPackage({
        body: `<w:p><w:r><w:t>Read only</w:t></w:r></w:p>${sectPr(1440)}`,
        docRels: [['rId9', `${REL}settings`, 'settings.xml']],
        settings: protectionSettingsXml('readOnly'),
    });
    await open(page, docx);
    const card = await pageCard(page, 0);
    await drop(page, { x: card.left + 200, y: card.top + 105 }, [red]);
    await expect(page.locator('.nge-toast')).toContainText('protected');
    expect(await images(page)).toHaveLength(0);
    expect((await dispatch(page, { type: 'REQUEST_STATS' })).type).not.toBe('ERROR');
});
