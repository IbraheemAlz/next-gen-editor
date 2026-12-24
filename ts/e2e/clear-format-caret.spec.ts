import { test, expect, type Page } from '@playwright/test';
import { boot, ribbonTool, settle } from './helpers/editor';
import { documentXml, storedDocx, stylesXml } from './helpers/docx';
import { press } from './helpers/cells';
import { paragraphProps, savedXml } from './helpers/outline';
import { block, caretRectAt, caretRectsAt, client, drag, openDocx, p } from './helpers/tables';

/* Issue #905 - Clear All Formatting and the Format Painter with nothing
 * selected. Word for the web (measured 2026-12-24): clearing resets the
 * paragraph and the one word the caret touches; the painter picks up the
 * paragraph too. Real clicks, the saved document. */

const run = (rpr: string, text: string): string =>
    `<w:r><w:rPr>${rpr}</w:rPr><w:t xml:space="preserve">${text}</w:t></w:r>`;

const STYLES = stylesXml(
    '<w:style w:type="paragraph" w:default="1" w:styleId="Normal"><w:name w:val="Normal"/></w:style>' +
        '<w:style w:type="paragraph" w:styleId="Heading1"><w:name w:val="heading 1"/><w:basedOn w:val="Normal"/>' +
        '<w:pPr><w:outlineLvl w:val="0"/></w:pPr><w:rPr><w:b/><w:sz w:val="40"/></w:rPr></w:style>',
);

async function open(page: Page): Promise<void> {
    await boot(page);
    const body =
        `<w:p><w:pPr><w:pStyle w:val="Heading1"/><w:jc w:val="center"/></w:pPr>${run('<w:i/>', 'one two three')}</w:p>` +
        p('plain words here');
    await openDocx(page, 'caret.docx', storedDocx(documentXml(body), STYLES));
    await settle(page);
}

/** A click between two letters of paragraph `idx`. */
async function clickAt(page: Page, idx: number, offset: number): Promise<void> {
    const caret = await caretRectAt(page, block(idx), offset);
    const to = await client(page, caret.x, caret.y + caret.h / 2);
    await page.mouse.click(to.x, to.y);
    await settle(page);
}

/** Every run of the paragraph `idx`: its text, and whether it says italic. */
const runs = (xml: string, idx: number): Array<[string, boolean]> =>
    [...[...xml.matchAll(/<w:p[ >][\s\S]*?<\/w:p>/g)][idx]![0].matchAll(/<w:r[ >][\s\S]*?<\/w:r>/g)].map(
        ([r]) => [r.replace(/<[^>]*>/g, ''), r.includes('<w:i/>')],
    );

test('Clear All Formatting at a bare caret resets the paragraph and that word', async ({ page }) => {
    await open(page);
    const before = await savedXml(page);
    await clickAt(page, 0, 5);
    await (await ribbonTool(page, 'Home', 'Clear all formatting')).click();
    const xml = await savedXml(page);
    expect(paragraphProps(xml, 0)).not.toMatch(/Heading1|<w:jc/);
    expect(runs(xml, 0)).toEqual([
        ['one ', true],
        ['two', false],
        [' three', true],
    ]);
    await press(page, 'Control+z');
    expect(await savedXml(page), 'one step').toBe(before);
});

test('the Format Painter picks up the paragraph from a bare caret', async ({ page }) => {
    await open(page);
    await clickAt(page, 0, 5);
    const painter = await ribbonTool(page, 'Home', 'Format Painter');
    await painter.click();
    await expect(painter).toHaveAttribute('aria-pressed', 'true');
    /* Painted over the whole line. */
    const [from, to] = await caretRectsAt(page, [
        { steps: block(1) },
        { steps: block(1), offset: 'plain words here'.length },
    ]);
    const middle = from!.y + from!.h / 2;
    await drag(page, { x: from!.x, y: middle }, { x: to!.x, y: middle });
    await expect(painter).toHaveAttribute('aria-pressed', 'false');
    await settle(page);
    const xml = await savedXml(page);
    expect(paragraphProps(xml, 1)).toMatch(/Heading1[\s\S]*<w:jc w:val="center"\/>/);
    expect(runs(xml, 1)).toEqual([['plain words here', true]]);
});
