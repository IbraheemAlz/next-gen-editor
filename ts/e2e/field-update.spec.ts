import { test, expect, type Page } from '@playwright/test';
import { boot, documentText, openTab, ribbonTool, setClock, settle } from './helpers/editor';
import { documentXml, readZipEntry, storedDocx } from './helpers/docx';

/* Field updates through the REAL UI (the Field menu, the field chip's "Edit
 * code" editor, F9 on the hidden textarea, a pointer click into a cell):
 *
 *  - #782: a DATE picture in an Arabic paragraph writes Arabic month and
 *    weekday names (they were always English);
 *  - #793: F9 and a save resolve against the clock at that moment (they kept
 *    the time the editor booted), and the screen never disagrees with the
 *    layout the caret is measured against;
 *  - #751: an F9 replayed after a crash stamps the time the live F9 did (the
 *    replay had no clock and kept the old cached text);
 *  - #126: a page number can be inserted in a table cell, and F9 / a save
 *    give it the cell's page.
 *  - #1350: correcting a shown date starts from what the page shows, and a
 *    replay writes the same one;
 *  - #1351: F9 makes a date one again that Enter has cut.
 *
 * The page's `Date` is faked (`setClock`), which is where the clock comes
 * from. `__dispatch` only sets up (documents, caret) and reads back. */

const dispatch = (page: Page, cmd: unknown): Promise<any> =>
    page.evaluate((c) => (window as any).__dispatch(c), cmd);

const top = (block: number, offset: number) => ({
    path: { steps: [{ kind: 'BLOCK', idx: block }] },
    offset,
});

async function caretAt(page: Page, at: unknown): Promise<void> {
    await dispatch(page, { type: 'SET_SELECTION', range: { start: at, end: at }, caret: at });
    await settle(page);
}

async function openText(page: Page, text: string): Promise<void> {
    const evt = await dispatch(page, {
        type: 'OPEN_DOCUMENT',
        bytes: new TextEncoder().encode(text),
        format: 'plain_text',
        name: 'fields.txt',
    });
    expect(evt.type).toBe('DOCUMENT_LOADED');
}

async function openDocx(page: Page, body: string): Promise<void> {
    const type = await page.evaluate(
        async (arr: number[]) => {
            const evt = await (window as any).__dispatch({
                type: 'OPEN_DOCUMENT',
                bytes: new Uint8Array(arr),
                format: 'docx',
                name: 'fields.docx',
            });
            return evt.type as string;
        },
        Array.from(storedDocx(documentXml(body))),
    );
    expect(type).toBe('DOCUMENT_LOADED');
    await settle(page);
}

/** The text runs of `word/document.xml` in the package a save writes. */
async function savedXml(page: Page): Promise<string> {
    const saved = await page.evaluate(async () => {
        const evt = await (window as any).__dispatch({ type: 'SAVE_DOCX' });
        return evt.type === 'DOCUMENT_SAVED' ? Array.from(evt.bytes as Uint8Array) : null;
    });
    expect(saved, 'SAVE_DOCX succeeds').not.toBeNull();
    return readZipEntry(new Uint8Array(saved!), 'word/document.xml');
}

/** Whether the document itself holds `text`; a copy says what the page shows. */
const kept = (page: Page, text: string): Promise<boolean> =>
    page.evaluate(async (text) => {
        const evt = await (window as any).__dispatch({ type: 'SNAPSHOT', detach_package: true });
        return new TextDecoder('latin1').decode(evt.bytes as Uint8Array).includes(text);
    }, text);

const textOf = (xml: string): string =>
    [...xml.matchAll(/<w:t(?:\s[^>]*)?>([^<]*)<\/w:t>/g)].map((m) => m[1]).join('');

/** Insert a field of the Field menu at the caret. */
async function insertField(page: Page, name: string): Promise<void> {
    await (await ribbonTool(page, 'Insert', 'Field')).click();
    await page.getByRole('menuitem', { name, exact: true }).click();
    await settle(page);
}

