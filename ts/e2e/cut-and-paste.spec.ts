import { test, expect, type Locator, type Page } from '@playwright/test';
import { copyKeys, count, editorPage, pasteKeys, savedXml } from './helpers/clipboard';
import { documentXml, storedDocx, stylesXml } from './helpers/docx';
import { ribbonTool, settle } from './helpers/editor';
import { images, waitForImages } from './helpers/images';
import { REL, docxPackage, pictureRun, sectPr, type Rel } from './helpers/picture-docx';
import { openThroughFileMenu, partXml, saveThroughFileMenu } from './helpers/review';
import { openDocx } from './helpers/tables';

/* What is cut or copied arrives whole: the comment on the text (issue #1277),
 * the formatting of its own that text in a character style has (issue #1284),
 * what a "Text Wrapping" break clears (issue #1352), the link of a picture
 * whose file is not in the document (issue #1236). The real keyboard and the
 * system clipboard; what arrived is read from the saved document. */

test.use({ viewport: { width: 1280, height: 1400 } });

const run = (text: string, rpr = ''): string =>
    `<w:r>${rpr && `<w:rPr>${rpr}</w:rPr>`}<w:t xml:space="preserve">${text}</w:t></w:r>`;
const SECTION = '<w:sectPr><w:pgSz w:w="11906" w:h="16838"/></w:sectPr>';

const cards = (page: Page): Locator => page.locator('.nge-cm__card');

/** The text each comment of the document is on. */
async function commentedTexts(page: Page): Promise<string[]> {
    return page.evaluate(async () => {
        const w = window as any;
        const texts: string[] = [];
        for (const row of await w.__engineClient.commentsSnapshot()) {
            const place = { type: 'COMMENT', id: row.id };
            await w.__dispatch({ type: 'GO_TO_PLACE', place, select: true });
            const clip = await w.__dispatch({
                type: 'GET_SELECTION_AS_CLIPBOARD',
                include_docx: false,
            });
            texts.push(clip.plain as string);
        }
        return texts;
    });
}

test('a comment goes with the text that is cut and pasted, a copy gets one of its own (#1277)', async ({
    context,
}) => {
    const page = await editorPage(context, 'first and offer');
    await page.keyboard.press('Control+Shift+ArrowLeft');
    await settle(page);
    await (await ribbonTool(page, 'Review', 'New comment')).click();
    await page.getByPlaceholder('Comment text…').fill('Is that all?');
    await page.getByRole('button', { name: 'Comment', exact: true }).click();
    await expect(cards(page)).toHaveCount(1);

    const input = page.locator('textarea[data-nge-hidden-input]');
    await input.focus();
    await page.keyboard.press('Control+a');
    const cut = await copyKeys(page, 'offer', 'Control+x');
    for (const flavour of Object.values(cut)) {
        expect(flavour).not.toContain('Is that all');
        expect(flavour).not.toContain('data-nge-comment');
    }
    await settle(page);
    await page.keyboard.type('Before: ');
    await pasteKeys(page);
    await expect(cards(page)).toHaveCount(1);
    expect(await commentedTexts(page)).toEqual(['offer']);
    let xml = await savedXml(page);
    expect(xml).toMatch(/<w:commentRangeStart[^>]*>.*offer.*<w:commentRangeEnd/s);
    expect(count(xml, '<w:commentRangeStart ')).toBe(1);
    expect(count(xml, '<w:commentReference ')).toBe(1);

    /* Undone, it is back where it was. */
    await input.focus();
    for (let i = 0; i < 3; i++) await page.keyboard.press('Control+z');
    await settle(page);
    expect(await commentedTexts(page)).toEqual(['offer']);

    await input.focus();
    await page.keyboard.press('Control+a');
    await copyKeys(page, 'offer');
    await page.keyboard.press('Control+End');
    await page.keyboard.press('Enter');
    await pasteKeys(page);
    await expect(cards(page)).toHaveCount(2);
    expect(await commentedTexts(page)).toEqual(['offer', 'offer']);
    xml = await savedXml(page);
    expect(count(xml, '<w:commentRangeStart ')).toBe(2);
    expect(count(xml, '<w:commentReference ')).toBe(2);
});

