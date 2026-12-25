import { test, expect, type Page } from '@playwright/test';
import { copyKeys, editorPage, pasteKeys, savedXml } from './helpers/clipboard';
import { documentXml, storedDocx, stylesXml } from './helpers/docx';
import { settle } from './helpers/editor';
import { caretRectAt, client, inCell, openDocx, p, tbl, type Step } from './helpers/tables';

/* Issue #836 — the bold white header row of a table style is one in a
 * document that did not know the style too, and stays the style's in both: the
 * style goes along with the table (issue #1301). */

const TABLE: Step[] = [{ kind: 'BLOCK', idx: 0 }];

const STYLES = stylesXml(
    '<w:style w:type="table" w:default="1" w:styleId="TableNormal"><w:name w:val="Normal Table"/></w:style>' +
        '<w:style w:type="table" w:styleId="Dark"><w:name w:val="Dark header"/><w:basedOn w:val="TableNormal"/>' +
        '<w:tblStylePr w:type="firstRow"><w:rPr><w:b/><w:bCs/><w:color w:val="FFFFFF"/></w:rPr>' +
        '<w:tcPr><w:shd w:val="clear" w:color="auto" w:fill="4472C4"/></w:tcPr></w:tblStylePr></w:style>',
);

const DOCUMENT = documentXml(
    tbl(
        [2400, 2400],
        [
            [p('Region'), p('Total')],
            [p('North'), p('10')],
        ],
    )
        .replace(
            '<w:tbl>',
            '<w:tbl><w:tblPr><w:tblStyle w:val="Dark"/><w:tblW w:w="0" w:type="auto"/>' +
                '<w:tblLook w:val="0020" w:firstRow="1"/></w:tblPr>',
        )
        .replace(
            /<w:r>(?=<w:t[^>]*>Total)/,
            '<w:r><w:rPr><w:b w:val="0"/><w:bCs w:val="0"/></w:rPr>',
        ) + p('end'),
);

const bold = (page: Page) => page.locator('.nge-tfmt__btn--bold');

async function clickCell(page: Page, row: number, col: number): Promise<void> {
    const r = await caretRectAt(page, inCell(TABLE, row, col), 2);
    const at = await client(page, r.x, r.y + r.h / 2);
    await page.mouse.click(at.x, at.y);
    await settle(page);
}

test('the header text of a copied table keeps its look in another document', async ({ context }) => {
    test.setTimeout(90_000);
    const a = await editorPage(context);
    await openDocx(a, 'styled.docx', storedDocx(DOCUMENT, STYLES));
    await clickCell(a, 0, 0);
    await expect(bold(a)).toHaveAttribute('aria-pressed', 'true');
    await a.keyboard.press('Control+a');
    const copied = await copyKeys(a, 'Region');
    expect(copied['text/html']).toMatch(/color:\s*(#ffffff|rgb\(255, 255, 255\))/i);

    const b = await editorPage(context);
    await pasteKeys(b);
    await clickCell(b, 0, 0);
    await expect(bold(b)).toHaveAttribute('aria-pressed', 'true');
    /* The word that says it is not bold still is not. */
    await clickCell(b, 0, 1);
    await expect(bold(b)).toHaveAttribute('aria-pressed', 'false');
    await clickCell(b, 1, 0);
    await expect(bold(b)).toHaveAttribute('aria-pressed', 'false');
    const xml = await savedXml(b);
    expect(xml.split('<w:tblStyle w:val="Dark"/>').length - 1).toBe(1);
    expect(xml).not.toMatch(/<w:b\/>|FFFFFF/);
    const styles = await savedXml(b, 'word/styles.xml');
    const dark = styles.match(/<w:style (?:(?!<\/w:style>).)*"Dark header".*?<\/w:style>/s)?.[0];
    expect(dark, styles).toBeDefined();
    for (const look of ['w:type="firstRow"', '<w:b/>', 'w:val="FFFFFF"', 'w:fill="4472C4"']) {
        expect(dark).toContain(look);
    }

    /* Back into its own document: the style says it, the text does not. */
    await a.bringToFront();
    await a.locator('textarea').first().focus();
    await a.keyboard.press('Control+End');
    await pasteKeys(a);
    const own = await savedXml(a);
    expect(own.split('w:val="Dark"').length - 1).toBe(2);
    expect(own).not.toContain('<w:b/>');
    expect(own).not.toContain('FFFFFF');
});
