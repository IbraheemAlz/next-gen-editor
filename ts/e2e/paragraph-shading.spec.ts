import { test, expect, type Page } from '@playwright/test';
import { documentXml, readZipEntry, storedDocx, stylesXml } from './helpers/docx';
import { boot, ribbonTool, settle } from './helpers/editor';
import { saveFile } from './helpers/files';
import { openDocx, p } from './helpers/tables';

/* Issue #1146 - "No colour" on a line that its style shades: it has none from
 * then on, in the saved file and when that is opened again. */

const STYLES = stylesXml(
    '<w:style w:type="paragraph" w:default="1" w:styleId="Normal"><w:name w:val="Normal"/></w:style>' +
        '<w:style w:type="paragraph" w:styleId="Note"><w:name w:val="Note"/><w:basedOn w:val="Normal"/>' +
        '<w:pPr><w:shd w:val="clear" w:color="auto" w:fill="FFF2CC"/></w:pPr></w:style>',
);
const NOTE = '<w:pStyle w:val="Note"/>';
const fill = (color: string): string => `<w:shd w:val="clear" w:color="auto" w:fill="${color}"/>`;

async function keys(page: Page, ...pressed: string[]): Promise<void> {
    await page.locator('textarea[data-nge-hidden-input]').focus();
    for (const key of pressed) await page.keyboard.press(key);
    await settle(page);
}

/** A press in the palette of the paragraph's colour. */
async function pick(page: Page, what: { role: 'button' | 'radio'; name: string }): Promise<void> {
    await (await ribbonTool(page, 'Home', 'Paragraph shading colour')).click();
    const palette = page.getByRole('dialog', { name: 'Paragraph shading colour' });
    await palette.getByRole(what.role, { name: what.name, exact: true }).click();
    await expect(palette).toHaveCount(0);
    await settle(page);
}

const NONE = { role: 'button', name: 'No colour' } as const;
const RED = { role: 'radio', name: 'Red' } as const;

/** The saved `<w:pPr>` of every paragraph, '' for none, and the file. */
async function saved(page: Page): Promise<{ file: Uint8Array; props: string[] }> {
    const file = new Uint8Array(await saveFile(page));
    const xml = readZipEntry(file, 'word/document.xml');
    const paragraphs = xml.match(/<w:p[ >][\s\S]*?<\/w:p>/g) ?? [];
    return { file, props: paragraphs.map((of) => /<w:pPr>([\s\S]*?)<\/w:pPr>/.exec(of)?.[1] ?? '') };
}

test('"No colour" lasts over the shading of the style, also after the file is opened again (#1146)', async ({
    page,
}) => {
    await boot(page);
    await openDocx(page, 'note.docx', storedDocx(documentXml(p('words') + p('a note', NOTE)), STYLES));
    await keys(page, 'Control+End');
    await pick(page, NONE);
    const { file, props } = await saved(page);
    expect(props).toEqual(['', NOTE + fill('auto')]);

    await openDocx(page, 'again.docx', file);
    expect((await saved(page)).props).toEqual(props);
    /* A colour of its own and none again: as before. */
    await keys(page, 'Control+End');
    await pick(page, RED);
    expect((await saved(page)).props).toEqual(['', NOTE + fill('FF0000')]);
    await pick(page, NONE);
    expect((await saved(page)).props).toEqual(props);
    /* Where no style shades the line it leaves nothing behind (#1199). */
    await keys(page, 'Control+Home');
    await pick(page, RED);
    expect((await saved(page)).props).toEqual([fill('FF0000'), props[1]]);
    await pick(page, NONE);
    expect((await saved(page)).props).toEqual(props);
});
