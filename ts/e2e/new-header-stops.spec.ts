import { test, expect, type Page } from '@playwright/test';
import { readZipEntry } from './helpers/docx';
import { boot, ribbonTool, settle } from './helpers/editor';
import { newDocument, saveFile } from './helpers/files';

/* Found by walking: the header of a new A4 document had the tab stops of a
 * Letter page. What stands behind the first Tab was 3 mm beside the middle, and
 * Word set what stands behind the second one 6 mm into the margin. */

const middle = async (page: Page, selector: string): Promise<number> => {
    const box = (await page.locator(selector).first().boundingBox())!;
    return box.x + box.width / 2;
};

test('the tab stops of a new header are the middle and the end of its page', async ({ page }) => {
    await boot(page);
    await newDocument(page);
    await (await ribbonTool(page, 'Insert', 'Edit header')).click();
    await settle(page);
    await page.keyboard.type('Sunrise Supplies\tContract 4711\tPage 1');
    await settle(page);
    const page1 = await middle(page, '.editor-page');
    const stop = await middle(page, '.nge-ruler__tab[data-kind="Center"]');
    expect(Math.abs(stop - page1), 'px beside the middle of the page').toBeLessThan(1);

    const styles = readZipEntry(await saveFile(page), 'word/styles.xml');
    const header = /<w:style [^>]*w:styleId="Header".*?<\/w:style>/s.exec(styles)![0];
    const stops = [...header.matchAll(/<w:tab [^>]*w:pos="(\d+)"/g)].map((m) => Number(m[1]));
    expect(stops, 'A4 between margins of an inch').toEqual([4513, 9026]);
});