test('text in a character style keeps its own superscript and spacing (#1284)', async ({
    context,
}) => {
    const page = await editorPage(context);
    const styles = stylesXml(
        '<w:style w:type="paragraph" w:default="1" w:styleId="Normal"><w:name w:val="Normal"/></w:style>' +
            '<w:style w:type="character" w:customStyle="1" w:styleId="Term"><w:name w:val="Term"/><w:rPr><w:b/></w:rPr></w:style>',
    );
    const term = '<w:rStyle w:val="Term"/>';
    const raised = run('two', `${term}<w:vertAlign w:val="superscript"/>`);
    const wide = run(' wide', `${term}<w:caps/><w:spacing w:val="60"/>`);
    const body = `<w:p>${run('x')}${raised}${wide}</w:p>${SECTION}`;
    await openDocx(page, 'term.docx', storedDocx(documentXml(body), styles));

    await page.locator('textarea[data-nge-hidden-input]').focus();
    await page.keyboard.press('Control+a');
    await copyKeys(page, 'two');
    await page.keyboard.press('Control+End');
    await page.keyboard.press('Enter');
    await pasteKeys(page);
    const xml = await savedXml(page);
    expect(count(xml, '<w:rStyle w:val="Term"/>')).toBe(4);
    expect(count(xml, '<w:vertAlign w:val="superscript"/>')).toBe(2);
    expect(count(xml, '<w:spacing w:val="60"/>')).toBe(2);
    expect(count(xml, '<w:caps/>')).toBe(2);
    /* What the style gives stays the style's. */
    expect(count(xml, '<w:b/>')).toBe(0);
});

test('a "Text Wrapping" break is one in the copy too, here and in another document (#1352)', async ({
    context,
}) => {
    const CLEARING = '<w:br w:type="textWrapping" w:clear="all"/>';
    const page = await editorPage(context);
    const body = `<w:p>${run('beside')}<w:r>${CLEARING}</w:r>${run('below')}<w:r><w:br/></w:r>${run('last')}</w:p>${SECTION}`;
    await openDocx(page, 'break.docx', storedDocx(documentXml(body)));

    await page.locator('textarea[data-nge-hidden-input]').focus();
    await page.keyboard.press('Control+a');
    const clip = await copyKeys(page, 'below');
    expect(clip['text/html']).toMatch(/<br[^>]* clear="all"/);
    await page.keyboard.press('Control+End');
    await page.keyboard.press('Enter');
    await pasteKeys(page);
    let xml = await savedXml(page);
    expect(count(xml, CLEARING)).toBe(2);
    expect(count(xml, '<w:br/>')).toBe(2);

    const other = await editorPage(context);
    await pasteKeys(other);
    xml = await savedXml(other);
    expect(count(xml, CLEARING)).toBe(1);
    expect(count(xml, '<w:br/>')).toBe(1);
});

test('a linked picture that is cut and pasted in its document keeps its link (#1236)', async ({
    context,
}) => {
    const ADDRESS = 'https://pictures.example/a/My%20photo.png';
    const page = await editorPage(context);
    const asked: string[] = [];
    page.on('request', (r) => {
        if (r.url().includes('.example')) asked.push(r.url());
    });
    const picture = pictureRun('rId5').replace('r:embed', 'r:link');
    const body =
        `<w:p>${run('Before ')}${picture}${run(' after')}</w:p>` +
        `<w:p>${run('The end. ')}</w:p>${sectPr(1440)}`;
    const docRels: Rel[] = [['rId5', `${REL}image`, ADDRESS, 'External']];
    await openThroughFileMenu(page, docxPackage({ body, docRels }));
    await waitForImages(page, 1);

    await page.locator('textarea[data-nge-hidden-input]').focus();
    await page.keyboard.press('Control+Home');
    await page.keyboard.press('Shift+End');
    const cut = await copyKeys(page, 'My photo.png', 'Control+x');
    for (const flavour of Object.values(cut)) expect(flavour).not.toContain('pictures.example');
    await expect.poll(async () => (await images(page)).length).toBe(0);
    await page.keyboard.press('Control+End');
    await pasteKeys(page);
    await waitForImages(page, 1);
    await expect(page.locator('[data-kinds~="paste-notes"]')).toHaveCount(0);

    const saved = await saveThroughFileMenu(page);
    const link = /The end\. Before .*<a:blip r:link="([^"]+)"\s*\/>.* after/s;
    const [, id] = partXml(saved, 'word/document.xml').match(link) ?? [];
    const rows = partXml(saved, 'word/_rels/document.xml.rels').match(/<Relationship [^>]*>/g)!;
    const row = rows.find((row) => row.includes(` Id="${id}"`));
    expect(row).toContain(`Target="${ADDRESS}" TargetMode="External"`);
    expect(asked).toEqual([]);
});
