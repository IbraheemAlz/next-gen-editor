import { test, expect, type Page } from '@playwright/test';
import { documentXml, storedDocx } from './helpers/docx';
import { boot, openTab, settle } from './helpers/editor';
import { pdfPagePieces } from './helpers/pdf-text';
import {
    decide,
    decideAll,
    openThroughFileMenu,
    partXml,
    reviewRows,
    saveThroughFileMenu,
    setTracking,
} from './helpers/review';

/* Issue #1050 — Insert > Page Numbers through real clicks and keys. What the
 * pages show is read from the exported PDF: the numbers are laid out per page,
 * the document only holds the field. */

test.use({ viewport: { width: 1500, height: 1000 } });

const INPUT = 'textarea[data-nge-hidden-input]';

/** Three pages with a letter on each, the caret behind the last one. */
async function start(page: Page): Promise<void> {
    await boot(page);
    const text = (letter: string) => `<w:t>${letter}</w:t>`;
    const paras = ['A', 'B', 'C'].map(
        (l, i) => `<w:p><w:r>${i > 0 ? '<w:br w:type="page"/>' : ''}${text(l)}</w:r></w:p>`,
    );
    await openThroughFileMenu(page, Buffer.from(storedDocx(documentXml(paras.join('')))));
    await settle(page);
    await page.locator(INPUT).focus();
    await page.keyboard.press('Control+End');
    await settle(page);
}

/** The text of every page as a reader extracts it: the letter, then the
 *  number (bands are painted before the body). */
async function pages(page: Page): Promise<string[]> {
    await settle(page);
    const bytes = await page.evaluate(async () => {
        const evt = await (window as any).__dispatch({ type: 'EXPORT_PDF', conformance: 'Plain' });
        if (evt.type !== 'PDF_EXPORTED') throw new Error(JSON.stringify(evt));
        return Array.from(evt.bytes as Uint8Array);
    });
    return pdfPagePieces(Buffer.from(bytes)).map((p) => {
        const text = p.join('').replace(/\n/g, '');
        const letter = /[ABC]c?/.exec(text)?.[0] ?? '';
        return letter + text.replace(letter, '');
    });
}

async function openMenu(page: Page) {
    await openTab(page, 'Insert');
    await page.getByRole('button', { name: /^Page Numbers/ }).click();
    return page.getByRole('menu', { name: /Page Numbers/ });
}

const item = (menu: ReturnType<Page['getByRole']>, name: string) =>
    menu.getByRole('menuitem', { name, exact: true });

test('a page number goes on every page, moves, counts and goes away again', async ({ page }) => {
    await start(page);
    expect(await pages(page)).toEqual(['A', 'B', 'C']);

    let menu = await openMenu(page);
    await expect(item(menu, 'Remove Page Numbers')).toBeDisabled();
    await item(menu, 'Footer, center').click();
    await expect(menu).toHaveCount(0);
    expect(await pages(page)).toEqual(['A1', 'B2', 'C3']);

    /* The keys go on into the text. */
    await expect(page.locator(INPUT)).toBeFocused();
    await page.keyboard.type('c');
    expect(await pages(page)).toEqual(['A1', 'B2', 'Cc3']);
    await page.keyboard.press('Control+z');

    /* Another place and the count replace the number; one step each. */
    menu = await openMenu(page);
    await menu.getByRole('menuitemcheckbox', { name: /Include Page Count/ }).click();
    await expect(menu).toBeVisible();
    await item(menu, 'Footer, right').click();
    expect(await pages(page)).toEqual(['A1 of 3', 'B2 of 3', 'C3 of 3']);
    await page.keyboard.press('Control+z');
    expect(await pages(page)).toEqual(['A1', 'B2', 'C3']);
    await page.keyboard.press('Control+y');

    /* What is saved is Word's own field, and it comes back. */
    const saved = await saveThroughFileMenu(page);
    const names = partXml(saved, 'word/_rels/document.xml.rels').match(/footer\d*\.xml/g)!;
    const footer = partXml(saved, `word/${names[0]}`);
    expect(footer).toMatch(/PAGE/);
    expect(footer).toMatch(/NUMPAGES/);
    expect(footer).toContain('<w:jc w:val="right"/>');

    menu = await openMenu(page);
    await item(menu, 'Remove Page Numbers').click();
    expect(await pages(page)).toEqual(['A', 'B', 'C']);
    await openThroughFileMenu(page, saved);
    expect(await pages(page)).toEqual(['A1 of 3', 'B2 of 3', 'C3 of 3']);
});

