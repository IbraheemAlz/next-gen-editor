import { test, expect, type Page } from '@playwright/test';
import { bandBox, pageCard } from './helpers/bands';
import { editorPage } from './helpers/clipboard';
import { readZipEntry } from './helpers/docx';
import { ribbonTool, settle } from './helpers/editor';
import { saveFile } from './helpers/files';
import { caretRectAt, drag, inCell, pickTableSize, type Step } from './helpers/tables';

/* Issue #904 — with one column of a header's table selected, the toolbar
 * formatted every cell between its two corners. */

/** The words of the cells that are centred in the saved header. */
async function centred(page: Page): Promise<string[]> {
    const xml = readZipEntry(new Uint8Array(await saveFile(page)), 'word/header1.xml');
    const paragraphs = xml.match(/<w:p[ >].*?<\/w:p>/gs) ?? [];
    return paragraphs
        .filter((p) => p.includes('<w:jc w:val="center"/>'))
        .map((p) => [...p.matchAll(/<w:t[^>]*>([^<]*)/g)].map((m) => m[1]).join(''));
}

test('the toolbar formats the cells selected in a header', async ({ context }) => {
    const page = await editorPage(context, 'the text');
    await page.evaluate(() => {
        (window as any).__engineClient.subscribe((e: any) => {
            if (e.type === 'SELECTION_CHANGED') (window as any).__caret = e.range?.end;
        });
    });
    const card = await pageCard(page, 0);
    await page.mouse.dblclick((card.left + card.right) / 2, card.top + 30);
    await bandBox(page, 0, false);
    await pickTableSize(page, 2, 3);
    await page.locator('textarea[data-nge-hidden-input]').focus();
    for (const [i, word] of ['a0', 'b0', 'a1', 'b1', 'a2', 'b2'].entries()) {
        if (i > 0) await page.keyboard.press('Tab');
        await page.keyboard.type(word);
    }
    await settle(page);
    /* Where the caret is: in the last cell. */
    const steps: Step[] = await page.evaluate(() => (window as any).__caret.path.steps);
    const table = steps.slice(0, 1);

    const from = await caretRectAt(page, inCell(table, 0, 0), 1);
    const to = await caretRectAt(page, inCell(table, 2, 0), 2);
    await drag(
        page,
        { x: from.x, y: from.y + from.h / 2 },
        { x: to.x, y: to.y + to.h / 2 },
    );
    await (await ribbonTool(page, 'Home', 'Align center')).click();
    await settle(page);
    expect(await centred(page)).toEqual(['a0', 'a1', 'a2']);

    /* One step takes it back. */
    await page.locator('textarea[data-nge-hidden-input]').focus();
    await page.keyboard.press('Control+z');
    await settle(page);
    expect(await centred(page)).toEqual([]);
});
