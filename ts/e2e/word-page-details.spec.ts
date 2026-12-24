import { test, expect, type Page } from '@playwright/test';
import { boot, documentText, ribbonTool, settle, styleTool } from './helpers/editor';
import { bandBox, pageCard } from './helpers/bands';
import { documentXml, readZipEntry, storedDocx, stylesXml } from './helpers/docx';
import { saveThroughFileMenu } from './helpers/review';
import { openDocx, p } from './helpers/tables';

/* What a paragraph and a section say about the page, as Word prints and saves
 * them, through the REAL shell (files come and go through the File menu, every
 * input under test is a key press or a click):
 *
 * - #840: a paragraph's own `<w:widowControl w:val="0"/>` lets one line of it
 *   stand alone at the bottom of a page.
 * - #841: a letter typed into a paragraph whose STYLE was edited is all the
 *   saved paragraph gains; the style's new values stay in `styles.xml`.
 * - #872: under an exact margin (`<w:pgMar w:top>` below zero) the text does
 *   not move for a header taller than the margin; Page Setup keeps it exact. */

const INPUT = 'textarea[data-nge-hidden-input]';

/** 11 pt Liberation Sans, no paragraph spacing: 51 lines to a Letter page. */
const DEFAULTS =
    '<w:docDefaults><w:rPrDefault><w:rPr>' +
    '<w:rFonts w:ascii="Liberation Sans" w:hAnsi="Liberation Sans"/><w:sz w:val="22"/>' +
    '</w:rPr></w:rPrDefault></w:docDefaults>';

/** A Letter section with 1 in margins, the top one as given (twips). */
const letter = (top = 1440): string =>
    '<w:sectPr><w:pgSz w:w="12240" w:h="15840"/>' +
    `<w:pgMar w:top="${top}" w:right="1440" w:bottom="1440" w:left="1440" ` +
    'w:header="720" w:footer="720" w:gutter="0"/></w:sectPr>';

/** The caret's page and its top on that page, CSS px. */
async function caret(page: Page): Promise<{ page: string; top: number }> {
    await settle(page);
    await expect(page.locator('.caret')).toHaveCount(1);
    return page.evaluate(() => {
        const el = document.querySelector('.caret')!;
        const card = el.closest<HTMLElement>('.editor-page')!;
        return {
            page: card.dataset.pageIndex!,
            top: el.getBoundingClientRect().top - card.getBoundingClientRect().top,
        };
    });
}

async function open(page: Page, body: string, last: string, styles = DEFAULTS): Promise<void> {
    await boot(page);
    await openDocx(page, 'page.docx', storedDocx(documentXml(body), stylesXml(styles)));
    await expect.poll(() => documentText(page), { timeout: 15_000 }).toContain(last);
    await page.locator(INPUT).focus();
}

for (const alone of [true, false]) {
    test(`#840: widow control ${alone ? 'off in the paragraph leaves its first line alone' : 'on (Word\'s default) moves it whole'}`, async ({
        page,
    }) => {
        /* Fifty lines, then a paragraph of three (soft line breaks): one line of
           it fits on page 1. */
        const own = alone ? '<w:pPr><w:widowControl w:val="0"/></w:pPr>' : '';
        const three = `<w:p>${own}<w:r><w:t>first</w:t><w:br/><w:t>second</w:t><w:br/><w:t>third</w:t></w:r></w:p>`;
        const filler = Array.from({ length: 50 }, (_, i) => p(`Line ${i + 1}`)).join('');
        await open(page, filler + three + letter(), 'third');
        await page.keyboard.press('ControlOrMeta+End');
        expect((await caret(page)).page, 'the third line').toBe('1');
        await page.keyboard.press('ArrowUp');
        expect((await caret(page)).page, 'the second line').toBe('1');
        await page.keyboard.press('ArrowUp');
        expect((await caret(page)).page, 'the first line').toBe(alone ? '0' : '1');
        /* Its last line alone at the top of the page: two lines on page 1 fit
           once a line above is gone. */
        await page.keyboard.press('ControlOrMeta+Home');
        await page.keyboard.press('Shift+ArrowDown');
        await page.keyboard.press('Delete');
        await page.keyboard.press('ControlOrMeta+End');
        expect((await caret(page)).page, 'the third line, one line less').toBe('1');
        await page.keyboard.press('ArrowUp');
        expect((await caret(page)).page, 'the second line, one line less').toBe(alone ? '0' : '1');
    });
}

