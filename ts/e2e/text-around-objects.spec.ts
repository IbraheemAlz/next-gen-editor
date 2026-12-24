import { test, expect, type Page } from '@playwright/test';
import { boot, documentText, settle } from './helpers/editor';
import { caretBox, clientPoint, images, type Img } from './helpers/images';
import { REL, docxPackage, floatingPictureRun, sectPr } from './helpers/picture-docx';
import { open, picture, pictureRel } from './helpers/picture-places';

/* Issues #123, #138 and #983 — what stands beside an object or over it is
 * reached by a real click: a letter over a picture behind the text, a line
 * beside the logo of a letterhead or beside a picture in a table cell, a line
 * of the next paragraph beside a dropped letter. */

test.use({ viewport: { width: 1280, height: 1600 } });

const PT = 12_700;
const text = (s: string, props = ''): string =>
    `<w:p><w:pPr>${props}</w:pPr><w:r><w:t xml:space="preserve">${s}</w:t></w:r></w:p>`;

/** A picture of `w` x `h` pt, `x` / `y` pt from what `from` names. */
const logo = (
    p: { x: number; y: number; w: number; h: number },
    from: 'page' | 'text',
    wrap: 'behind' | 'square',
): string => {
    let run = floatingPictureRun('rId5', {
        x: p.x * PT,
        y: p.y * PT,
        cx: p.w * PT,
        cy: p.h * PT,
        id: 3,
    });
    if (from === 'text') {
        run = run
            .replace('positionH relativeFrom="page"', 'positionH relativeFrom="column"')
            .replace('positionV relativeFrom="page"', 'positionV relativeFrom="paragraph"');
    }
    return wrap === 'behind'
        ? run.replace('behindDoc="0"', 'behindDoc="1"')
        : run.replace('<wp:wrapNone/>', '<wp:wrapSquare wrapText="bothSides"/>');
};

const inBody = (body: string): Uint8Array =>
    docxPackage({ body: body + sectPr(1440), docRels: [pictureRel], media: [picture] });

const handles = (page: Page) => page.locator('.image-handles');

/** Clicks `(x, y)` pt from the corner of the picture `im`, `w` pt wide. */
async function clickAt(page: Page, im: Img, w: number, x: number, y: number): Promise<void> {
    await settle(page);
    const px = im.rect.w / w;
    const p = await clientPoint(page, im.rect.x + x * px, im.rect.y + y * px);
    await page.mouse.click(p.x, p.y);
    await settle(page);
}

test('a click on a letter over a picture behind the text goes into the text', async ({ page }) => {
    await boot(page);
    const behind = logo({ x: 72, y: 72, w: 300, h: 160 }, 'page', 'behind');
    await open(
        page,
        inBody(`<w:p>${behind}<w:r><w:t>first words</w:t></w:r></w:p>${text('second words')}`),
    );
    const im = (await images(page))[0]!;

    /* On the first letter, in its left half: the text's. */
    await clickAt(page, im, 300, 1, 9);
    await expect(handles(page)).toHaveCount(0);
    await page.keyboard.type('X');
    await expect.poll(() => documentText(page)).toContain('Xfirst words');

    /* Behind the line's end no letter stands: the picture is taken, and its
       overlay leaves the letters to the text. */
    await clickAt(page, im, 300, 200, 9);
    await expect(handles(page)).toBeVisible();
    await clickAt(page, im, 300, 1, 9);
    await expect(handles(page)).toHaveCount(0);
    await page.keyboard.type('Y');
    await expect.poll(() => documentText(page)).toContain('YXfirst words');

    /* Press and drag beside the letters moves it. */
    await settle(page);
    const px = im.rect.w / 300;
    const from = await clientPoint(page, im.rect.x + 200 * px, im.rect.y + 120 * px);
    await page.mouse.move(from.x, from.y);
    await page.mouse.down();
    await page.mouse.move(from.x + 60, from.y + 30, { steps: 5 });
    await page.mouse.up();
    await expect.poll(async () => (await images(page))[0]!.rect.x).toBeGreaterThan(im.rect.x + 40);
});

