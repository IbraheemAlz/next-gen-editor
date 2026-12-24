import { test, expect, type Page } from '@playwright/test';
import { boot, documentText, settle } from './helpers/editor';
import { documentXml, storedDocx, stylesXml } from './helpers/docx';
import { openFile } from './helpers/files';

/* Issue #658 — the paragraph-style menu lists the DOCUMENT's styles, the way
 * Word's gallery does, and applies any of them. It used to offer five
 * hard-coded entries (Normal, Title, Heading 1-3), so a document's own
 * `Quote`, `List Bullet` or custom style could not be reached at all.
 *
 * The package is built in code: `Normal` (default, quick), `Heading1`
 * (`heading 1`, priority 9, quick), a custom quick `Quote` (priority 29,
 * italic, grey), a custom `Fancy Custom` outside the gallery, a semi-hidden
 * unused `BalloonText` and a `w:hidden` `Secret` (neither may be listed).
 *
 * Everything under test goes through the REAL UI: the File menu's file
 * input opens the package, the hidden textarea takes Ctrl+End, the style
 * menu trigger and its row take the clicks. `__dispatch` only reads engine
 * truth afterwards (a `SET_SELECTION` reply's `paragraph_style_id`). */

const STYLES = stylesXml(
    '<w:style w:type="paragraph" w:default="1" w:styleId="Normal"><w:name w:val="Normal"/><w:qFormat/></w:style>' +
        '<w:style w:type="paragraph" w:styleId="Heading1"><w:name w:val="heading 1"/><w:basedOn w:val="Normal"/><w:next w:val="Normal"/><w:uiPriority w:val="9"/><w:qFormat/><w:rPr><w:b/><w:sz w:val="32"/></w:rPr></w:style>' +
        '<w:style w:type="paragraph" w:customStyle="1" w:styleId="Quote"><w:name w:val="Quote"/><w:basedOn w:val="Normal"/><w:uiPriority w:val="29"/><w:qFormat/><w:pPr><w:ind w:left="720"/></w:pPr><w:rPr><w:i/><w:color w:val="404040"/></w:rPr></w:style>' +
        '<w:style w:type="paragraph" w:customStyle="1" w:styleId="FancyCustom"><w:name w:val="Fancy Custom"/><w:basedOn w:val="Normal"/><w:rPr><w:u w:val="single"/></w:rPr></w:style>' +
        '<w:style w:type="paragraph" w:styleId="BalloonText"><w:name w:val="Balloon Text"/><w:basedOn w:val="Normal"/><w:uiPriority w:val="99"/><w:semiHidden/><w:unhideWhenUsed/></w:style>' +
        '<w:style w:type="paragraph" w:customStyle="1" w:styleId="Secret"><w:name w:val="Secret"/><w:hidden/><w:qFormat/></w:style>',
);

const DOCX = storedDocx(
    documentXml(
        '<w:p><w:r><w:t>Opening remark</w:t></w:r></w:p>' +
            '<w:p><w:r><w:t>Said the poet</w:t></w:r></w:p>',
    ),
    STYLES,
);

/* The built-in Heading 4-9 the file does not define: listed under "More
   styles" until the level above is used (Word's unhide chain). */
const DEEP_HEADINGS = ['Heading4', 'Heading5', 'Heading6', 'Heading7', 'Heading8', 'Heading9'];

const trigger = (page: Page) => page.locator('.nge-styles__trigger');
/* The paragraph styles' rows (the character styles have a spec of their own,
   character-styles.spec.ts). */
const rows = (page: Page, scope = '.nge-styles__menu') =>
    page.locator(`${scope} .nge-styles__item[data-nge-style]`);

/** The `data-nge-style` ids of the menu's rows, quick section first. */
async function listedIds(page: Page, scope?: string): Promise<string[]> {
    return rows(page, scope).evaluateAll((els) =>
        els.map((el) => el.getAttribute('data-nge-style') ?? ''),
    );
}

/** Engine truth: the style id of paragraph `idx` (moves the selection). */
async function styleOf(page: Page, idx: number): Promise<string | undefined> {
    return page.evaluate(async (idx) => {
        const at = { path: { steps: [{ kind: 'BLOCK', idx }] }, offset: 0 };
        const evt = await (window as any).__dispatch({
            type: 'SET_SELECTION',
            range: { start: at, end: at },
            caret: at,
        });
        return evt.paragraph_style_id as string | undefined;
    }, idx);
}