/** Replace the code of the field at the caret through the chip's editor. */
async function editCode(page: Page, code: string): Promise<void> {
    await openTab(page, 'References');
    await page
        .locator('.nge-fields__chip')
        .getByRole('button', { name: 'Edit code' })
        .click();
    await page.getByRole('dialog', { name: 'Field code' }).getByRole('textbox').fill(code);
    await page.getByRole('button', { name: 'Apply', exact: true }).click();
    await settle(page);
}

/** `At ` + a TIME field with seconds whose stored result is `cached`. */
const timeParagraph = (cached: string): string =>
    [
        '<w:p><w:r><w:t xml:space="preserve">At </w:t></w:r>',
        '<w:r><w:fldChar w:fldCharType="begin"/></w:r>',
        '<w:r><w:instrText xml:space="preserve"> TIME \\@ "h:mm:ss am/pm" </w:instrText></w:r>',
        `<w:r><w:fldChar w:fldCharType="separate"/></w:r><w:r><w:t>${cached}</w:t></w:r>`,
        '<w:r><w:fldChar w:fldCharType="end"/></w:r></w:p>',
    ].join('');

/** What is on the canvas (opaque ink of page 1) and where the End key puts
 *  the caret, which is measured against the engine's layout. */
async function screenAtLineEnd(page: Page): Promise<{ ink: number; caretX: number }> {
    await page.locator('textarea').first().focus();
    await page.keyboard.press('Home');
    await page.keyboard.press('End');
    await settle(page);
    const box = await page.locator('.caret').first().boundingBox();
    const ink = await page.evaluate(() => (window as any).__engineClient.probePageInk());
    return { ink: ink[0], caretX: box!.x };
}

const repaint = (page: Page): Promise<any> =>
    dispatch(page, { type: 'REQUEST_PAINT', viewport: { x: 0, y: 0, w: 0, h: 0 } });

async function pressF9(page: Page): Promise<void> {
    await page.locator('textarea').first().focus();
    await page.keyboard.press('F9');
    await settle(page);
}

test('a DATE picture in an Arabic paragraph writes Arabic names (#782)', async ({ page }) => {
    await boot(page);
    await setClock(page, [2026, 12, 23], [21, 5, 7]);
    const label = 'التاريخ: ';
    await openText(page, label);
    await caretAt(page, top(0, new TextEncoder().encode(label).length));

    await insertField(page, 'Date, Gregorian');
    await editCode(page, 'DATE \\@ "dddd d MMMM yyyy h:mm am/pm"');
    await pressF9(page);
    const want = `${label}الأربعاء 23 ديسمبر 2026 9:05 م`;
    await expect.poll(() => documentText(page)).toBe(want);

    const xml = await savedXml(page);
    expect(textOf(xml)).toBe(want);
    expect(xml).toContain('dddd d MMMM yyyy');
});

test('F9 and a save resolve a TIME field against the clock at that moment (#793)', async ({
    page,
}) => {
    await boot(page);
    await setClock(page, [2026, 12, 23], [9, 5, 0]);
    await openText(page, 'At ');
    await caretAt(page, top(0, 3));
    await insertField(page, 'Time');
    await expect.poll(() => documentText(page)).toBe('At 9:05 am');
    /* The chip follows the caret, which `documentText` moved. */
    await caretAt(page, top(0, 3 + '9:05 am'.length));
    await editCode(page, 'TIME \\@ "h:mm:ss am/pm"');
    await pressF9(page);
    await expect.poll(() => documentText(page)).toBe('At 9:05:00 am');

    /* The clock moves on; F9 shows it, past midnight too. */
    await setClock(page, [2026, 12, 23], [10, 30, 12]);
    await pressF9(page);
    await expect.poll(() => documentText(page)).toBe('At 10:30:12 am');

    /* A save reads the clock again; the document itself is F9's to change. */
    await setClock(page, [2026, 12, 24], [0, 0, 3]);
    expect(textOf(await savedXml(page))).toBe('At 12:00:03 am');
    expect(await documentText(page)).toBe('At 10:30:12 am');
});

/* The live value is painted and laid out with the clock in force. A save used
 * to move that clock without a paint: the canvas still read `9:59:59 am` while
 * the caret behind the field was measured against `10:00:00 am`. */
