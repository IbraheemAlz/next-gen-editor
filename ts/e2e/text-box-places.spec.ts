import { test, expect, type Page } from '@playwright/test';
import { bandBox, pageCard } from './helpers/bands';
import { readZipEntry } from './helpers/docx';
import { boot, burst, ribbonTool, settle } from './helpers/editor';
import { newDocument, openFile, saveFile } from './helpers/files';
import type { Framed } from './helpers/framed-pictures';
import { REL, docxPackage, sectPr } from './helpers/picture-docx';
import { open } from './helpers/picture-places';
import { undoButton } from './helpers/picture-tools';
import { DOCX_MIME, pickTableSize } from './helpers/tables';
import { boxes, change, click, handles, on, pull, saved, theBox } from './helpers/text-boxes';

/* Issue #162 — a text box in a table's cell and in a header. Real mouse and
 * keys; evidence is what the engine lists, the band's frame, the handles and
 * the saved parts. */

test.use({ viewport: { width: 1280, height: 1400 } });

const HEADER = 'word/header1.xml';
const EMU_PER_PX = 9525;
const para = (text: string): string => `<w:p><w:r><w:t>${text}</w:t></w:r></w:p>`;

/** "Top" with a box of 200 x 120 px beside it, 20 px down: the box reaches 90
 *  px below the header's band, over the text of the page. */
function withHeaderBox(): Uint8Array {
    const wps = 'http://schemas.microsoft.com/office/word/2010/wordprocessingShape';
    const size = `cx="${200 * EMU_PER_PX}" cy="${120 * EMU_PER_PX}"`;
    const box =
        '<w:r><w:drawing><wp:anchor distT="0" distB="0" distL="0" distR="0" simplePos="0" ' +
        'relativeHeight="2" behindDoc="0" locked="0" layoutInCell="1" allowOverlap="1">' +
        '<wp:simplePos x="0" y="0"/><wp:positionH relativeFrom="column">' +
        `<wp:posOffset>${200 * EMU_PER_PX}</wp:posOffset></wp:positionH>` +
        '<wp:positionV relativeFrom="paragraph">' +
        `<wp:posOffset>${20 * EMU_PER_PX}</wp:posOffset></wp:positionV><wp:extent ${size}/>` +
        `<wp:wrapNone/><wp:docPr id="1" name="Text Box 1"/><a:graphic><a:graphicData uri="${wps}">` +
        `<wps:wsp xmlns:wps="${wps}"><wps:cNvSpPr txBox="1"/><wps:spPr><a:xfrm><a:off x="0" y="0"/>` +
        `<a:ext ${size}/></a:xfrm><a:prstGeom prst="rect"><a:avLst/></a:prstGeom></wps:spPr>` +
        `<wps:txbx><w:txbxContent>${para('in the box')}</w:txbxContent></wps:txbx><wps:bodyPr/>` +
        '</wps:wsp></a:graphicData></a:graphic></wp:anchor></w:drawing></w:r>';
    return docxPackage({
        body:
            Array.from({ length: 12 }, () => para('The text of the page')).join('') +
            sectPr(1440, '<w:headerReference w:type="default" r:id="rId7"/>'),
        docRels: [['rId7', `${REL}header`, 'header1.xml']],
        header: { xml: `<w:p><w:r><w:t>Top</w:t></w:r>${box}</w:p>`, rels: [] },
    });
}

async function enterHeader(page: Page): Promise<Framed> {
    const card = await pageCard(page, 0);
    await page.mouse.dblclick(card.left + 120, card.top + 56);
    await bandBox(page, 0, false);
    return theBox(page);
}

const band = (page: Page) => page.locator('.story-band');
const headerTab = (page: Page) => page.getByRole('tab', { name: 'Header & Footer' });

test('a text box of a header is edited while the header is', async ({ page }) => {
    const file = withHeaderBox();
    await boot(page);
    await open(page, file);
    /* From the text of the page it is out of reach. */
    expect(await boxes(page)).toEqual([]);

    const box = await enterHeader(page);
    /* Its lower part lies over the text of the page. */
    await click(page, box, 0.5, 0.85);
    await expect(band(page), 'the header is still being edited').toHaveCount(1);
    await expect(headerTab(page)).toBeVisible();
    await page.keyboard.press('Control+Home');
    await page.keyboard.type('Typed ');

    /* A double click there is a word, not the way out. */
    const word = await on(page, box, 0.12, 0.12);
    await page.mouse.dblclick(word.x, word.y);
    await settle(page);
    await expect(band(page)).toHaveCount(1);
    await page.keyboard.type('Written');
    expect(await saved(page, HEADER)).toMatchObject({ body: 'Top', boxes: ['Written in the box'] });

    /* Beside it, in the band: the header. */
    const card = await pageCard(page, 0);
    await page.mouse.click(card.left + 110, card.top + 56);
    await page.keyboard.press('End');
    await page.keyboard.type('!');
    expect(await saved(page, HEADER)).toMatchObject({ body: 'Top!', boxes: ['Written in the box'] });

    await undoButton(page).click();
    await undoButton(page).click();
    await undoButton(page).click();
    const back = await saveFile(page);
    expect(readZipEntry(back, HEADER)).toBe(readZipEntry(file, HEADER));
    expect(readZipEntry(back, 'word/document.xml')).toBe(readZipEntry(file, 'word/document.xml'));
});

