import { test, expect, type Page } from '@playwright/test';
import { boot, documentText, openTab, settle } from './helpers/editor';
import { dispatch } from './helpers/images';
import {
    decide,
    decideAll,
    openThroughFileMenu,
    partXml,
    reviewRows,
    saveThroughFileMenu,
    setTracking,
} from './helpers/review';
import { readZipEntry } from './zip-append';

/* Issue #830 - a footnote, an endnote, a text box, a field or a page break
 * put in with Track Changes on was a plain change: the review pane did not
 * list it and nobody could reject it.
 *
 * Real UI: the toolbar's own buttons, the review toggle, the pane's buttons,
 * Ctrl+Z, File -> Save / Open. `__dispatch` only seeds the text. */

/** `one two`, the caret between the words. */
async function seed(page: Page): Promise<void> {
    const at = { path: { steps: [{ kind: 'BLOCK', idx: 0 }] }, offset: 4 };
    await dispatch(page, { type: 'SELECT_ALL' });
    await dispatch(page, { type: 'INSERT_TEXT', at: undefined, text: 'one two' });
    await dispatch(page, { type: 'SET_SELECTION', range: { start: at, end: at }, caret: at });
}

const WHAT: {
    name: string;
    insert: (page: Page) => Promise<void>;
    /** What the insertion looks like inside the file's `<w:ins>`. */
    markup: RegExp;
    /** A part of the package that is there only because of it. */
    part?: string;
    /** What the review pane calls it, one row each: `Inserted`. */
    kinds?: string[];
}[] = [
    {
        name: 'a footnote',
        insert: async (page) => {
            await openTab(page, 'References');
            await page.getByRole('button', { name: 'Insert footnote' }).click();
            await page.getByRole('button', { name: 'Close footnote editing' }).click();
        },
        markup: /<w:footnoteReference /,
        part: 'word/footnotes.xml',
    },
    {
        name: 'an endnote',
        insert: async (page) => {
            await openTab(page, 'References');
            await page.getByRole('button', { name: 'Insert endnote' }).click();
            await page.getByRole('button', { name: 'Close endnote editing' }).click();
        },
        markup: /<w:endnoteReference /,
        part: 'word/endnotes.xml',
    },
    {
        name: 'a text box',
        insert: async (page) => {
            await openTab(page, 'Insert');
            await page.getByRole('button', { name: 'Insert text box' }).click();
            await page.getByRole('button', { name: 'Close text box editing' }).click();
        },
        markup: /<w:txbxContent>/,
    },
    {
        name: 'a field',
        insert: async (page) => {
            await openTab(page, 'Insert');
            await page.locator('.nge-fields__trigger').click();
            await page.getByRole('menuitem', { name: 'Page Number', exact: true }).click();
        },
        markup: /<w:instrText[^>]*> ?PAGE/,
    },
    {
        name: 'a page break',
        insert: async (page) => {
            await openTab(page, 'Layout');
            await page.getByRole('button', { name: 'Insert break' }).click();
            await page.getByRole('menuitem', { name: /^Page break/i }).click();
        },
        markup: /<w:br w:type="page"\/>/,
        /* It stands in a paragraph of its own (#1041). */
        kinds: ['Paragraph split', 'Inserted', 'Paragraph split'],
    },
];

for (const { name, insert, markup, part, kinds = ['Inserted'] } of WHAT) {
    test(`${name} is listed, saved as an insertion and gone when rejected (#830)`, async ({
        page,
    }) => {
        test.setTimeout(90_000);
        await boot(page);
        await seed(page);
        await setTracking(page, true);
        await insert(page);
        await settle(page);
        const rows = reviewRows(page);
        const listed = () => expect(rows.locator('.nge-tc__kind')).toHaveText(kinds);
        /* One row with its own button, several in one step with the toolbar's. */
        const decideIt = async (what: 'Accept' | 'Reject'): Promise<void> => {
            if (kinds.length > 1) {
                await openTab(page, 'Review');
                await decideAll(page, what);
            } else {
                await decide(rows.first(), what);
            }
            await expect(rows).toHaveCount(0);
        };
        await listed();

        /* Rejected, nothing of it is left; one step brings it back. */
        const reject = async (): Promise<Buffer> => {
            await decideIt('Reject');
            expect(await documentText(page)).toBe('one two');
            const without = await saveThroughFileMenu(page);
            expect(partXml(without, 'word/document.xml')).not.toMatch(markup);
            await page.locator('textarea[data-nge-hidden-input]').focus();
            await page.keyboard.press('Control+z');
            await listed();
            return without;
        };
        const without = await reject();
        if (part) expect(readZipEntry(without, part)).toBeUndefined();

        /* The file has it as an insertion, and it is decided the same there. */
        const saved = await saveThroughFileMenu(page);
        const inserted = partXml(saved, 'word/document.xml').match(/<w:ins .*?<\/w:ins>/s);
        expect(inserted?.[0]).toMatch(markup);
        if (part) expect(partXml(saved, part)).toMatch(/<w:(foot|end)note w:id="1"/);
        await openThroughFileMenu(page, saved);
        await listed();
        const again = await reject();
        if (part) expect(partXml(again, part)).not.toMatch(/<w:(foot|end)note w:id="1"/);

        await decideIt('Accept');
        const kept = partXml(await saveThroughFileMenu(page), 'word/document.xml');
        expect(kept).toMatch(markup);
        expect(kept).not.toContain('<w:ins ');
    });
}