test('a save leaves the screen as it was painted (#793)', async ({ page }) => {
    await boot(page);
    await setClock(page, [2026, 12, 23], [9, 59, 59]);
    await openDocx(page, timeParagraph('1:11:11 am'));
    await pressF9(page);
    const painted = await screenAtLineEnd(page);

    /* One digit longer. */
    await setClock(page, [2026, 12, 23], [10, 0, 0]);
    expect(textOf(await savedXml(page)), 'the file has the time of the save').toBe(
        'At 10:00:00 am',
    );
    expect(await screenAtLineEnd(page), 'the caret stays at the painted text').toEqual(painted);
    await repaint(page);
    expect(await screenAtLineEnd(page), 'nothing was waiting to be painted').toEqual(painted);
});

test('an F9 that finds the stored result up to date paints it (#793)', async ({ page }) => {
    await boot(page);
    await setClock(page, [2026, 12, 23], [9, 59, 59]);
    /* On screen: the live `9:59:59 am`. */
    await openDocx(page, timeParagraph('10:00:00 am'));
    const early = await screenAtLineEnd(page);

    await setClock(page, [2026, 12, 23], [10, 0, 0]);
    await pressF9(page);
    const painted = await screenAtLineEnd(page);
    expect(painted.ink, 'F9 painted the new time').not.toBe(early.ink);
    expect(painted.caretX).toBeGreaterThan(early.caretX);
    await repaint(page);
    expect(await screenAtLineEnd(page), 'nothing was waiting to be painted').toEqual(painted);
    expect(await documentText(page)).toBe('At 10:00:00 am');
});

test('an F9 replayed after a crash stamps the time the live F9 did (#751)', async ({ page }) => {
    test.setTimeout(60_000);
    await boot(page);
    await setClock(page, [2026, 12, 23], [9, 5, 0]);
    await openDocx(page, timeParagraph('1:11:11 am'));
    /* As on the page (issue #854), whatever the file says. */
    expect(await documentText(page)).toBe('At 9:05:00 am');
    await caretAt(page, top(0, 0));

    /* The worker traps right after acknowledging + logging the next command:
       the F9 itself, which no snapshot then covers. */
    await page.evaluate(() => (window as any).__engineClient.armTrap(1));
    await page.locator('textarea').first().focus();
    await page.keyboard.press('F9');
    await page.waitForFunction(() => (window as any).__recovered === true, undefined, {
        timeout: 30_000,
    });
    /* The recovery ran later than the F9 did, and the page shows its own time
       (issue #854): what the F9 has written is in the document. */
    await setClock(page, [2026, 12, 23], [14, 0, 0]);
    expect(await kept(page, 'At 9:05:00 am')).toBe(true);
    /* And the recovered engine has a live clock again. */
    await pressF9(page);
    await expect.poll(() => documentText(page)).toBe('At 2:00:00 pm');
});

/** `Riyadh, ` and a date that was stored on 1 May 2026, the caret behind its
 *  day, on 24 December 2026. */
async function inTheDay(page: Page): Promise<void> {
    await boot(page);
    await setClock(page, [2026, 12, 24], [9, 5, 0]);
    const text = (t: string) => `<w:r><w:t xml:space="preserve">${t}</w:t></w:r>`;
    const date = `<w:fldSimple w:instr=" DATE \\@ &quot;dd/MM/yyyy&quot; ">${text('01/05/2026')}</w:fldSimple>`;
    await openDocx(page, `<w:p>${text('Riyadh, ')}${date}${text(' is it.')}</w:p>`);
    await caretAt(page, top(0, 10));
    await page.locator('textarea').first().focus();
}

test('a date of an earlier day corrected by hand starts from the one on the page, behind a crash too (#1350)', async ({
    page,
}) => {
    test.setTimeout(60_000);
    await inTheDay(page);
    for (const key of ['Backspace', 'Backspace', '2', '3']) await page.keyboard.press(key);
    await settle(page);
    expect(await documentText(page)).toBe('Riyadh, 23/12/2026 is it.');

    /* On another day the next key costs the worker its life: the recovery
       writes every key where it went. */
    await setClock(page, [2027, 1, 2], [9, 5, 0]);
    await caretAt(page, top(0, 10));
    await page.evaluate(() => (window as any).__engineClient.armTrap(1));
    await page.locator('textarea').first().focus();
    await page.keyboard.press('!');
    await page.waitForFunction(() => (window as any).__recovered === true, undefined, {
        timeout: 30_000,
    });
    await expect.poll(() => documentText(page)).toBe('Riyadh, 23!/12/2026 is it.');
});

