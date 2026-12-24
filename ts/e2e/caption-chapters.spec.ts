import { expect, test, type Page } from '@playwright/test';
import { documentText, ribbonTool, settle } from './helpers/editor';
import { oneStep, open, para, sameAfterReopening, start } from './helpers/combo-pages';
import { savedXml } from './helpers/clipboard';
import { ar, Walk } from './helpers/interface-walk';
import { NS, REL, XML, docxPackage } from './helpers/picture-docx';

/* Issue #1035 - "Figure 2-1": a caption that counts in its chapter, through
 * References > Caption. Real clicks and keys. */

/** Headings of the first level, counted "1.", "2." as a thesis has them. */
const STYLES =
    `${XML}<w:styles ${NS}><w:style w:type="paragraph" w:default="1" w:styleId="Normal"><w:name w:val="Normal"/></w:style>` +
    '<w:style w:type="paragraph" w:styleId="Heading1"><w:name w:val="heading 1"/><w:basedOn w:val="Normal"/>' +
    '<w:next w:val="Normal"/><w:pPr><w:numPr><w:numId w:val="1"/></w:numPr><w:outlineLvl w:val="0"/></w:pPr></w:style></w:styles>';
const NUMBERING =
    `${XML}<w:numbering ${NS}><w:abstractNum w:abstractNumId="0"><w:multiLevelType w:val="multilevel"/>` +
    '<w:lvl w:ilvl="0"><w:start w:val="1"/><w:numFmt w:val="decimal"/><w:pStyle w:val="Heading1"/><w:lvlText w:val="%1."/><w:lvlJc w:val="left"/></w:lvl>' +
    '</w:abstractNum><w:num w:numId="1"><w:abstractNumId w:val="0"/></w:num></w:numbering>';

const heading = (text: string): string => para(text, '<w:pStyle w:val="Heading1"/>');

const thesis = (body: string): Uint8Array =>
    docxPackage({
        body: `${body}<w:sectPr><w:pgSz w:w="12240" w:h="15840"/><w:pgMar w:top="1440" w:right="1440" w:bottom="1440" w:left="1440" w:header="720" w:footer="720" w:gutter="0"/></w:sectPr>`,
        docRels: [
            ['rIdStyles', `${REL}styles`, 'styles.xml'],
            ['rIdNumbering', `${REL}numbering`, 'numbering.xml'],
        ],
        styles: STYLES,
        numbering: NUMBERING,
    });

const lines = async (page: Page) => (await documentText(page)).split('\n');

const dialog = (page: Page) => page.getByRole('dialog', { name: 'Caption' });
const preview = (page: Page) => dialog(page).locator('output');
const inChapter = (page: Page) => dialog(page).getByRole('checkbox', { name: 'Include chapter number' });

/** The caret at the start of line `n` of the page, with the keys. */
async function atLine(page: Page, n: number): Promise<void> {
    await page.locator('textarea').first().focus();
    await page.keyboard.press('Control+Home');
    for (let i = 0; i < n; i++) await page.keyboard.press('ArrowDown');
    await settle(page);
}

async function openDialog(page: Page): Promise<void> {
    await (await ribbonTool(page, 'References', 'Caption')).click();
    await expect(dialog(page)).toBeVisible();
}

async function finish(page: Page): Promise<void> {
    await dialog(page).getByRole('button', { name: 'Insert' }).click();
    await expect(dialog(page)).toBeHidden();
    await settle(page);
}

test('a caption counts in its chapter and follows it', async ({ page }) => {
    await start(page, thesis(heading('Intro') + para('one') + heading('Method') + para('two') + para('three')));
    await atLine(page, 3);
    await openDialog(page);
    await expect(preview(page)).toHaveText('Figure 1');
    await inChapter(page).check();
    await expect(preview(page)).toHaveText('Figure 2-1');
    await dialog(page).getByRole('combobox', { name: 'Separator' }).selectOption({ label: '. (period)' });
    await expect(preview(page)).toHaveText('Figure 2.1');
    await oneStep(page, () => finish(page), 'the caption');
    expect((await lines(page))[4]).toBe('Figure 2.1');

    /* The next one of the chapter, and the first one of the first chapter: the
     * choice of the last caption is still there. */
    await atLine(page, 5);
    await openDialog(page);
    await expect(inChapter(page)).toBeChecked();
    await expect(preview(page)).toHaveText('Figure 2.2');
    await finish(page);
    await atLine(page, 1);
    await openDialog(page);
    await expect(preview(page)).toHaveText('Figure 1.1');
    await finish(page);
    const all = ['Intro', 'one', 'Figure 1.1', 'Method', 'two', 'Figure 2.1', 'three', 'Figure 2.2'];
    expect(await lines(page)).toEqual(all);
    expect(await savedXml(page)).toMatch(/STYLEREF 1 \\s[\s\S]*SEQ Figure \\\* ARABIC \\s 1/);
    await sameAfterReopening(page);
    expect(await lines(page)).toEqual(all);

    /* A chapter more in front of all: F9 brings every number up to date. */
    await atLine(page, 0);
    await page.keyboard.press('Enter');
    await atLine(page, 0);
    await page.keyboard.type('Preface');
    await page.keyboard.press('F9');
    await settle(page);
    const now = await lines(page);
    expect(now.filter((line) => line.startsWith('Figure'))).toEqual(['Figure 2.1', 'Figure 3.1', 'Figure 3.2']);
});

test('a document without such a heading says so, and one without numbers too', async ({ page }) => {
    await start(page, thesis(para('text') + para('more')));
    await openDialog(page);
    await inChapter(page).check();
    await expect(dialog(page).getByText('There is no Heading 1 in the text to count from.')).toBeVisible();
    await expect(dialog(page).getByRole('button', { name: 'Insert' })).toBeDisabled();
    await inChapter(page).uncheck();
    await expect(preview(page)).toHaveText('Figure 1');
    await finish(page);
    expect(await lines(page)).toEqual(['text', 'Figure 1', 'more']);

    const plain = '<w:pStyle w:val="Heading1"/><w:numPr><w:numId w:val="0"/></w:numPr>';
    await open(page, thesis(para('Intro', plain) + para('text')));
    await atLine(page, 1);
    await openDialog(page);
    await inChapter(page).check();
    await expect(dialog(page).getByText(/Heading 1 has no number here/)).toBeVisible();
    await expect(preview(page)).toHaveText('Figure 0-1');
});

test('in Arabic all of it is Arabic, and nothing is cut off', async ({ page }) => {
    await page.addInitScript(() => localStorage.setItem('nge.language', 'ar'));
    await start(page, thesis(para('text') + para('more')));
    await page.locator('.nge-ribbon').getByRole('tab', { name: ar('References'), exact: true }).click();
    await page
        .getByRole('button', { name: ar('Caption'), exact: true })
        .filter({ visible: true })
        .click();
    const box = page.getByRole('dialog', { name: ar('Caption') });
    await box.getByRole('checkbox', { name: ar('Include chapter number') }).check();
    await expect(box.getByText(/لا يوجد في النص/)).toBeVisible();
    await expect(box.getByRole('combobox', { name: ar('Separator') })).toBeVisible();
    const walk = new Walk(page);
    await walk.look('a caption in its chapter');
    expect(walk.found).toEqual([]);
});
