import { test, expect, type Page } from '@playwright/test';
import { pageCard } from './helpers/bands';
import { copyKeys, editorPage, pasteKeys } from './helpers/clipboard';
import { scrollViewportTo, setClock, settle, viewportScroll } from './helpers/editor';
import { saveFile } from './helpers/files';
import { docxPackage, REL, sectPr } from './helpers/picture-docx';
import { partXml } from './helpers/review';
import { openDocx } from './helpers/tables';

/* Issue #854 - a date and a page number say on the page what they are now, and
 * the document keeps what they were when it was saved. Whoever copies a letter
 * or has it read aloud gets the page, not the date of the last save. */

const text = (words: string, look = ''): string =>
    `<w:r><w:rPr>${look}</w:rPr><w:t xml:space="preserve">${words}</w:t></w:r>`;
const field = (code: string, stored: string, look = ''): string =>
    `<w:fldSimple w:instr=" ${code} ">${text(stored, look)}</w:fldSimple>`;
const RTL = '<w:rtl/>';
const LETTER_DATE = 'DATE \\@ &quot;d MMMM yyyy&quot;';

/** A letter that was saved on 1 May 2026, of two pages. */
const LETTER = docxPackage({
    body: [
        `<w:p>${text('Riyadh, ')}${field(LETTER_DATE, '1 May 2026')}${text('.')}</w:p>`,
        `<w:p><w:pPr><w:bidi/></w:pPr>${text('الرياض، ', RTL)}`,
        `${field(LETTER_DATE, '1 مايو 2026', RTL)}${text('.', RTL)}</w:p>`,
        `<w:p><w:pPr><w:pageBreakBefore/></w:pPr>${text('This is page ')}${field('PAGE', '9')}`,
        `${text('.')}</w:p>`,
        sectPr(1440, '<w:headerReference w:type="default" r:id="rId9"/>'),
    ].join(''),
    docRels: [['rId9', `${REL}header`, 'header1.xml']],
    parts: [
        {
            name: 'word/header1.xml',
            type: 'application/vnd.openxmlformats-officedocument.wordprocessingml.header+xml',
            xml:
                '<w:hdr xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main">' +
                `<w:p>${text('Sheet ')}${field('PAGE', '9')}${text(' of ')}${field('NUMPAGES', '9')}</w:p></w:hdr>`,
        },
    ],
});

const typeAt = (page: Page) => page.locator('textarea[data-nge-hidden-input]').focus();

test('a copied letter and the screen reader say the date of the page', async ({ context }) => {
    const page = await editorPage(context);
    await setClock(page, [2026, 12, 24]);
    await openDocx(page, 'letter.docx', LETTER);

    const lines = page.locator('.a11y-mirror > p');
    await expect(lines).toHaveText([
        'Riyadh, 24 December 2026.',
        'الرياض، 24 ديسمبر 2026.',
        'This is page 2.',
    ]);

    await typeAt(page);
    await page.keyboard.press('Control+a');
    const copy = await copyKeys(page, 'Riyadh');
    expect(copy['text/plain']).toBe(
        'Riyadh, 24 December 2026.\nالرياض، 24 ديسمبر 2026.\nThis is page 2.',
    );
    for (const flavour of ['text/plain', 'text/html']) {
        expect(copy[flavour]).toContain('24 December 2026');
        expect(copy[flavour]).toContain('24 ديسمبر 2026');
        expect(copy[flavour]).not.toMatch(/1 May|1 مايو/);
    }

    /* Pasted it is a date still, and one step takes the paste back. */
    await page.keyboard.press('Control+Home');
    await pasteKeys(page);
    await expect(lines.first()).toHaveText('Riyadh, 24 December 2026.');
    await expect(lines).toHaveCount(5);
    await page.keyboard.press('Control+z');
    await expect(lines).toHaveCount(3);

    /* Nothing was written into the document: a part of a date is copied from
       the page too, and typing beside it leaves it as it is. */
    await page.keyboard.press('Control+Home');
    for (let i = 0; i < 'Riyadh, '.length; i++) await page.keyboard.press('ArrowRight');
    await page.keyboard.press('Shift+ArrowRight');
    await page.keyboard.press('Shift+ArrowRight');
    await settle(page);
    const day = await copyKeys(page, '24');
    expect(day['text/plain']).toContain('24');
    expect(day['text/plain']).not.toContain('May');

    /* The next morning F9 turns the page to the new day, and the mirror. */
    await setClock(page, [2026, 12, 25], [8, 0, 0]);
    await page.keyboard.press('Control+End');
    await page.keyboard.press('F9');
    await expect(lines).toHaveText([
        'Riyadh, 25 December 2026.',
        'الرياض، 25 ديسمبر 2026.',
        'This is page 2.',
    ]);
});

test('a header copied on page 2 says page 2, and the file keeps what it had', async ({
    context,
}) => {
    const page = await editorPage(context);
    await setClock(page, [2026, 12, 24]);
    await openDocx(page, 'letter.docx', LETTER);
    const before = partXml(await saveFile(page), 'word/header1.xml');

    const scroll = await viewportScroll(page);
    await scrollViewportTo(page, scroll.scrollHeight / 2);
    const card = await pageCard(page, 1);
    await page.mouse.dblclick((card.left + card.right) / 2, card.top + 50);
    await expect(page.locator('.editor-page[data-page-index="1"] .story-band')).toHaveCount(1);
    await expect(page.locator('.a11y-mirror [role="banner"]')).toHaveText('Sheet 2 of 2');

    await page.keyboard.press('Control+a');
    const copy = await copyKeys(page, 'Sheet');
    expect(copy['text/plain']).toBe('Sheet 2 of 2');

    await page.keyboard.press('Escape');
    await settle(page);
    expect(partXml(await saveFile(page), 'word/header1.xml')).toBe(before);
});
