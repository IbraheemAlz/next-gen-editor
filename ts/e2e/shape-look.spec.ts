import { test, expect, type Page } from '@playwright/test';
import { docxOfDocumentXml } from '../src/harness/stored-zip';
import { boot, openTab, ribbonTool, settle } from './helpers/editor';
import { newDocument } from './helpers/files';
import type { Framed } from './helpers/framed-pictures';
import { images } from './helpers/images';
import { open } from './helpers/picture-places';
import { undoButton } from './helpers/picture-tools';
import { drawn, openLook, painted, pickLook } from './helpers/shape-look';
import { click, handles, saved, theBox } from './helpers/text-boxes';

/* Issue #1304 - Shape Fill, Shape Outline and the text margins of the Shape
 * tab. Real mouse and keys; evidence is the colour the worker painted
 * (`probePagePixels`), what the menus check, and the saved package. */

test.use({ viewport: { width: 1280, height: 1400 } });

/** An empty page with a text box that says "box", selected. */
async function withBox(page: Page): Promise<Framed> {
    await boot(page);
    await newDocument(page);
    await (await ribbonTool(page, 'Insert', 'Insert text box')).click();
    await page.keyboard.type('box');
    /* Escape leaves a box the page knows to be open. */
    await settle(page);
    await page.keyboard.press('Escape');
    await expect(handles(page)).toBeVisible();
    return theBox(page);
}

const checked = (page: Page) => page.getByRole('menuitemradio', { checked: true });

test('a text box is filled, and its words stay readable', async ({ page }) => {
    const box = await withBox(page);
    expect(await painted(page, box, 0.8, 0.8)).toBe('#ffffff');

    await pickLook(page, 'Shape Fill', 'Dark Blue');
    expect(await painted(page, box, 0.8, 0.8)).toBe('#002060');
    await expect(handles(page), 'it stays selected').toBeVisible();
    expect(drawn((await saved(page)).xml)).toContain(
        '<a:solidFill><a:srgbClr val="002060"/></a:solidFill>',
    );

    /* A new document has no theme to name: its colours are spelled out. */
    await openLook(page, 'Shape Fill');
    await expect(checked(page)).toHaveAccessibleName('Dark Blue');
    await page.keyboard.press('Escape');
    await pickLook(page, 'Shape Fill', /, Accent 2$/);
    expect(drawn((await saved(page)).xml)).toContain(
        '<a:solidFill><a:srgbClr val="E97132"/></a:solidFill>',
    );

    await pickLook(page, 'Shape Fill', 'No Fill');
    expect(await painted(page, box, 0.8, 0.8)).toBe('#ffffff');
    expect(drawn((await saved(page)).xml)).toContain('</a:prstGeom><a:noFill/>');
    await openLook(page, 'Shape Fill');
    await expect(checked(page)).toHaveAccessibleName('No Fill');
    await page.keyboard.press('Escape');

    /* One undo step each. */
    await undoButton(page).click();
    await undoButton(page).click();
    await settle(page);
    expect(await painted(page, box, 0.8, 0.8)).toBe('#002060');
    await undoButton(page).click();
    await settle(page);
    expect(await painted(page, box, 0.8, 0.8)).toBe('#ffffff');
    expect((await saved(page)).boxes).toEqual(['box']);
});

test('a colour of its own, typed in "More Fill Colors"', async ({ page }) => {
    const box = await withBox(page);
    await openLook(page, 'Shape Fill');
    await page.getByRole('menuitem', { name: 'More Fill Colors…' }).click();
    const dialog = page.getByRole('dialog', { name: 'Fill color' });
    await dialog.getByRole('textbox', { name: 'Hex' }).fill('#12a4b');
    await expect(dialog.getByRole('button', { name: 'OK' })).toBeDisabled();
    await dialog.getByRole('textbox', { name: 'Hex' }).fill('#12a4bc');
    await page.keyboard.press('Enter');
    await expect(dialog).toHaveCount(0);
    await settle(page);
    expect(await painted(page, box, 0.8, 0.8)).toBe('#12a4bc');
    /* The keys are the document's again. */
    await page.keyboard.press('Enter');
    await page.keyboard.type('2');
    expect((await saved(page)).boxes).toEqual(['box2']);
});

test('the outline: colour, weight, dashes, none', async ({ page }) => {
    const box = await withBox(page);
    await pickLook(page, 'Shape Outline', 'Red');
    await pickLook(page, 'Shape Outline', /^6 pt/, 'Weight');
    /* Six points along the left edge, half of them inside it. */
    expect(await painted(page, box, 0, 0.5, 2)).toBe('#ff0000');
    expect(drawn((await saved(page)).xml)).toMatch(/<a:ln\b[^>]* w="76200"/);

    await pickLook(page, 'Shape Outline', /^Dash$/, 'Dashes');
    expect(drawn((await saved(page)).xml)).toContain('<a:prstDash val="dash"/>');
    await openLook(page, 'Shape Outline');
    await expect(checked(page)).toHaveAccessibleName('Red');
    await page.getByRole('menuitem', { name: 'Weight', exact: true }).click();
    await expect(checked(page).nth(1)).toHaveAccessibleName(/^6 pt/);
    await page.keyboard.press('Escape');
    await page.keyboard.press('Escape');

    await pickLook(page, 'Shape Outline', 'No Outline');
    expect(await painted(page, box, 0, 0.5, 2)).toBe('#ffffff');
    expect(drawn((await saved(page)).xml)).toMatch(/<a:ln\b[^>]*><a:noFill\/>/);
});