test('text runs round a picture in a table cell, and a click beside it reaches the line', async ({
    page,
}) => {
    await boot(page);
    const cell =
        `<w:p>${logo({ x: 0, y: 0, w: 80, h: 60 }, 'text', 'square')}` +
        `<w:r><w:t>${'words of the cell '.repeat(12)}</w:t></w:r></w:p>`;
    await open(
        page,
        inBody(
            '<w:tbl><w:tblPr><w:tblW w:w="0" w:type="auto"/><w:tblLayout w:type="fixed"/></w:tblPr>' +
                '<w:tblGrid><w:gridCol w:w="7000"/></w:tblGrid><w:tr><w:tc><w:tcPr>' +
                `<w:tcW w:w="7000" w:type="dxa"/></w:tcPr>${cell}</w:tc></w:tr></w:tbl>${text('')}`,
        ),
    );
    const im = (await images(page))[0]!;
    /* The second line stands beside the picture: its first letter is the
       nearest to a click right of it. */
    await clickAt(page, im, 80, 84, 25);
    await expect(handles(page)).toHaveCount(0);
    const dpr = await page.evaluate(() => window.devicePixelRatio || 1);
    const caret = (await caretBox(page))!;
    expect(caret.x, 'right of the picture').toBeGreaterThan((im.rect.x + im.rect.w) / dpr - 1);
    expect(caret.y, 'beside it').toBeLessThan((im.rect.y + im.rect.h) / dpr);
});

test('the letterhead stands beside its logo and is clicked there', async ({ page }) => {
    await boot(page);
    const address = ['Company name', 'Street and number', 'Telephone'].map((s) => text(s));
    const first = `<w:p>${logo({ x: 0, y: 0, w: 80, h: 50 }, 'text', 'square')}</w:p>`;
    await open(
        page,
        docxPackage({
            body:
                text('The letter') +
                sectPr(2880, '<w:headerReference w:type="default" r:id="rId7"/>'),
            docRels: [['rId7', `${REL}header`, 'header1.xml']],
            header: { xml: first + address.join(''), rels: [pictureRel] },
            media: [picture],
        }),
    );
    const card = (await page.locator('.editor-page[data-page-index="0"]').boundingBox())!;
    await page.mouse.dblclick(card.x + 300, card.y + 60);
    await expect.poll(async () => (await images(page)).length).toBe(1);
    const im = (await images(page))[0]!;
    await clickAt(page, im, 80, 90, 25);
    await expect(handles(page)).toHaveCount(0);
    const dpr = await page.evaluate(() => window.devicePixelRatio || 1);
    const caret = (await caretBox(page))!;
    expect(caret.x, 'right of the logo').toBeGreaterThan((im.rect.x + im.rect.w) / dpr - 1);
    expect(caret.y, 'beside it').toBeLessThan((im.rect.y + im.rect.h) / dpr);
});

test('the next paragraph runs beside a dropped letter and is clicked there', async ({ page }) => {
    await boot(page);
    const single = '<w:spacing w:before="0" w:after="0" w:line="240" w:lineRule="auto"/>';
    const letter =
        '<w:p><w:pPr><w:keepNext/><w:framePr w:dropCap="drop" w:lines="3" w:wrap="around" ' +
        'w:vAnchor="text" w:hAnchor="text"/><w:spacing w:before="0" w:after="0" w:line="828" ' +
        'w:lineRule="exact"/></w:pPr><w:r><w:rPr><w:sz w:val="75"/></w:rPr><w:t>O</w:t></w:r></w:p>';
    await open(
        page,
        inBody(
            letter +
                text('ne line', single) +
                text('second paragraph', single) +
                text('third paragraph', single) +
                text('fourth paragraph', single),
        ),
    );
    /* Line by line: the left end of each, as a click at the margin finds it. */
    await settle(page);
    const lines: { x: number; y: number }[] = [];
    await page.keyboard.press('Control+Home');
    for (let i = 0; i < 4; i += 1) {
        await page.keyboard.press('ArrowDown');
        await page.keyboard.press('Home');
        lines.push((await caretBox(page))!);
    }
    const last = lines.at(-1)!;
    const beside = lines.filter((l) => l.y < last.y - 1);
    expect(beside.length).toBeGreaterThanOrEqual(2);
    for (const l of beside) expect(l.x, 'behind the letter').toBeGreaterThan(last.x + 15);

    /* A click on the second paragraph types into it. */
    const box = (await page.locator('.editor-page[data-page-index="0"]').boundingBox())!;
    const target = beside.at(-1)!;
    await page.mouse.click(box.x + target.x + 1, box.y + target.y + 6);
    await settle(page);
    await page.keyboard.type('X');
    await expect.poll(() => documentText(page)).toMatch(/X(second|third) paragraph/);
});
