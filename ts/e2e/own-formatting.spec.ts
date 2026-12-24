import { test, expect, type Page } from '@playwright/test';
import { boot, ribbonTool, settle } from './helpers/editor';
import { documentXml, readZipEntry, storedDocx, stylesXml } from './helpers/docx';
import { openFile, saveFile } from './helpers/files';
import { DOCX_MIME, block, caretRectAt, client, openDocx, p } from './helpers/tables';

/* A paragraph says in the file what it says itself, not what its style gives
 * it (issues #217 / #1073), through the REAL shell: the ruler shows the tab
 * stops of the style, a stop dragged there and a colour taken away are all the
 * saved file gains, and an edited paragraph still follows its style. */

const STYLE =
    '<w:style w:type="paragraph" w:styleId="Columns"><w:name w:val="Columns"/><w:pPr>' +
    '<w:shd w:val="clear" w:color="auto" w:fill="FFFF00"/>' +
    '<w:tabs><w:tab w:val="center" w:pos="2880"/><w:tab w:val="right" w:leader="dot" w:pos="5760"/></w:tabs>' +
    '<w:spacing w:before="240" w:after="120"/><w:ind w:left="360"/></w:pPr></w:style>';
const OWN = '<w:pStyle w:val="Columns"/>';
const SOURCE = documentXml(
    p('Rent', OWN) + p('Water', OWN) + '<w:sectPr><w:pgSz w:w="11906" w:h="16838"/></w:sectPr>',
);

const stops = (page: Page) => page.locator('.nge-ruler__tab');

/** Opens the document, the caret in its first paragraph. */
async function openStyled(page: Page): Promise<void> {
    await boot(page);
    await openDocx(page, 'own.docx', storedDocx(SOURCE, stylesXml(STYLE)));
    const at = await caretRectAt(page, block(0), 2);
    const to = await client(page, at.x, at.y + at.h / 2);
    await page.mouse.click(to.x, to.y);
    await settle(page);
}

const savedDocument = async (page: Page): Promise<string> =>
    readZipEntry(await saveFile(page), 'word/document.xml');

test('a tab stop dragged beside those of the style', async ({ page }) => {
    await openStyled(page);
    await expect(stops(page)).toHaveCount(2);
    await expect(stops(page).nth(0)).toHaveAttribute('data-kind', 'Center');
    await expect(stops(page).nth(1)).toHaveAttribute('data-kind', 'Right');
    await expect(stops(page).nth(1)).toHaveAttribute('data-leader', 'true');

    const box = (await stops(page).nth(1).boundingBox())!;
    const [x, y] = [box.x + box.width / 2, box.y + box.height / 2];
    await page.mouse.move(x, y);
    await page.mouse.down();
    await page.mouse.move(x + 40, y, { steps: 5 });
    await page.mouse.up();
    await settle(page);
    await expect(stops(page)).toHaveCount(2);

    const saved = await savedDocument(page);
    const tabs =
        /<w:tabs><w:tab w:val="clear" w:pos="5760"\/><w:tab w:val="right" w:leader="dot" w:pos="(\d+)"\/><\/w:tabs>/;
    const pos = Number(tabs.exec(saved)?.[1]);
    expect(pos, saved).toBeGreaterThan(5760);
    expect(saved.replace(tabs, '')).toBe(SOURCE);
});

test('the colour of the style taken away, and the rest of it still followed', async ({ page }) => {
    await openStyled(page);
    await (await ribbonTool(page, 'Home', /^Paragraph shading colour/)).click();
    await page.getByText('No colour').click();
    await settle(page);
    const saved = await saveFile(page);
    const none = '<w:shd w:val="clear" w:color="auto" w:fill="auto"/>';
    expect(readZipEntry(saved, 'word/document.xml')).toBe(SOURCE.replace(OWN, OWN + none));

    /* The same file with another definition of the style: what the paragraph
       did not say itself comes from there. */
    const styles = stylesXml(STYLE.replace('w:pos="2880"', 'w:pos="1440"').replace('360', '1080'));
    const again = storedDocx(readZipEntry(saved, 'word/document.xml'), styles);
    await openFile(page, { name: 'again.docx', mimeType: DOCX_MIME, buffer: Buffer.from(again) });
    const first = await caretRectAt(page, block(0));
    const second = await caretRectAt(page, block(1));
    expect(Math.abs(first.x - second.x)).toBeLessThan(1);
    const to = await client(page, first.x, first.y + first.h / 2);
    await page.mouse.click(to.x, to.y);
    await settle(page);
    await expect(stops(page)).toHaveCount(2);
});
