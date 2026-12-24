import { expect, test, type Page } from '@playwright/test';
import { documentText, openTab, ribbonTool, settle } from './helpers/editor';
import {
    documentXmlOf,
    keys,
    oneStep,
    pages,
    para,
    sameAfterReopening,
    start,
    type,
} from './helpers/combo-pages';
import { ar, Walk } from './helpers/interface-walk';
import { NS, REL, XML, docxPackage } from './helpers/picture-docx';

/* Issue #1194 - "2-14": the number of the chapter in front of the page's own,
 * through Insert > Page Numbers > Page Number Settings. Real clicks and keys;
 * what the pages show is read from the exported PDF. */

/** Headings of the first level, counted "1.", "2." as a thesis has them. */
const STYLES =
    `${XML}<w:styles ${NS}><w:style w:type="paragraph" w:default="1" w:styleId="Normal"><w:name w:val="Normal"/></w:style>` +
    '<w:style w:type="paragraph" w:styleId="Heading1"><w:name w:val="heading 1"/><w:basedOn w:val="Normal"/>' +
    '<w:next w:val="Normal"/><w:pPr><w:pageBreakBefore/><w:numPr><w:numId w:val="1"/></w:numPr><w:outlineLvl w:val="0"/></w:pPr></w:style></w:styles>';
const NUMBERING =
    `${XML}<w:numbering ${NS}><w:abstractNum w:abstractNumId="0"><w:multiLevelType w:val="multilevel"/>` +
    '<w:lvl w:ilvl="0"><w:start w:val="1"/><w:numFmt w:val="decimal"/><w:pStyle w:val="Heading1"/><w:lvlText w:val="%1."/><w:lvlJc w:val="left"/></w:lvl>' +
    '</w:abstractNum><w:num w:numId="1"><w:abstractNumId w:val="0"/></w:num></w:numbering>';

const heading = (text: string): string => para(text, '<w:pStyle w:val="Heading1"/>');
const nextPage = '<w:p><w:r><w:br w:type="page"/></w:r></w:p>';

/** A cover, a chapter of two pages, and a second one. */
const thesis = (numbering = ''): Uint8Array =>
    docxPackage({
        body:
            `${para('Cover')}${heading('Intro')}${para('one')}${nextPage}${para('two')}${heading('Method')}${para('three')}` +
            '<w:sectPr><w:pgSz w:w="12240" w:h="15840"/><w:pgMar w:top="1440" w:right="1440" w:bottom="1440" w:left="1440" w:header="720" w:footer="720" w:gutter="0"/>' +
            `${numbering}</w:sectPr>`,
        docRels: [
            ['rIdStyles', `${REL}styles`, 'styles.xml'],
            ['rIdNumbering', `${REL}numbering`, 'numbering.xml'],
        ],
        styles: STYLES,
        numbering: NUMBERING,
    });

const settings = (page: Page) => page.getByRole('dialog', { name: 'Page Number Settings' });
const inChapter = (page: Page) => settings(page).getByRole('checkbox', { name: 'Include chapter number' });
const startsWith = (page: Page) => settings(page).getByRole('combobox', { name: 'Chapter starts with' });
const separator = (page: Page) => settings(page).getByRole('combobox', { name: 'Separator' });

async function ok(page: Page): Promise<void> {
    await settings(page).getByRole('button', { name: 'OK' }).click();
    await expect(settings(page)).toBeHidden();
    await settle(page);
}

/** Insert > Page Numbers > `item`: a place is a picture with a name. */
async function pageNumbers(page: Page, item: string): Promise<void> {
    await openTab(page, 'Insert');
    await page.getByRole('button', { name: /^Page Numbers/ }).click();
    const menu = page.getByRole('menu', { name: /Page Numbers/ });
    await menu.getByRole('menuitem', { name: item, exact: true }).click();
    await settle(page);
}

