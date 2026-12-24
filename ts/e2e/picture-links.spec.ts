/* Issue #894 — the link of a picture, as Word writes it into the drawing
 * (`<a:hlinkClick>`), is a link like one on text: followed, shown, changed,
 * removed and saved, with the real mouse and keys. No test loads a real site. */
import { test, expect, type Page } from '@playwright/test';
import { pageCard } from './helpers/bands';
import { boot, documentText, settle } from './helpers/editor';
import { clickRect, clientPoint, images, waitForImages, type Img } from './helpers/images';
import {
    REL,
    docxPackage,
    floatingPictureRun,
    pictureRun,
    png,
    sectPr,
    type Rel,
} from './helpers/picture-docx';
import { openThroughFileMenu, partXml, saveThroughFileMenu } from './helpers/review';
import { block, caretRectAt, client, drag, openDocx } from './helpers/tables';

/* The pictures stand on the upper two thirds of the page. */
test.use({ viewport: { width: 1280, height: 1100 } });

const IN = 914_400;
const run = (text: string): string => `<w:r><w:t xml:space="preserve">${text}</w:t></w:r>`;
/** The picture of `drawing` with the link `row` of its part. */
const linked = (drawing: string, row: string): string =>
    drawing.replace(
        /<wp:docPr ([^>]*)\/>/,
        `<wp:docPr $1><a:hlinkClick r:id="${row}" tooltip="The manual"/></wp:docPr>`,
    );
const float = (id: number, x: number, y: number, row: string): string =>
    linked(
        floatingPictureRun('rId5', { id, x: x * IN, y: y * IN, cx: 1.5 * IN, cy: IN }),
        row,
    );
const picture: Rel = ['rId5', `${REL}image`, 'media/image1.png'];
const leads = (row: string, to: string): Rel => [row, `${REL}hyperlink`, to];

/** In the line, floating, floating with a place in the document, in the
 *  header: a picture with a link each. */
const DOCX = docxPackage({
    body:
        `<w:p>${run('In line ')}${linked(pictureRun('rId5'), 'rId10')}${run(' here')}</w:p>` +
        `<w:p>${float(11, 5, 4, 'rId11')}${run('Beside')}</w:p>` +
        `<w:p>${float(12, 1.5, 6, 'rId12')}${run('Below')}</w:p>` +
        `<w:p><w:bookmarkStart w:id="1" w:name="Goal"/>${run('The goal')}<w:bookmarkEnd w:id="1"/></w:p>` +
        sectPr(2880, '<w:headerReference w:type="default" r:id="rId7"/>'),
    docRels: [
        picture,
        ['rId7', `${REL}header`, 'header1.xml'],
        leads('rId10', 'https://line.example/a?b=1'),
        leads('rId11', 'https://float.example/'),
        leads('rId12', '#Goal'),
    ],
    header: {
        xml: `<w:p>${linked(pictureRun('rId5'), 'rId10')}</w:p>`,
        rels: [picture, leads('rId10', 'https://header.example/')],
    },
    media: [['word/media/image1.png', png(64, 32, [32, 176, 64])]],
});

async function open(page: Page): Promise<Img[]> {
    await boot(page);
    await openDocx(page, 'linked-pictures.docx', DOCX);
    const all = await waitForImages(page, 3);
    await page.evaluate(() => {
        (window as any).__opened = [];
        window.open = (...args: unknown[]) => {
            (window as any).__opened.push(args[0]);
            return null;
        };
    });
    return all.sort((a, b) => a.path.steps[0]!.idx - b.path.steps[0]!.idx);
}

const opened = (page: Page) => page.evaluate(() => (window as any).__opened as string[]);
const card = (page: Page) => page.locator('.nge-linkcard');
const modal = (page: Page) => page.locator('.nge-dialog');
const address = (page: Page) => modal(page).getByRole('textbox', { name: 'Address' });
const handles = (page: Page) => page.locator('.image-handles');
const layer = (page: Page) => page.locator('.image-body-drag');

const middle = ({ rect: r }: Img) => ({ x: r.x + r.w / 2, y: r.y + r.h / 2 });
/** Client px of a picture's centre. */
const centre = (page: Page, img: Img) => clientPoint(page, middle(img).x, middle(img).y);

async function ctrlClick(page: Page, at: { x: number; y: number }): Promise<void> {
    await settle(page);
    await page.keyboard.down('Control');
    await page.mouse.click(at.x, at.y);
    await page.keyboard.up('Control');
    await settle(page);
}

/** The address each picture of the saved body leads to, in document order. */
function savedLinks(saved: Buffer): (string | undefined)[] {
    const rels = partXml(saved, 'word/_rels/document.xml.rels');
    const drawings = partXml(saved, 'word/document.xml').match(/<w:drawing>.*?<\/w:drawing>/gs);
    return (drawings ?? []).map((d) => {
        const row = /<a:hlinkClick [^>]*r:id="([^"]+)"/.exec(d)?.[1];
        const rel = row && new RegExp(`<Relationship [^>]*Id="${row}"[^>]*>`).exec(rels)?.[0];
        return rel ? /Target="([^"]*)"/.exec(rel)?.[1] : undefined;
    });
}

