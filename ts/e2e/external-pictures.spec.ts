/* Issue #225 — a picture whose file is not in the document (Word's "Link to
 * File") is a frame that says which file it is: selected and sized like a
 * picture, saved with its link, and never fetched. */
import { test, expect, type Page } from '@playwright/test';
import { boot, documentText, settle } from './helpers/editor';
import { editorPage, pasteKeys, copyKeys } from './helpers/clipboard';
import { clickRect, images, waitForImages } from './helpers/images';
import { REL, docxPackage, pictureRun, sectPr } from './helpers/picture-docx';
import { openThroughFileMenu, partXml, saveThroughFileMenu } from './helpers/review';

const ADDRESS = 'https://pictures.example/a/My%20photo.png';
const WORDS = 'Linked picture: My photo.png';
const text = (t: string): string => `<w:r><w:t xml:space="preserve">${t}</w:t></w:r>`;

/** A line of text with a linked picture, 1 in x 1/2 in, in it. */
const DOCX = docxPackage({
    body:
        `<w:p>${text('Before ')}${pictureRun('rId5').replace('r:embed', 'r:link')}${text(' after')}</w:p>` +
        sectPr(1440),
    docRels: [['rId5', `${REL}image`, ADDRESS, 'External']],
});

/** What is asked of any site but the editor's own. */
function outside(page: Page): string[] {
    const asked: string[] = [];
    page.on('request', (r) => {
        if (r.url().includes('.example')) asked.push(r.url());
    });
    return asked;
}

const named = (page: Page): Promise<(string | null)[]> =>
    page.locator('.a11y-mirror img').evaluateAll((l) => l.map((e) => e.getAttribute('alt')));

test('a linked picture is a frame with the name of its file, sized and saved like a picture', async ({
    page,
}) => {
    const asked = outside(page);
    await boot(page);
    await openThroughFileMenu(page, DOCX);
    const [frame] = await waitForImages(page, 1);
    await expect.poll(() => named(page)).toEqual([WORDS]);
    expect([frame!.width_emu, frame!.height_emu]).toEqual([914_400, 457_200]);

    await clickRect(page, frame!.rect);
    const corner = page.locator('.image-handle--se');
    await expect(corner).toBeVisible();
    const from = (await corner.boundingBox())!;
    const [x, y] = [from.x + from.width / 2, from.y + from.height / 2];
    await page.mouse.move(x, y);
    await page.mouse.down();
    await page.mouse.move(x + 60, y + 30, { steps: 5 });
    await page.mouse.up();
    await expect.poll(async () => (await images(page))[0]!.width_emu).toBeGreaterThan(1_200_000);
    const { width_emu: cx, height_emu: cy } = (await images(page))[0]!;

    const saved = await saveThroughFileMenu(page);
    const xml = partXml(saved, 'word/document.xml');
    expect(xml).toContain('<a:blip r:link="rId5"/>');
    expect(xml.split(`cx="${cx}" cy="${cy}"`)).toHaveLength(3);
    expect(partXml(saved, 'word/_rels/document.xml.rels')).toContain(
        `Target="${ADDRESS}" TargetMode="External"`,
    );

    await openThroughFileMenu(page, saved);
    await expect.poll(async () => (await images(page)).map((im) => im.width_emu)).toEqual([cx]);
    expect(await named(page)).toEqual([WORDS]);
    expect(asked).toEqual([]);
});

test('a copy of a linked picture leaves its words, and the paste says why', async ({ context }) => {
    const page = await editorPage(context);
    const asked = outside(page);
    await openThroughFileMenu(page, DOCX);
    await waitForImages(page, 1);
    await page.locator('textarea[data-nge-hidden-input]').focus();
    await page.keyboard.press('Control+a');
    const clip = await copyKeys(page, WORDS);
    expect(clip['text/html']).not.toContain('pictures.example');

    const other = await editorPage(context, 'Here: ');
    asked.push(...outside(other));
    await pasteKeys(other);
    expect(await documentText(other)).toBe(`Here: Before ${WORDS} after`);
    const notice = other.locator('[data-kinds~="paste-notes"]');
    await expect(notice).toContainText('1 picture was not pasted');
    await expect(notice).toContainText('only linked to a file');
    await settle(other);
    expect(asked).toEqual([]);
});