/** What stands in the footer of every page, its last line. */
const numbers = async (page: Page): Promise<string[]> =>
    (await pages(page)).map((text) => text.split('|').at(-1)!);

test('a thesis counts its pages by chapter, and they follow it by themselves', async ({ page }) => {
    await start(page, thesis());
    await pageNumbers(page, 'Footer, center');
    expect(await numbers(page)).toEqual(['1', '2', '3', '4']);

    await pageNumbers(page, 'Page Number Settings...');
    await expect(inChapter(page)).not.toBeChecked();
    await expect(separator(page)).toHaveCount(0);
    await inChapter(page).check();
    await expect(startsWith(page).locator('option:checked')).toHaveText('Heading 1');
    await expect(settings(page).getByText(/^The number of the last Heading 1 goes in front/)).toBeVisible();
    await oneStep(page, () => ok(page), 'the chapter');
    /* The cover is in front of the first chapter. */
    expect(await numbers(page)).toEqual(['1', '1-2', '1-3', '2-4']);

    /* It opens on what the section has. */
    await pageNumbers(page, 'Page Number Settings...');
    await expect(inChapter(page)).toBeChecked();
    await expect(separator(page).locator('option:checked')).toHaveText('- (hyphen)');
    await separator(page).selectOption({ label: '. (period)' });
    await ok(page);
    expect(await numbers(page)).toEqual(['1', '1.2', '1.3', '2.4']);
    expect(await documentXmlOf(page)).toContain('<w:pgNumType w:chapStyle="1" w:chapSep="period"/>');
    await sameAfterReopening(page);

    /* A chapter more in front of all: no F9 for the pages. */
    await keys(page, 'Control+Home', 'End', 'Enter');
    await type(page, 'Preface');
    await keys(page, 'Control+Alt+1');
    expect(await numbers(page)).toEqual(['1', '1.2', '2.3', '2.4', '3.5']);
    await keys(page, 'Control+z');
    expect(await numbers(page)).toEqual(['1', '1.2', '1.3', '2.4']);

    await pageNumbers(page, 'Page Number Settings...');
    await inChapter(page).uncheck();
    await expect(separator(page)).toHaveCount(0);
    await oneStep(page, () => ok(page), 'without the chapter');
    expect(await numbers(page)).toEqual(['1', '2', '3', '4']);
});

test('the contents lead to the pages by the same numbers', async ({ page }) => {
    await start(page, thesis('<w:pgNumType w:chapStyle="1" w:chapSep="colon"/>'));
    await keys(page, 'Control+Home');
    await (await ribbonTool(page, 'References', 'Table of Contents')).click();
    await settle(page);
    await keys(page, 'F9');
    const contents = (await documentText(page)).split('\n').filter((line) => line.includes('\t'));
    expect(contents.map((line) => line.split('\t').at(-1))).toEqual(['1:2', '2:4']);
});

test('in Arabic all of it is Arabic, and nothing is cut off', async ({ page }) => {
    await page.addInitScript(() => localStorage.setItem('nge.language', 'ar'));
    await start(page, thesis());
    await page.locator('.nge-ribbon').getByRole('tab', { name: ar('Insert'), exact: true }).click();
    await page
        .getByRole('button', { name: ar('Page Numbers') })
        .filter({ visible: true })
        .first()
        .click();
    await page.getByRole('menuitem', { name: ar('Page Number Settings...'), exact: true }).click();
    const box = page.getByRole('dialog', { name: ar('Page Number Settings') });
    await box.getByRole('checkbox', { name: ar('Include chapter number') }).check();
    await expect(box.getByRole('combobox', { name: ar('Chapter starts with') })).toBeVisible();
    await expect(box.getByRole('combobox', { name: ar('Separator') })).toBeVisible();
    await expect(box.getByText(/يوضع رقم آخر/)).toBeVisible();
    const walk = new Walk(page);
    await walk.look('page numbers with their chapter');
    expect(walk.found).toEqual([]);
});