test('Page Number Settings: Roman numbers from a first page of its own', async ({ page }) => {
    await start(page);
    await item(await openMenu(page), 'Header, right').click();

    await item(await openMenu(page), 'Page Number Settings...').click();
    const dialog = page.getByRole('dialog', { name: 'Page Number Settings' });
    await expect(dialog.getByRole('radio', { name: 'Continue from previous section' })).toBeChecked();
    await dialog.getByLabel('Number format').selectOption({ label: 'i, ii, iii, …' });
    const first = dialog.getByLabel('First page number');
    await first.fill('-4');
    await dialog.getByRole('button', { name: 'OK' }).click();
    await expect(dialog.getByRole('alert')).toContainText('from 0 to 32767');
    await first.fill('9');
    await first.press('Enter');
    await expect(dialog).toHaveCount(0);
    expect(await pages(page)).toEqual(['Aix', 'Bx', 'Cxi']);

    /* It opens on what the section has; Escape changes nothing and gives the
     * keys back to the text. */
    await item(await openMenu(page), 'Page Number Settings...').click();
    await expect(dialog.getByLabel('Number format')).toHaveValue('lowerRoman');
    await expect(dialog.getByRole('radio', { name: 'Start at' })).toBeChecked();
    await expect(first).toHaveValue('9');
    await page.keyboard.press('Escape');
    await expect(dialog).toHaveCount(0);
    await expect(page.locator(INPUT)).toBeFocused();
    await page.keyboard.press('Control+z');
    expect(await pages(page)).toEqual(['A1', 'B2', 'C3']);
});

test('the menu works by keys, and its settings are recorded with the section', async ({ page }) => {
    await start(page);
    const menu = await openMenu(page);
    await expect(item(menu, 'Header, left')).toBeFocused();
    await page.keyboard.press('ArrowDown');
    await page.keyboard.press('ArrowDown');
    await page.keyboard.press('ArrowDown');
    await expect(item(menu, 'Footer, left')).toBeFocused();
    await page.keyboard.press('Enter');
    expect(await pages(page)).toEqual(['A1', 'B2', 'C3']);

    await openTab(page, 'Review');
    await setTracking(page, true);
    await openTab(page, 'Insert');
    const tracked = await openMenu(page);
    /* How the pages count is the section's, which is recorded (#967). */
    await item(tracked, 'Page Number Settings...').click();
    const dialog = page.getByRole('dialog', { name: 'Page Number Settings' });
    await dialog.getByLabel('Number format').selectOption({ label: 'i, ii, iii, …' });
    await dialog.getByRole('button', { name: 'OK' }).click();
    await expect(dialog).toHaveCount(0);
    expect(await pages(page)).toEqual(['Ai', 'Bii', 'Ciii']);
    await expect(reviewRows(page)).toHaveCount(1);
    await decide(reviewRows(page).first(), 'Reject');
    await expect(reviewRows(page)).toHaveCount(0);
    expect(await pages(page)).toEqual(['A1', 'B2', 'C3']);
});

test('with Track changes on a page number is put in, moved and taken out as a change', async ({
    page,
}) => {
    test.setTimeout(90_000);
    await start(page);
    const footer = async () => {
        const saved = await saveThroughFileMenu(page);
        const names = ['word/footer1.xml', 'word/footer2.xml'];
        const parts = names.map((name) => {
            try {
                return partXml(saved, name);
            } catch {
                return '';
            }
        });
        return parts.join('');
    };
    const choose = async (name: string) => {
        await item(await openMenu(page), name).click();
        await settle(page);
    };
    await setTracking(page, true);
    await choose('Footer, center');
    expect(await pages(page)).toEqual(['A1', 'B2', 'C3']);
    await expect(reviewRows(page)).toHaveCount(1);
    expect(await footer()).toMatch(/<w:ins\b/);

    /* At another place its line looks different, which is a change too; taken
       out again there is none. */
    await choose('Footer, right');
    expect(await pages(page)).toEqual(['A1', 'B2', 'C3']);
    await expect(reviewRows(page)).not.toHaveCount(0);
    await choose('Remove Page Numbers');
    await expect(reviewRows(page)).toHaveCount(0);
    expect(await pages(page)).toEqual(['A', 'B', 'C']);
    await page.keyboard.press('Control+z');
    await expect(reviewRows(page)).not.toHaveCount(0);

    /* A number everybody agreed on is struck, and stays when that is refused. */
    await decideAll(page, 'Accept');
    const agreed = await footer();
    expect(agreed).not.toMatch(/<w:(ins|del)\b/);
    await choose('Remove Page Numbers');
    await expect(reviewRows(page)).not.toHaveCount(0);
    expect(await footer()).toMatch(/<w:del\b/);
    await decideAll(page, 'Reject');
    expect(await footer()).toBe(agreed);
    expect(await pages(page)).toEqual(['A1', 'B2', 'C3']);
});