test('#841: a letter typed after a style edit is all the saved paragraph gains', async ({
    page,
}) => {
    const styles =
        DEFAULTS +
        '<w:style w:type="paragraph" w:default="1" w:styleId="Normal"><w:name w:val="Normal"/><w:qFormat/></w:style>' +
        '<w:style w:type="paragraph" w:styleId="Heading1"><w:name w:val="heading 1"/><w:basedOn w:val="Normal"/>' +
        '<w:uiPriority w:val="9"/><w:qFormat/><w:pPr><w:spacing w:before="240"/></w:pPr></w:style>';
    const heading = (text: string): string =>
        `<w:p><w:pPr><w:pStyle w:val="Heading1"/><w:keepNext/></w:pPr><w:r><w:t>${text}</w:t></w:r></w:p>`;
    const body = (text: string): string => heading(text) + p('Body text.') + letter();
    await open(page, body('Chapter'), 'Body text.', styles);
    await page.keyboard.press('ControlOrMeta+Home');

    /* Heading 1: 42.5 pt before, centred. */
    await (await styleTool(page, 'Heading 1', 'Edit style…')).click();
    const dialog = page.getByRole('dialog');
    const above = dialog.getByLabel('Before', { exact: true });
    await expect(above).toHaveValue('12');
    await above.click({ clickCount: 3 });
    await page.keyboard.type('42.5');
    await dialog.getByLabel('Alignment').selectOption('Center');
    await dialog.getByRole('button', { name: 'Apply' }).click();
    await expect(dialog).toBeHidden();
    await settle(page);

    /* The heading shows the style's new look, and takes a letter. */
    await expect(page.getByRole('button', { name: 'Align center' }).first()).toHaveAttribute(
        'aria-pressed',
        'true',
    );
    await page.locator(INPUT).focus();
    await page.keyboard.press('ControlOrMeta+Home');
    await page.keyboard.press('End');
    await page.keyboard.type('s');
    await settle(page);
    const saved = await saveThroughFileMenu(page);
    const xml = readZipEntry(saved, 'word/document.xml');
    expect(xml).toContain(heading('Chapters'));
    expect(xml).toBe(documentXml(body('Chapters')));
    const style = readZipEntry(saved, 'word/styles.xml');
    expect(style).toContain('w:before="850"');
    expect(style).toContain('<w:jc w:val="center"/>');
});

for (const exact of [true, false]) {
    test(`#872: a tall header ${exact ? 'prints over the text under an exact margin' : 'moves the text down under an ordinary one'}`, async ({
        page,
    }) => {
        const lines = ['Opening', 'Second', 'Third', 'Closing'];
        await open(page, lines.map((line) => p(line)).join('') + letter(exact ? -1440 : 1440), 'Closing');
        await page.keyboard.press('ControlOrMeta+Home');
        const before = await caret(page);
        expect(before.page).toBe('0');
        expect(before.top, 'one inch down').toBeGreaterThan(95);
        expect(before.top).toBeLessThan(101);

        /* Twelve lines of header, typed in it: half an inch of room. */
        const card = await pageCard(page, 0);
        await page.mouse.dblclick((card.left + card.right) / 2, card.top + 30);
        await bandBox(page, 0, false);
        for (let i = 1; i <= 12; i++) {
            await page.keyboard.type(`Header ${i}`);
            if (i < 12) await page.keyboard.press('Enter');
        }
        await settle(page);
        await expect(page.locator('.a11y-mirror [role="banner"]')).toContainText('Header 12');
        await page.keyboard.press('Escape');
        await expect(page.locator('.story-band')).toHaveCount(0);
        await page.keyboard.press('ControlOrMeta+Home');
        const after = await caret(page);
        if (!exact) {
            expect(after.top, 'below the header').toBeGreaterThan(48 + 12 * 14);
            return;
        }
        expect(Math.abs(after.top - before.top), 'the text stays').toBeLessThan(0.5);

        /* A line under the header's text is a line of the body: two clicks on
           it select its word and do not open the header. */
        await page.mouse.dblclick(card.left + 96 + 12, card.top + before.top + 6);
        await settle(page);
        await expect(page.locator('.story-band')).toHaveCount(0);
        await page.keyboard.type('Start');
        await expect.poll(() => documentText(page)).toContain('Start\nSecond');

        /* Page Setup shows the inch and leaves it exact. */
        await (await ribbonTool(page, 'Layout', 'Margins')).click();
        await page.getByRole('menuitem', { name: /^Custom Margins/ }).click();
        const dialog = page.getByRole('dialog', { name: 'Page Setup' });
        await expect(dialog.getByLabel('Top')).toHaveValue('1');
        await dialog.getByRole('radio', { name: 'Landscape' }).click();
        await dialog.getByLabel('Left').fill('2');
        await dialog.getByRole('button', { name: 'Apply' }).click();
        await expect(dialog).toHaveCount(0);
        await settle(page);
        await page.keyboard.press('ControlOrMeta+Home');
        expect(Math.abs((await caret(page)).top - before.top), 'turned').toBeLessThan(0.5);
        const xml = readZipEntry(await saveThroughFileMenu(page), 'word/document.xml');
        expect(xml).toMatch(/<w:pgSz w:w="15840" w:h="12240"[^>]*>/);
        expect(xml).toMatch(/<w:pgMar w:top="-1440" w:right="1440" w:bottom="1440" w:left="2880"/);
    });
}