test('out of a header\'s box: the text, the box, the header, the page', async ({ page }) => {
    const file = withHeaderBox();
    await boot(page);
    await open(page, file);
    const box = await enterHeader(page);
    await click(page, box, 0.5, 0.5);
    await expect(handles(page)).toHaveCount(0);
    await page.keyboard.press('Escape');
    await expect(handles(page)).toBeVisible();
    await expect(band(page)).toHaveCount(1);
    await page.keyboard.press('Enter');
    await expect(handles(page)).toHaveCount(0);
    await page.keyboard.type('+');
    await burst(page, [{ key: 'Escape' }, { key: 'Escape' }, '?']);
    await settle(page);
    await expect(band(page)).toHaveCount(1);
    await page.keyboard.press('Escape');
    await expect(band(page)).toHaveCount(0);
    await page.keyboard.press('Control+Home');
    await page.keyboard.type('On ');

    const header = await saved(page, HEADER);
    expect(header.body).toBe('Top?');
    expect(header.boxes[0]).toContain('+');
    expect((await saved(page)).body).toMatch(/^On The text/);

    /* The button does it in one go, into the header. */
    await click(page, await enterHeader(page), 0.5, 0.5);
    await (await ribbonTool(page, 'Insert', 'Close text box editing')).click();
    await expect(band(page)).toHaveCount(1);
    await page.keyboard.type('Now ');
    expect((await saved(page, HEADER)).body).toBe('Now Top?');
});

test('a header\'s box is moved, resized and deleted by its border', async ({ page }) => {
    await boot(page);
    await open(page, withHeaderBox());
    const box = await enterHeader(page);
    /* From its own text, by the edge that lies over the text of the page. */
    await click(page, box, 0.5, 0.5);
    await pull(page, await on(page, box, 0.25, 1), 60, 40);
    await expect(handles(page)).toBeVisible();
    await expect(band(page)).toHaveCount(1);
    expect(await change(page, box)).toEqual({ x: 60, y: 40, w: 0, h: 0 });
    await undoButton(page).click();
    expect(await change(page, box)).toEqual({ x: 0, y: 0, w: 0, h: 0 });

    await page.locator('.image-handle--se').hover();
    const corner = await on(page, box, 1, 1);
    await pull(page, corner, 50, 30);
    const grown = await change(page, box);
    expect(grown).toMatchObject({ x: 0, y: 0 });
    expect(grown.w).toBeGreaterThan(20);

    await page.keyboard.press('Delete');
    expect(await boxes(page)).toEqual([]);
    expect(await saved(page, HEADER)).toMatchObject({ body: 'Top', boxes: [] });
});

test('a text box in a cell: put in, typed into, saved, opened again', async ({ page }) => {
    await boot(page);
    await newDocument(page);
    await pickTableSize(page, 2, 2);
    await page.keyboard.press('Tab');
    await page.keyboard.type('cell');
    await (await ribbonTool(page, 'Insert', 'Insert text box')).click();
    await page.keyboard.type('in the cell');
    const first = await saved(page);
    expect(first.boxes).toEqual(['in the cell']);
    expect(first.xml).toMatch(/<w:tc>(?:(?!<\/w:tc>).)*<w:txbxContent>/s);

    const file = await saveFile(page);
    await openFile(page, { name: 'cell.docx', mimeType: DOCX_MIME, buffer: file });
    await click(page, await theBox(page), 0.5, 0.6);
    await page.keyboard.press('Control+End');
    await page.keyboard.type(' again');
    const second = await saved(page);
    expect(second.boxes).toEqual(['in the cell again']);
    expect(second.body).toBe(first.body);

    /* In a table inside a table there is no place for it yet (#1100). */
    await page.keyboard.press('Escape');
    await page.keyboard.press('Escape');
    await pickTableSize(page, 2, 2);
    const insert = await ribbonTool(page, 'Insert', 'Insert text box');
    await expect(insert).toBeDisabled();
    await expect(insert).toHaveAttribute('title', /inside a table/);
});