test('F9 on a date that Enter has cut into two lines makes it one again (#1351)', async ({
    page,
}) => {
    await inTheDay(page);
    await page.keyboard.press('Enter');
    await settle(page);
    expect(await documentText(page)).toBe('Riyadh, 24\n/12/2026 is it.');
    await caretAt(page, top(1, 3));
    await pressF9(page);
    await expect.poll(() => documentText(page)).toBe('Riyadh, 24/12/2026 is it.');
    await page.keyboard.press('Control+z');
    await expect.poll(() => documentText(page)).toBe('Riyadh, 24\n/12/2026 is it.');
});

/** Page 1: a paragraph. Page 2: a one-row table, `Page ` in its first cell. */
const TABLE_ON_PAGE_2 = [
    '<w:p><w:r><w:t>First page</w:t></w:r></w:p>',
    '<w:p><w:pPr><w:pageBreakBefore/></w:pPr><w:r><w:t>Second page</w:t></w:r></w:p>',
    '<w:tbl><w:tblPr><w:tblW w:w="6000" w:type="dxa"/></w:tblPr>',
    '<w:tblGrid><w:gridCol w:w="3000"/><w:gridCol w:w="3000"/></w:tblGrid>',
    '<w:tr><w:tc><w:tcPr><w:tcW w:w="3000" w:type="dxa"/></w:tcPr>',
    '<w:p><w:r><w:t xml:space="preserve">Page </w:t></w:r></w:p></w:tc>',
    '<w:tc><w:tcPr><w:tcW w:w="3000" w:type="dxa"/></w:tcPr>',
    '<w:p><w:r><w:t>other</w:t></w:r></w:p></w:tc></w:tr></w:tbl>',
    '<w:p><w:r><w:t>After</w:t></w:r></w:p>',
    '<w:sectPr><w:pgSz w:w="11906" w:h="16838"/>',
    '<w:pgMar w:top="1440" w:right="1440" w:bottom="1440" w:left="1440" w:header="708" w:footer="708" w:gutter="0"/></w:sectPr>',
].join('');

test('a page number inserted in a table cell takes the page of the cell (#126)', async ({
    page,
}) => {
    await boot(page);
    await openDocx(page, TABLE_ON_PAGE_2);
    const cell = {
        path: {
            steps: [
                { kind: 'BLOCK', idx: 2 },
                { kind: 'CELL', row: 0, col: 0 },
                { kind: 'BLOCK', idx: 0 },
            ],
        },
        offset: 5,
    };
    await caretAt(page, cell);
    const cellText = page.locator('.a11y-mirror td').first();
    await expect(cellText).toHaveText('Page ');

    await insertField(page, 'Page Number');
    await expect(page.locator('.nge-fields__chip')).toHaveAttribute('title', 'PAGE');
    /* The page it stands on, before F9 stores it (issue #854). */
    await expect(cellText).toHaveText('Page 2');

    /* The caret is behind the field: typing continues the cell's text. */
    await page.keyboard.type(' ok');
    await expect(cellText).toHaveText('Page 2 ok');

    await pressF9(page);
    await expect(cellText).toHaveText('Page 2 ok');
    /* End reaches the end of the cell's line, not a shifted offset. */
    await page.keyboard.press('Home');
    await page.keyboard.press('End');
    await page.keyboard.type('!');
    await expect(cellText).toHaveText('Page 2 ok!');

    const xml = await savedXml(page);
    expect(textOf(xml)).toContain('Page 2 ok!');
    expect(xml).toMatch(/<w:tc>.*<w:instrText[^>]*>\s*PAGE\s*<\/w:instrText>.*<\/w:tc>/s);
});