test('Ctrl+click on a picture follows its link, on a floating and on a selected one too', async ({
    page,
}) => {
    const [line, floating, toPlace] = await open(page);
    const on = await centre(page, floating!);

    /* A click selects, as on every picture, and opens nothing. */
    await clickRect(page, floating!.rect);
    await expect(layer(page)).toBeVisible();
    await expect(card(page)).toContainText('float.example');
    expect(await opened(page)).toEqual([]);

    /* The layer that moves it shows the hand and lets the click through. */
    const cursor = () => layer(page).evaluate((el) => getComputedStyle(el).cursor);
    await page.mouse.move(on.x + 5, on.y);
    expect(await cursor()).toBe('move');
    await page.keyboard.down('Control');
    await expect.poll(cursor).toBe('pointer');
    await page.keyboard.up('Control');
    await expect.poll(cursor).toBe('move');
    await ctrlClick(page, on);
    await expect.poll(() => opened(page)).toEqual(['https://float.example/']);
    await expect(layer(page)).toBeVisible();

    /* A drag with the key down moves the picture and follows nothing. */
    const from = middle(floating!);
    await page.keyboard.down('Control');
    await drag(page, from, { x: from.x - 60, y: from.y + 40 });
    await page.keyboard.up('Control');
    const now = async () =>
        (await images(page)).find((im) => im.path.steps[0]!.idx === floating!.path.steps[0]!.idx)!;
    await expect.poll(async () => (await now()).rect.x).toBeLessThan(floating!.rect.x - 50);
    expect(await opened(page)).toHaveLength(1);

    await ctrlClick(page, await centre(page, line!));
    await expect.poll(() => opened(page)).toHaveLength(2);
    expect((await opened(page))[1]).toBe('https://line.example/a?b=1');

    /* One that is not selected: its layer comes up under the pressed button. */
    const text = await caretRectAt(page, block(0), 2);
    const beside = await client(page, text.x, text.y + text.h / 2);
    await page.mouse.click(beside.x, beside.y);
    await expect(handles(page)).toHaveCount(0);
    await ctrlClick(page, await centre(page, await now()));
    await expect.poll(() => opened(page)).toHaveLength(3);
    expect((await opened(page))[2]).toBe('https://float.example/');

    /* A place in the document takes the caret there. */
    await ctrlClick(page, await centre(page, toPlace!));
    await expect(handles(page)).toHaveCount(0);
    await page.keyboard.type('X');
    expect(await documentText(page)).toContain('XThe goal');
    expect(await opened(page)).toHaveLength(3);
});

test('the link of a selected picture is shown, changed, removed and saved', async ({ page }) => {
    const [line] = await open(page);
    await clickRect(page, line!.rect);
    await expect(card(page).locator('.nge-linkcard__address')).toHaveText(
        'https://line.example/a?b=1',
    );
    /* The card leaves the handles free. */
    const below = (await handles(page).boundingBox())!;
    const box = (await card(page).boundingBox())!;
    expect(box.y).toBeGreaterThanOrEqual(below.y + below.height + 5);

    await card(page).getByRole('button', { name: 'Edit link' }).click();
    await expect(address(page)).toHaveValue('https://line.example/a?b=1');
    await expect(modal(page).getByRole('textbox', { name: 'Display text:' })).toHaveCount(0);
    await address(page).fill('example.com/new');
    await page.keyboard.press('Enter');
    await expect(modal(page)).toHaveCount(0);
    await expect(handles(page)).toBeVisible();

    await page.keyboard.press('Alt+Enter');
    await expect.poll(() => opened(page)).toEqual(['https://example.com/new']);
    const changed = await saveThroughFileMenu(page);
    const others = ['https://float.example/', '#Goal'];
    expect(savedLinks(changed)).toEqual(['https://example.com/new', ...others]);

    /* Ctrl+K is about the picture's link as well. */
    await clickRect(page, line!.rect);
    await page.keyboard.press('Control+k');
    await expect(address(page)).toHaveValue('https://example.com/new');
    await page.keyboard.press('Escape');
    await expect(modal(page)).toHaveCount(0);

    await clickRect(page, line!.rect);
    await card(page).getByRole('button', { name: 'Remove link' }).click();
    await expect(card(page)).toHaveCount(0);
    await expect(handles(page)).toBeVisible();
    expect(savedLinks(await saveThroughFileMenu(page))).toEqual([undefined, ...others]);
    await page.locator('textarea[data-nge-hidden-input]').focus();
    await page.keyboard.press('Control+z');
    await settle(page);
    expect(savedLinks(await saveThroughFileMenu(page))).toEqual([
        'https://example.com/new',
        ...others,
    ]);

    await openThroughFileMenu(page, changed);
    const [again] = await waitForImages(page, 3);
    await clickRect(page, again!.rect);
    await expect(card(page)).toContainText('example.com/new');
});

test('the picture of a header leads where its own part says', async ({ page }) => {
    await open(page);
    const top = await pageCard(page, 0);
    await page.mouse.dblclick((top.left + top.right) / 2, top.top + 60);
    await expect(page.locator('.story-band')).toHaveCount(1);
    await expect
        .poll(async () => (await images(page)).filter((im) => im.story_rid === 'rId7').length)
        .toBe(1);
    const head = (await images(page)).find((im) => im.story_rid === 'rId7')!;
    await clickRect(page, head.rect);
    await expect(card(page)).toContainText('header.example');
    await ctrlClick(page, await centre(page, head));
    await expect.poll(() => opened(page)).toEqual(['https://header.example/']);
});
