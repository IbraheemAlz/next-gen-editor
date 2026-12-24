import { test, expect, type Page } from '@playwright/test';
import { storedDocx } from './helpers/docx';
import { boot, settle } from './helpers/editor';
import { saveFile } from './helpers/files';
import { open } from './helpers/picture-places';
import { undoButton } from './helpers/picture-tools';
import { change, click, handles, pull, saved, theBox } from './helpers/text-boxes';

/* Issue #163 — a box with Word's "Resize shape to fit text" is as high as its
 * text. Real keys and mouse; evidence is the frame the engine lists, the
 * handles on the page, the text below the box and the saved file. */

test.use({ viewport: { width: 1280, height: 1400 } });

const PARTS =
    'xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main" ' +
    'xmlns:wp="http://schemas.openxmlformats.org/drawingml/2006/wordprocessingDrawing" ' +
    'xmlns:a="http://schemas.openxmlformats.org/drawingml/2006/main" ' +
    'xmlns:wps="http://schemas.microsoft.com/office/word/2010/wordprocessingShape"';

/** One line of 20 pt in a box that says it is 100 pt high, 3 in wide; the text
 *  "below" stands under it. */
function fitted(): Uint8Array {
    const exact = '<w:pPr><w:spacing w:before="0" w:after="0" w:line="400" w:lineRule="exact"/></w:pPr>';
    const size = 'cx="2743200" cy="1270000"';
    const body =
        `<w:p>${exact}<w:r><w:drawing><wp:anchor distT="0" distB="0" distL="0" distR="0" ` +
        'simplePos="0" relativeHeight="2" behindDoc="0" locked="0" layoutInCell="1" ' +
        'allowOverlap="1"><wp:simplePos x="0" y="0"/><wp:positionH relativeFrom="column">' +
        '<wp:posOffset>0</wp:posOffset></wp:positionH><wp:positionV relativeFrom="paragraph">' +
        `<wp:posOffset>0</wp:posOffset></wp:positionV><wp:extent ${size}/><wp:wrapTopAndBottom/>` +
        '<wp:docPr id="1" name="Text Box 1"/><a:graphic><a:graphicData ' +
        'uri="http://schemas.microsoft.com/office/word/2010/wordprocessingShape"><wps:wsp>' +
        `<wps:cNvSpPr txBox="1"/><wps:spPr><a:xfrm><a:off x="0" y="0"/><a:ext ${size}/></a:xfrm>` +
        '<a:prstGeom prst="rect"><a:avLst/></a:prstGeom><a:ln w="12700"><a:solidFill>' +
        '<a:srgbClr val="000000"/></a:solidFill></a:ln></wps:spPr><wps:txbx><w:txbxContent>' +
        `<w:p>${exact}<w:r><w:t>one line of text in the box</w:t></w:r></w:p></w:txbxContent>` +
        '</wps:txbx><wps:bodyPr lIns="0" tIns="0" rIns="0" bIns="0"><a:spAutoFit/></wps:bodyPr>' +
        '</wps:wsp></a:graphicData></a:graphic></wp:anchor></w:drawing></w:r></w:p>' +
        `<w:p>${exact}<w:r><w:t>below</w:t></w:r></w:p>`;
    return storedDocx(
        '<?xml version="1.0" encoding="UTF-8" standalone="yes"?>' +
            `<w:document ${PARTS}><w:body>${body}</w:body></w:document>`,
    );
}

/** The box's height in points: its lines of 20 and the outline of 1. */
async function high(page: Page): Promise<number> {
    await settle(page);
    return Math.round((await theBox(page)).height_emu / 1270) / 10;
}

/** The handles stand where the engine says the box is. */
async function framed(page: Page): Promise<void> {
    const pt = await high(page);
    const frame = (await handles(page).boundingBox())!;
    expect(Math.abs(frame.height - (pt * 96) / 72)).toBeLessThan(2);
}

/** Where on the page the caret of the text below stands: the line moves with
 *  the box. */
async function lineBelow(page: Page): Promise<number> {
    const box = await theBox(page);
    /* On the box's border, then two steps out: the text around it. */
    await click(page, box, 0.25, 0);
    await page.keyboard.press('Escape');
    await page.keyboard.press('Control+End');
    await settle(page);
    const caret = (await page.locator('.caret').boundingBox())!;
    const paper = page.locator('.editor-page[data-page-index="0"] canvas').first();
    return caret.y - (await paper.boundingBox())!.y;
}

test('typing makes the box higher, deleting lower, and the text below goes along', async ({
    page,
}) => {
    await boot(page);
    await open(page, fitted());
    expect(await high(page), 'as the file says').toBe(100);

    await click(page, await theBox(page), 0.5, 0.1);
    await page.keyboard.press('End');
    await page.keyboard.type('!');
    expect(await high(page), 'as its one line').toBe(21);
    const one = await lineBelow(page);

    await click(page, await theBox(page), 0.5, 0.5);
    await page.keyboard.press('End');
    for (let i = 0; i < 3; i++) {
        await page.keyboard.press('Enter');
        await page.keyboard.type('more');
    }
    expect(await high(page)).toBe(81);
    expect(Math.round((await lineBelow(page)) - one)).toBe(80);
    expect((await saved(page)).xml).toContain(`cy="${81 * 12700}"`);

    await click(page, await theBox(page), 0.5, 0.9);
    await page.keyboard.press('End');
    for (let i = 0; i < 5; i++) await page.keyboard.press('Backspace');
    expect(await high(page)).toBe(61);
    await page.keyboard.press('Control+z');
    expect(await high(page)).toBe(81);
    expect(Math.round((await lineBelow(page)) - one)).toBe(80);

    await open(page, await saveFile(page));
    await expect.poll(() => high(page)).toBe(81);
    expect(Math.round((await lineBelow(page)) - one)).toBe(80);
});

test('its width is the hand’s, its height the text’s', async ({ page }) => {
    await boot(page);
    await open(page, fitted());
    const box = await theBox(page);
    await click(page, box, 0.25, 0);
    const middle = async (side: string) => {
        const h = (await page.locator(`.image-handle--${side}`).boundingBox())!;
        return { x: h.x + h.width / 2, y: h.y + h.height / 2 };
    };

    /* Pulled at the bottom, it goes to its text, and stays there. */
    await pull(page, await middle('s'), 0, 60);
    expect(await high(page)).toBe(21);
    await framed(page);
    await pull(page, await middle('s'), 0, 40);
    expect(await high(page)).toBe(21);
    await framed(page);

    /* Half as wide: the line breaks. */
    await pull(page, await middle('e'), -168, 0);
    expect((await change(page, box)).w).toBe(-168);
    expect(await high(page)).toBe(41);
    await framed(page);

    /* Two steps, not three. */
    await undoButton(page).click();
    expect(await high(page)).toBe(21);
    await undoButton(page).click();
    expect(await high(page)).toBe(100);
    await expect(undoButton(page)).toBeDisabled();
    await framed(page);
});