test('the space beside the text, and a box as high as its text', async ({ page }) => {
    const before = await withBox(page);
    const box = page.getByRole('dialog', { name: 'Text margins' });
    /* A save closes it. */
    const openMargins = async (): Promise<void> => {
        await (await ribbonTool(page, 'Shape', 'Text Margins')).click();
        await expect(box).toBeVisible();
    };
    await openMargins();
    const left = box.getByRole('spinbutton', { name: 'Left text margin (inches)' });
    await expect(left).toHaveValue('0.1');
    await left.fill('0.5');
    await left.press('Enter');
    await settle(page);
    const inset = drawn((await saved(page)).xml);
    expect(inset).toContain('lIns="457200"');
    expect(inset).toContain('rIns="91440"');

    await openMargins();
    await expect(left).toHaveValue('0.5');
    const fit = box.getByRole('checkbox', { name: 'Resize shape to fit text' });
    await expect(fit).not.toBeChecked();
    await fit.click();
    await settle(page);
    await expect(fit).toBeChecked();
    const lower = await theBox(page);
    expect(lower.height_emu).toBeLessThan(before.height_emu / 2);
    expect(drawn((await saved(page)).xml)).toContain('<a:spAutoFit/>');

    /* Off again: it stays as high as it is. */
    await openMargins();
    await fit.click();
    await settle(page);
    await expect(fit).not.toBeChecked();
    expect((await theBox(page)).height_emu).toBe(lower.height_emu);
    expect(drawn((await saved(page)).xml)).toContain('<a:noAutofit/>');
});

/* A drawing in a run: a shape, or a group of two. */
const [W, H] = [1_828_800, 914_400];
const transform = (x: number, w: number, space = ''): string =>
    `<a:xfrm><a:off x="${x}" y="0"/><a:ext cx="${w}" cy="${H}"/>${space}</a:xfrm>`;
const shape = (x: number, w: number, preset = 'rect'): string =>
    `<wps:wsp><wps:cNvSpPr/><wps:spPr>${transform(x, w)}<a:prstGeom prst="${preset}"><a:avLst/>` +
    '</a:prstGeom><a:solidFill><a:srgbClr val="00B050"/></a:solidFill></wps:spPr>' +
    '<wps:bodyPr/></wps:wsp>';
const drawing = (id: number, content: string): string =>
    '<w:p><w:r><w:drawing><wp:inline distT="0" distB="0" distL="0" distR="0">' +
    `<wp:extent cx="${W}" cy="${H}"/><wp:docPr id="${id}" name="Object ${id}"/><a:graphic>` +
    `<a:graphicData uri="u">${content}</a:graphicData></a:graphic></wp:inline></w:drawing></w:r></w:p>`;
const PARTS =
    'xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main" ' +
    'xmlns:wp="http://schemas.openxmlformats.org/drawingml/2006/wordprocessingDrawing" ' +
    'xmlns:a="http://schemas.openxmlformats.org/drawingml/2006/main" ' +
    'xmlns:wpg="http://schemas.microsoft.com/office/word/2010/wordprocessingGroup" ' +
    'xmlns:wps="http://schemas.microsoft.com/office/word/2010/wordprocessingShape"';

test('a shape of a file is painted, a group says why it is not', async ({ page }) => {
    const group =
        '<wpg:wgp><wpg:cNvGrpSpPr/><wpg:grpSpPr>' +
        transform(0, W, `<a:chOff x="0" y="0"/><a:chExt cx="${W}" cy="${H}"/>`) +
        `</wpg:grpSpPr>${shape(0, W / 4)}${shape((3 * W) / 4, W / 4)}</wpg:wgp>`;
    const body = `${drawing(1, shape(0, W, 'ellipse'))}${drawing(2, group)}`;
    await boot(page);
    await open(
        page,
        docxOfDocumentXml(
            '<?xml version="1.0" encoding="UTF-8" standalone="yes"?>' +
                `<w:document ${PARTS}><w:body>${body}</w:body></w:document>`,
        ),
    );
    await expect.poll(async () => (await images(page)).length).toBe(2);
    const [ellipse, both] = ((await images(page)) as Framed[]).sort((a, b) => a.rect.y - b.rect.y);
    expect(await painted(page, ellipse!, 0.5, 0.5)).toBe('#00b050');

    await click(page, ellipse!, 0.5, 0.5);
    await pickLook(page, 'Shape Fill', 'Purple');
    expect(await painted(page, ellipse!, 0.5, 0.5)).toBe('#7030a0');
    /* Outside the ellipse the paper is seen. */
    expect(await painted(page, ellipse!, 0.02, 0.03)).toBe('#ffffff');
    await expect(await ribbonTool(page, 'Shape', 'Text Margins')).toBeDisabled();
    /* Nothing else in the file is said in another way. */
    expect((await saved(page)).xml).toContain(
        shape(0, W, 'ellipse').replace('00B050', '7030A0'),
    );

    await click(page, both!, 0.1, 0.5);
    await openTab(page, 'Shape');
    for (const name of ['Shape Fill', 'Shape Outline', 'Text Margins']) {
        const button = await ribbonTool(page, 'Shape', name);
        await expect(button).toBeDisabled();
        await expect(button).toHaveAttribute('title', /group/);
    }
});
