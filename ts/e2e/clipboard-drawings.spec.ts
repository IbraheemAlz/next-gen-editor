import { test, expect, type Page } from '@playwright/test';
import { readFileSync } from 'node:fs';
import { fileURLToPath } from 'node:url';
import { copyKeys, count, editorPage, pasteKeys, putOnClipboard, savedXml } from './helpers/clipboard';
import { documentText, settle } from './helpers/editor';
import { clickRect, images, pixels, waitForImages, type Img } from './helpers/images';
import { openDocx } from './helpers/tables';
import { docxOfDocumentXml } from '../src/harness/stored-zip';

/* Issue #968 — a shape, a group or a chart that is copied is one where it is
 * pasted: in its document, in another one, after a save. */

const fixture = (name: string): string =>
    fileURLToPath(new URL(`../../crates/format-docx/tests/fixtures/${name}`, import.meta.url));

test.use({ viewport: { width: 1280, height: 1400 } });

const BLUE = [0x44, 0x72, 0xc4];

/** The first pasted object is painted: its first colour at the middle. */
async function expectBlue(page: Page, img: Img, fx: number, fy: number): Promise<void> {
    const point = { x: img.rect.x + fx * img.rect.w, y: img.rect.y + fy * img.rect.h };
    await expect
        .poll(async () => (await pixels(page, [point]))[0]?.slice(0, 3), { timeout: 15_000 })
        .toEqual(BLUE);
}

async function selectObject(page: Page, img: Img): Promise<void> {
    await expect(async () => {
        await clickRect(page, img.rect);
        await expect(page.locator('.image-handles')).toBeVisible({ timeout: 1_000 });
    }).toPass({ timeout: 15_000 });
}

test('a shape and a group are pasted into another document', async ({ context }) => {
    test.setTimeout(90_000);
    const a = await editorPage(context);
    await openDocx(
        a,
        'shapes.docx',
        docxOfDocumentXml(readFileSync(fixture('shapes_document.xml'), 'utf8')),
    );
    const all = await waitForImages(a, 21);
    const rectangle = all.find((i) => i.path.steps[0]!.idx === 0) ?? all[0]!;
    await selectObject(a, rectangle);
    const copied = await copyKeys(a, 'data-nge-object');
    expect(copied['text/html']).not.toContain('\uFFFC');

    const b = await editorPage(context, 'Here: ');
    await pasteKeys(b);
    const [pasted] = await waitForImages(b, 1);
    expect([pasted!.width_emu, pasted!.height_emu]).toEqual([
        rectangle.width_emu,
        rectangle.height_emu,
    ]);
    await expectBlue(b, pasted!, 0.5, 0.5);
    const xml = await savedXml(b);
    expect(count(xml, '<wps:wsp>')).toBe(1);

    /* One step takes it out again. */
    await b.keyboard.press('Control+z');
    await settle(b);
    expect(await images(b)).toEqual([]);
    expect(await documentText(b)).toBe('Here: ');

    /* The whole document: every shape, line, group and VML drawing. */
    await a.bringToFront();
    await a.locator('textarea').first().focus();
    await a.keyboard.press('Control+a');
    await expect(async () => {
        const html = (await copyKeys(a, 'data-nge-object'))['text/html'] ?? '';
        expect(count(html, 'data-nge-object')).toBeGreaterThan(20);
    }).toPass({ timeout: 15_000 });
    await pasteKeys(b);
    await waitForImages(b, 21);
    expect(count(await savedXml(b), '<wpg:wgp>')).toBe(2);
});

test('a chart is copied beside itself and into another document', async ({ context }) => {
    test.setTimeout(90_000);
    const a = await editorPage(context);
    await a.locator('.nge-fm input[type="file"]').setInputFiles({
        name: 'charts.docx',
        mimeType: 'application/vnd.openxmlformats-officedocument.wordprocessingml.document',
        buffer: readFileSync(fixture('charts.docx')),
    });
    const all = await waitForImages(a, 10);
    await selectObject(a, all[0]!);
    /* Another program gets its name. */
    await copyKeys(a, 'Chart: Columns');

    await a.keyboard.press('Control+Home');
    await pasteKeys(a);
    await waitForImages(a, 11);
    const names = (page: Page): Promise<(string | null)[]> =>
        page.locator('.a11y-mirror img').evaluateAll((l) => l.map((e) => e.getAttribute('alt')));
    await expect
        .poll(async () => (await names(a)).slice(0, 2))
        .toEqual(['Column chart: Columns', 'Column chart: Columns']);
    expect(count(await savedXml(a), '<c:chart ')).toBe(11);

    const b = await editorPage(context, 'Here: ');
    await pasteKeys(b);
    await waitForImages(b, 1);
    await expect.poll(() => names(b)).toEqual(['Column chart: Columns']);
    expect(count(await savedXml(b), '<c:chart ')).toBe(1);
});

test('a drawing that cannot be copied leaves its text and a word about it', async ({ context }) => {
    const page = await editorPage(context);
    await putOnClipboard(page, '<p>Steps: <span data-nge-object="">Step one</span></p>', 'Steps: ');
    await pasteKeys(page);
    expect(await documentText(page)).toBe('Steps: Step one');
    const notice = page.locator('[data-kinds~="paste-notes"]');
    await expect(notice).toContainText('1 drawing was not pasted');
});
