import { test, expect, type Page } from '@playwright/test';
import { boot, documentText, settle } from './helpers/editor';
import { readZipEntry } from './helpers/docx';

/* Issue #695 — a DATE field's `\@` picture through the REAL UI: the Field
 * menu inserts a DATE, the field chip's "Edit code" editor replaces its
 * picture with month / weekday names, seconds and a quoted literal, and F9
 * (the hidden textarea's real key handler) renders it. The engine used to
 * know only the numeric items: `MMMM` rendered "1111", `dddd` "2727",
 * `ss` stayed `ss`, a quoted `'at'` lost its quotes to a day number — and
 * the mangled text was what a save wrote into the file.
 *
 * `__dispatch` only sets up (a fixed render clock, the document, the caret)
 * and reads back (document text, the saved package). */

const dispatch = (page: Page, cmd: unknown): Promise<any> =>
    page.evaluate((c) => (window as any).__dispatch(c), cmd);

/** The first paragraph as the accessibility mirror shows it — a read that,
 *  unlike `documentText`, leaves the selection (and so the field chip)
 *  alone. */
const firstParagraph = (page: Page): Promise<string> =>
    page.locator('.a11y-mirror p').first().innerText();

const pos = (block: number, offset: number) => ({
    path: { steps: [{ kind: 'BLOCK', idx: block }] },
    offset,
});

test('a DATE field with names, seconds and a quoted literal renders on F9 and saves that text (#695)', async ({
    page,
}) => {
    await boot(page);
    /* Fri 27 Nov 2026, 00:46:07 — the shell injects the wall clock at boot;
       pin it so the expected text is fixed. */
    const clock = await dispatch(page, {
        type: 'SET_RENDER_DATE',
        year: 2026,
        month: 11,
        day: 27,
        hour: 0,
        minute: 46,
        second: 7,
    });
    expect(clock.type).not.toBe('ERROR');
    const opened = await dispatch(page, {
        type: 'OPEN_DOCUMENT',
        bytes: new TextEncoder().encode('Due: '),
        format: 'plain_text',
        name: 'date.txt',
    });
    expect(opened.type).toBe('DOCUMENT_LOADED');
    const at = pos(0, 5);
    await dispatch(page, { type: 'SET_SELECTION', range: { start: at, end: at }, caret: at });
    await settle(page);

    /* Insert ▸ Date from the Field menu. */
    await page.getByRole('button', { name: /^Field$/ }).click();
    await page.getByRole('menuitem', { name: 'Date', exact: true }).click();
    await expect.poll(() => firstParagraph(page)).toBe('Due: 11/27/2026');

    /* The caret sits right after the new field: the chip addresses it. */
    const chip = page.locator('.nge-fields__chip');
    await expect(chip).toContainText('DATE');
    await chip.getByRole('button', { name: 'Edit code' }).click();
    const code = page.getByRole('dialog', { name: 'Field code' }).getByRole('textbox');
    await code.fill(`DATE \\@ "dddd, d MMMM yyyy 'at' h:mm:ss am/pm"`);
    await page.getByRole('button', { name: 'Apply', exact: true }).click();
    /* Word keeps the stale result until the next update. */
    await settle(page);
    expect(await firstParagraph(page)).toBe('Due: 11/27/2026');

    /* F9 on the editor's hidden textarea. */
    await expect(page.locator('textarea').first()).toBeFocused();
    await page.keyboard.press('F9');
    await expect
        .poll(() => documentText(page))
        .toBe('Due: Friday, 27 November 2026 at 12:46:07 am');

    /* The file carries the rendered text as the field's cached result. */
    const saved = await page.evaluate(async () => {
        const evt = await (window as any).__dispatch({ type: 'SAVE_DOCX' });
        return evt.type === 'DOCUMENT_SAVED' ? Array.from(evt.bytes as Uint8Array) : null;
    });
    expect(saved, 'SAVE_DOCX succeeds').not.toBeNull();
    const xml = readZipEntry(new Uint8Array(saved!), 'word/document.xml');
    const text = [...xml.matchAll(/<w:t(?:\s[^>]*)?>([^<]*)<\/w:t>/g)].map((m) => m[1]).join('');
    expect(text).toContain('Friday, 27 November 2026 at 12:46:07 am');
    expect(xml).toContain('dddd, d MMMM yyyy');
});