test('the style menu lists the document styles Word-like and applies a custom Quote', async ({
    page,
}) => {
    test.setTimeout(60_000);
    await boot(page);
    await openFile(page, {
        name: 'styles-658.docx',
        mimeType: 'application/vnd.openxmlformats-officedocument.wordprocessingml.document',
        buffer: Buffer.from(DOCX),
    });
    await expect.poll(() => documentText(page), { timeout: 15_000 }).toContain('Said the poet');

    /* Caret into the second paragraph with the keyboard. */
    await page.locator('textarea[data-nge-hidden-input]').focus();
    await page.keyboard.press('Control+End');
    await settle(page);
    await expect(trigger(page)).toHaveText(/Normal/);

    await trigger(page).click();
    const menu = page.locator('.nge-styles__menu');
    await expect(menu).toBeVisible();
    /* Quick styles first in priority order (the default leads; the latent
       built-ins the file does not define sit by their priority), then
       "More styles" (Heading 4-9, then the custom style); the semi-hidden
       unused and the w:hidden style are not listed. */
    await expect
        .poll(() => listedIds(page))
        .toEqual([
            'Normal',
            'NoSpacing',
            'Heading1',
            'Heading2',
            'Heading3',
            'Title',
            'Subtitle',
            'Quote',
            'IntenseQuote',
            'ListParagraph',
            ...DEEP_HEADINGS,
            'FancyCustom',
        ]);
    expect(await listedIds(page, '.nge-styles__group')).toEqual([...DEEP_HEADINGS, 'FancyCustom']);
    await expect(page.locator('.nge-styles__heading')).toHaveText([
        'Character styles',
        'More styles',
    ]);
    /* Word's spelling of the built-in name; the row previews the style. */
    await expect(
        page.locator('.nge-styles__item[data-nge-style="Heading1"] .nge-styles__preview'),
    ).toHaveText('Heading 1');
    const quoteRow = page.locator('.nge-styles__item[data-nge-style="Quote"]');
    await expect(quoteRow.locator('.nge-styles__preview')).toHaveText('Quote');
    expect(
        await quoteRow
            .locator('.nge-styles__preview')
            .evaluate((el) => getComputedStyle(el).fontStyle),
    ).toBe('italic');
    await expect(page.locator('.nge-styles__item[data-nge-style="Normal"]')).toHaveAttribute(
        'aria-checked',
        'true',
    );

    await quoteRow.click();
    await settle(page);
    await expect(menu).toBeHidden();
    /* The truthful read-back: the trigger names the caret paragraph's
       style, the italic toolbar button reads the style's run formatting. */
    await expect(trigger(page)).toHaveText(/Quote/);
    await expect(page.locator('button[aria-label="Italic"]').first()).toHaveAttribute(
        'aria-pressed',
        'true',
    );
    await trigger(page).click();
    await expect(quoteRow).toHaveAttribute('aria-checked', 'true');
    await page.keyboard.press('Escape');

    /* Engine truth: only the second paragraph took the style. */
    expect(await styleOf(page, 1)).toBe('Quote');
    expect(await styleOf(page, 0)).toBeUndefined();
});

test('keyboard: the rows are style, its menu, next style; a "More styles" entry applies', async ({
    page,
}) => {
    test.setTimeout(60_000);
    await boot(page);
    await openFile(page, {
        name: 'styles-658.docx',
        mimeType: 'application/vnd.openxmlformats-officedocument.wordprocessingml.document',
        buffer: Buffer.from(DOCX),
    });
    await expect.poll(() => documentText(page), { timeout: 15_000 }).toContain('Said the poet');
    await page.locator('textarea[data-nge-hidden-input]').focus();
    await page.keyboard.press('Control+Home');
    await settle(page);

    const button = page.getByRole('button', { name: 'Paragraph style' });
    await button.focus();
    await page.keyboard.press('Enter');
    /* Opens on the checked style; each is followed by the button of its menu. */
    await expect(page.getByRole('menuitemradio', { name: 'Normal' })).toBeFocused();
    await page.keyboard.press('ArrowDown');
    await expect(page.getByRole('menuitem', { name: 'More for Normal' })).toBeFocused();
    await page.keyboard.press('ArrowDown');
    await expect(page.getByRole('menuitemradio', { name: 'No Spacing' })).toBeFocused();
    await page.keyboard.press('ArrowDown');
    await page.keyboard.press('ArrowDown');
    await expect(page.getByRole('menuitemradio', { name: 'Heading 1' })).toBeFocused();
    await page.keyboard.press('ArrowDown');
    await page.keyboard.press('ArrowDown');
    await expect(page.getByRole('menuitemradio', { name: 'Heading 2' })).toBeFocused();
    /* End: "Create a style…"; Up: the last row, in "More styles". */
    await page.keyboard.press('End');
    await expect(page.getByRole('menuitem', { name: 'Create a style…' })).toBeFocused();
    await page.keyboard.press('ArrowUp');
    await expect(page.getByRole('menuitem', { name: 'More for Fancy Custom' })).toBeFocused();
    await page.keyboard.press('ArrowUp');
    const fancy = page.locator('.nge-styles__group .nge-styles__item[data-nge-style="FancyCustom"]');
    await expect(fancy).toBeFocused();
    await page.keyboard.press('Enter');
    await settle(page);
    await expect(page.locator('.nge-styles__menu')).toHaveCount(0);
    await expect(trigger(page)).toHaveText(/Fancy Custom/);
    expect(await styleOf(page, 0)).toBe('FancyCustom');
});
