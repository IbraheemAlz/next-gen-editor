import { test, expect, type Page } from '@playwright/test';
import { boot, documentText, ribbonTool, settle, styleTool } from './helpers/editor';
import { documentXml, storedDocx, stylesXml } from './helpers/docx';
import {
    decideAll,
    openThroughFileMenu,
    partXml,
    reviewRows,
    saveThroughFileMenu,
    setTracking,
} from './helpers/review';
import { block, caretRectAt, client, inCell, p, type Step } from './helpers/tables';

/* Issue #1070 - "Automatic", the first row of the text colour's menu: black or
 * white by what the text stands on, whatever colour it or its style had. */

const colour = (hex: string): string => `<w:rPr><w:color w:val="${hex}"/></w:rPr>`;
const RED_STYLE =
    '<w:style w:type="paragraph" w:default="1" w:styleId="Normal"><w:name w:val="Normal"/></w:style>' +
    '<w:style w:type="paragraph" w:styleId="Red"><w:name w:val="Red"/><w:basedOn w:val="Normal"/>' +
    `<w:qFormat/>${colour('FF0000')}</w:style>`;
/* A paragraph in the red style, and black text in a dark cell. */
const BODY =
    p('headline', '<w:pStyle w:val="Red"/>') +
    '<w:tbl><w:tblPr><w:tblW w:w="0" w:type="auto"/></w:tblPr><w:tblGrid><w:gridCol w:w="4000"/></w:tblGrid>' +
    '<w:tr><w:tc><w:tcPr><w:tcW w:w="4000" w:type="dxa"/>' +
    '<w:shd w:val="clear" w:color="auto" w:fill="1F3864"/></w:tcPr>' +
    `<w:p><w:r>${colour('000000')}<w:t>unseen</w:t></w:r></w:p></w:tc></w:tr></w:tbl>` +
    p('after');
const HEADLINE = block(0);
const CELL = inCell(block(1), 0, 0);

async function open(page: Page): Promise<void> {
    await boot(page);
    const docx = storedDocx(documentXml(BODY), stylesXml(RED_STYLE));
    await openThroughFileMenu(page, Buffer.from(docx));
    await expect.poll(() => documentText(page)).toContain('after');
    await settle(page);
}

/** The strongest ink of the text at `steps`: what stands furthest from the
 *  ground in the middle of its line. */
async function ink(page: Page, steps: Step[], letters: number): Promise<string> {
    const from = await caretRectAt(page, steps, 0);
    const to = await caretRectAt(page, steps, letters);
    const points = [];
    for (let y = from.y; y < from.y + from.h; y += 1) {
        for (let x = from.x; x < to.x; x += 1) points.push({ x, y });
    }
    const px: Array<number[] | null> = await page.evaluate(
        (pts) => (window as any).__engineClient.probePagePixels(0, pts),
        points,
    );
    const ground = px[0]!;
    /* On bare paper a glyph's box is see-through where it has no ink. */
    const far = (c: number[]) =>
        c[3]! < 200 ? 0 : [0, 1, 2].reduce((sum, i) => sum + Math.abs(c[i]! - ground[i]!), 0);
    const c = px.reduce((best, now) => (far(now!) > far(best!) ? now : best))!;
    const [r, g, b] = [c[0]!, c[1]!, c[2]!];
    if (r > 200 && g > 200 && b > 200) return 'white';
    if (r < 60 && g < 60 && b < 60) return 'black';
    return r > 200 && g < 60 && b < 60 ? 'red' : `rgb(${r}, ${g}, ${b})`;
}

/** A triple click: the whole paragraph. */
async function selectParagraph(page: Page, steps: Step[]): Promise<void> {
    const at = await caretRectAt(page, steps, 2);
    const spot = await client(page, at.x, at.y + at.h / 2);
    await page.mouse.click(spot.x, spot.y, { clickCount: 3 });
    await settle(page);
}

const colours = (page: Page) => page.getByRole('dialog', { name: 'Text colour' });

