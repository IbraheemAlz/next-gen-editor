import { test, expect, type Page } from '@playwright/test';
import { boot, openTab, ribbonTool, settle } from './helpers/editor';
import { INPUT, press } from './helpers/cells';
import { outline, paragraphProps, savedXml } from './helpers/outline';

/* Issue #294 - Enter at the end of a heading: the text behind it begins plain.
 * It took the heading's own alignment, spacing and colour along (Word for the
 * web and Google Docs do not, measured 2026-12-24). Real keys and toolbar, the
 * saved document. */

/** The paragraph `idx` as saved, without what names it for revisions. */
const saved = (xml: string, idx: number): string =>
    [...xml.matchAll(/<w:p[ >][\s\S]*?<\/w:p>/g)][idx]![0].replace(/ w:(?:rsid|paraId)\w*="\w*"/g, '');

/** A centred, red heading typed into the empty page. */
async function heading(page: Page, text: string): Promise<void> {
    await boot(page);
    await press(page, 'Control+a');
    await press(page, 'Delete');
    await press(page, 'Control+Alt+Digit1');
    await (await ribbonTool(page, 'Home', 'Align center')).click();
    await openTab(page, 'Home');
    await page.locator('.nge-color__trigger[aria-label="Text colour"]').click();
    await page.locator('.nge-color__popover .nge-color__cell[aria-label="#ff0000"]').click();
    await page.locator(INPUT).focus();
    await page.keyboard.type(text);
    await settle(page);
}

test('the text behind a centred, red heading begins plain', async ({ page }) => {
    await heading(page, 'Title');
    const before = await savedXml(page);
    expect(paragraphProps(before, 0)).toMatch(/Heading1[\s\S]*<w:jc w:val="center"\/>/);
    expect(saved(before, 0)).toContain('<w:color w:val="FF0000"/>');

    await press(page, 'Enter');
    await page.keyboard.type('plain words');
    await settle(page);
    const xml = await savedXml(page);
    expect(outline(xml)).toEqual(['Title', 'plain words']);
    expect(saved(xml, 0), 'the heading keeps its look').toBe(saved(before, 0));
    const next = saved(xml, 1);
    for (const gone of ['Heading1', '<w:jc', '<w:color', '<w:spacing', '<w:sz']) {
        expect(next, gone).not.toContain(gone);
    }
    /* And the toolbar says so. */
    await expect(await ribbonTool(page, 'Home', 'Align center')).toHaveAttribute('aria-pressed', 'false');
    /* The words, the paragraph: two steps back. */
    await press(page, 'Control+z');
    await press(page, 'Control+z');
    expect(await savedXml(page)).toBe(before);
});

test('behind a right-to-left heading the text goes on from the right', async ({ page }) => {
    await heading(page, 'عنوان');
    expect(paragraphProps(await savedXml(page), 0)).toContain('<w:bidi/>');
    await press(page, 'Enter');
    /* A Latin word: nothing but the heading can have said the direction. */
    await page.keyboard.type('plain');
    await settle(page);
    const props = paragraphProps(await savedXml(page), 1);
    expect(props).toContain('<w:bidi/>');
    expect(props).not.toContain('<w:jc');
});

test('Enter in the middle of a heading makes two headings', async ({ page }) => {
    await heading(page, 'Two words');
    await press(page, 'Control+ArrowLeft');
    await press(page, 'Enter');
    const xml = await savedXml(page);
    expect(outline(xml)).toEqual(['Two ', 'words']);
    for (const idx of [0, 1]) {
        expect(paragraphProps(xml, idx)).toMatch(/Heading1[\s\S]*<w:jc w:val="center"\/>/);
    }
});
