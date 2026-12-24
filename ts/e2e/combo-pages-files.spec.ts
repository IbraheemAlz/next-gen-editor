import { expect, test, type Page } from '@playwright/test';
import {
    book,
    caretAt,
    choose,
    clickPage,
    grid,
    keys,
    look,
    note,
    oneStep,
    open,
    pageField,
    pages,
    para,
    pdfPages,
    picture,
    sameAfterReopening,
    start,
    type,
} from './helpers/combo';
import { ribbonTool, settle } from './helpers/editor';
import { crash } from './helpers/event-log';
import { newDocument } from './helpers/files';
import { printedPdf, prints, recordPrints } from './helpers/print';
import { setTracking, showMarkup } from './helpers/review';

/* The File menu, a crash, a print and Replace All while a header, a footer or
 * a footnote is open. Real clicks and keys. */

test.use({ viewport: { width: 1500, height: 1300 } });

/** Header, table, footnote; a landscape section in two columns with a page
 *  number and a picture. `word` stands in five places. */
const rich = (): Uint8Array =>
    book(
        [
            {
                body:
                    para('First word') +
                    grid([['cell word', 'b']]) +
                    `<w:p><w:r><w:t>noted</w:t></w:r>${note(1)}</w:p>`,
                headers: { default: 'Head word' },
            },
            {
                landscape: true,
                columns: 2,
                body: para('two word') + `<w:p>${picture()}</w:p>`,
                footers: { default: `<w:p>${pageField()}</w:p>` },
            },
        ],
        { footnotes: ['note word'], picture: [32, 176, 64] },
    );
const storyOpen = (page: Page) => page.locator('.story-band');

test('Replace All reaches the text, a cell, a header, a footnote and the next section in one step', async ({
    page,
}) => {
    await start(page, rich());
    await keys(page, 'Control+h');
    const box = page.getByRole('textbox', { name: 'Search in document' });
    await box.fill('word');
    const count = page.locator('.nge-navigation__count > p');
    await expect(count).toHaveText('Result 1 of 5');
    /* Enter walks them in the order of the pages' texts, into the header too. */
    for (const n of [2, 3, 4]) {
        await box.press('Enter');
        await expect(count).toHaveText(`Result ${n} of 5`);
    }
    await expect(storyOpen(page)).toHaveCount(1);
    await page.getByRole('textbox', { name: 'Replace with' }).fill('WORT');
    const after = await oneStep(page, async () => {
        await page.getByRole('button', { name: 'Replace All' }).click();
        await expect(page.locator('.nge-navigation__done')).toContainText('in 5 places.');
    });
    expect(after.pages).toEqual([
        'Head WORT|First WORT|cell WORT|b|noted1|1 note WORT',
        'Head WORT|two WORT|2',
    ]);
    await sameAfterReopening(page);
});

test('a crash with the footer open: the footer is open again, typing and undo go on', async ({
    page,
}) => {
    await start(page, rich());
    await keys(page, 'End');
    await type(page, ' body');
    await clickPage(page, 1, 400, 780, { double: true });
    await keys(page, 'End');
    await type(page, ' foot');
    const [before, caret] = [await look(page), await caretAt(page)];
    await crash(page);
    await settle(page);
    expect(await look(page)).toEqual(before);
    expect(await caretAt(page)).toEqual(caret);
    await expect(storyOpen(page)).toHaveCount(1);
    await type(page, '!');
    const foot = async () => (await pages(page))[1]!.split('|').at(-1);
    expect(await foot()).toMatch(/^\d foot!$/);
    /* What was typed before the crash and behind it is one step. */
    await keys(page, 'Control+z');
    expect(await foot()).toMatch(/^\d$/);
    expect((await pages(page))[0]).toContain('First word body');
    await keys(page, 'Control+z');
    expect((await pages(page))[0]).toContain('First word|');
});

test('New with a header open, Open with a footnote open: the keys go into the new text', async ({
    page,
}) => {
    await start(page, rich());
    await choose(page, 'View', 'Zoom', '150%');
    await clickPage(page, 0, 600, 90, { double: true });
    await expect(storyOpen(page)).toHaveCount(1);
    await newDocument(page);
    await expect(storyOpen(page)).toHaveCount(0);
    await expect(page.getByRole('tab', { name: 'Header & Footer' })).toHaveCount(0);
    await type(page, 'fresh');
    expect(await pages(page)).toEqual(['fresh']);
    await (await ribbonTool(page, 'References', 'Insert footnote')).click();
    await type(page, 'below');
    await open(page, book([{ landscape: true, body: para('other') }]));
    await type(page, 'Q');
    expect(await pages(page)).toEqual(['Qother']);
    /* Nothing of the document before is behind Undo. */
    await keys(page, 'Control+z', 'Control+z', 'Control+z');
    expect(await pages(page)).toEqual(['other']);
});

test('a print with the header open prints what is seen, and the header stays open', async ({
    page,
}) => {
    await recordPrints(page);
    await start(page, rich());
    await setTracking(page, true);
    await keys(page, 'Control+Delete');
    await showMarkup(page, 'No Markup');
    await clickPage(page, 0, 400, 60, { double: true });
    await keys(page, 'End');
    await type(page, 's');
    await keys(page, 'Control+p');
    await expect.poll(() => prints(page)).toEqual({ page: 0, frames: 1 });
    const printed = pdfPages((await printedPdf(page)).bytes);
    expect(printed).toEqual(await pages(page));
    expect(printed[0], 'without the deleted word').toMatch(/^Head words\|word\|/);
    await expect(storyOpen(page)).toHaveCount(1);
    await type(page, '!');
    expect((await pages(page))[0]).toMatch(/^Head words!\|/);
});