async function pickAutomatic(page: Page): Promise<void> {
    await (await ribbonTool(page, 'Home', 'Text colour')).click();
    await colours(page).getByRole('button', { name: 'Automatic' }).click();
    await expect(colours(page)).toHaveCount(0);
    await settle(page);
}

const xmlOf = async (page: Page, part = 'word/document.xml'): Promise<string> =>
    partXml(await saveThroughFileMenu(page), part);

test('"Automatic" shows text in a dark cell again, and takes off a style’s colour', async ({
    page,
}) => {
    await open(page);
    expect([await ink(page, HEADLINE, 8), await ink(page, CELL, 6)]).toEqual(['red', 'black']);

    await selectParagraph(page, CELL);
    await (await ribbonTool(page, 'Home', 'Text colour')).click();
    /* Black is the colour the text has: the swatch says so, the row does not. */
    const row = colours(page).getByRole('button', { name: 'Automatic' });
    await expect(row).toHaveAttribute('aria-pressed', 'false');
    await expect(
        colours(page).getByRole('radio', { name: 'Black, Text 1', exact: true }),
    ).toBeChecked();
    await row.click();
    await settle(page);
    expect(await ink(page, CELL, 6)).toBe('white');
    /* The document has the focus again, and its caret is white too. */
    await page.keyboard.press('End');
    await expect
        .poll(() =>
            page.evaluate(
                () => getComputedStyle(document.querySelector('.caret')!).backgroundColor,
            ),
        )
        .toBe('rgb(255, 255, 255)');

    await selectParagraph(page, HEADLINE);
    await pickAutomatic(page);
    expect(await ink(page, HEADLINE, 8)).toBe('black');
    await (await ribbonTool(page, 'Home', 'Text colour')).click();
    await expect(row).toHaveAttribute('aria-pressed', 'true');
    await page.keyboard.press('Escape');

    /* The file says it over the colour of a style, of the words and the mark
       of their paragraph, and shows it again after a reopen. In the cell no
       style says a colour: the black goes, nothing takes its place (#1199). */
    const saved = await saveThroughFileMenu(page);
    const xml = partXml(saved, 'word/document.xml');
    expect(xml.match(/<w:color w:val="auto"\/>/g)).toHaveLength(2);
    expect(xml).not.toContain('000000');
    await openThroughFileMenu(page, saved);
    await expect.poll(() => documentText(page)).toContain('unseen');
    expect([await ink(page, HEADLINE, 8), await ink(page, CELL, 6)]).toEqual(['black', 'white']);
});

test('it is one undo step, and a reviewer’s change is taken back exactly', async ({ page }) => {
    await open(page);
    const before = await xmlOf(page);
    await selectParagraph(page, HEADLINE);
    await pickAutomatic(page);
    await page.keyboard.press('Control+z');
    await settle(page);
    expect(await ink(page, HEADLINE, 8)).toBe('red');
    expect(await xmlOf(page)).toBe(before);

    await setTracking(page, true);
    await selectParagraph(page, HEADLINE);
    await pickAutomatic(page);
    await expect(reviewRows(page)).not.toHaveCount(0);
    expect(await ink(page, HEADLINE, 8)).toBe('black');
    await decideAll(page, 'Reject');
    expect(await ink(page, HEADLINE, 8)).toBe('red');
    expect(await xmlOf(page)).toBe(before);
});

test('a style can be made automatic', async ({ page }) => {
    await open(page);
    await selectParagraph(page, HEADLINE);
    await (await styleTool(page, 'Red', 'Edit style…')).click();
    const dialog = page.getByRole('dialog', { name: /Edit style/ });
    const colours = dialog.getByRole('group', { name: 'Text colour' });
    const automatic = colours.getByRole('button', { name: 'Automatic' });
    await automatic.click();
    await expect(automatic).toHaveAttribute('aria-pressed', 'true');
    await dialog.getByRole('button', { name: 'Apply' }).click();
    await expect(dialog).toHaveCount(0);
    await settle(page);
    expect(await ink(page, HEADLINE, 8)).toBe('black');
    const styles = await xmlOf(page, 'word/styles.xml');
    expect(styles).toContain('<w:color w:val="auto"/>');
    expect(styles).not.toContain('FF0000');
});
