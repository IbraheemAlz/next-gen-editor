import { test, expect, type Page } from '@playwright/test';
import { boot, documentText, ribbonTool, settle } from './helpers/editor';
import { mirrorRows } from './helpers/cells';
import { documentXml, readZipEntry, storedDocx } from './helpers/docx';

/* Issues #146 / #147 / #148 / #984 — the table of contents as in Word: from
 * the ribbon, with F9, and with Track Changes beside it. `__dispatch` only
 * opens a document, puts the caret somewhere and reads back. */

const dispatch = (page: Page, cmd: unknown): Promise<any> =>
    page.evaluate((c) => (window as any).__dispatch(c), cmd);

const heading = (text: string, level: number) =>
    `<w:p><w:pPr><w:pStyle w:val="Heading${level}"/></w:pPr><w:r><w:t>${text}</w:t></w:r></w:p>`;
const text = (words: string) => `<w:p><w:r><w:t>${words}</w:t></w:r></w:p>`;
const mark = (kind: string) => `<w:r><w:fldChar w:fldCharType="${kind}"/></w:r>`;
const code = (instruction: string) =>
    `<w:r><w:instrText xml:space="preserve"> ${instruction} </w:instrText></w:r>`;

async function open(page: Page, body: string): Promise<void> {
    const type = await page.evaluate(
        async (arr) =>
            (
                await (window as any).__dispatch({
                    type: 'OPEN_DOCUMENT',
                    bytes: new Uint8Array(arr),
                    format: 'docx',
                    name: 'contents.docx',
                })
            ).type,
        Array.from(storedDocx(documentXml(`${body}<w:sectPr/>`))),
    );
    expect(type).toBe('DOCUMENT_LOADED');
    await settle(page);
}

async function caret(page: Page, block: number, offset: number): Promise<void> {
    const at = { path: { steps: [{ kind: 'BLOCK', idx: block }] }, offset };
    await dispatch(page, { type: 'SET_SELECTION', range: { start: at, end: at }, caret: at });
    await settle(page);
    await page.locator('textarea').first().focus();
}

async function press(page: Page, key: string): Promise<void> {
    await page.locator('textarea').first().focus();
    await page.keyboard.press(key);
    await settle(page);
}

const lines = async (page: Page) => (await documentText(page)).split('\n');

async function savedPart(page: Page, part: string): Promise<string> {
    const evt = await page.evaluate(async () => {
        const evt = await (window as any).__dispatch({ type: 'SAVE_DOCX' });
        return evt.type === 'DOCUMENT_SAVED' ? Array.from(evt.bytes as Uint8Array) : null;
    });
    expect(evt).not.toBeNull();
    return readZipEntry(new Uint8Array(evt!), part);
}

const styleBox = (page: Page) => page.locator('.nge-styles__trigger');

test('the ribbon inserts one whose entries have the styles TOC 1-9, cells included', async ({
    page,
}) => {
    const cell = (content: string) => `<w:tc><w:tcPr/>${content}</w:tc>`;
    const table = `<w:tbl><w:tblPr/><w:tblGrid/><w:tr>${cell(heading('In a cell', 2))}${cell(text('beside'))}</w:tr></w:tbl>`;
    await boot(page);
    await open(page, [text('Contents'), heading('One', 1), table, heading('Two', 1)].join(''));
    await caret(page, 1, 0);
    await (await ribbonTool(page, 'References', 'Table of Contents')).click();
    await settle(page);
    expect((await lines(page)).slice(0, 5)).toEqual([
        'Contents',
        'One\t1',
        'In a cell\t1',
        'Two\t1',
        'One',
    ]);

    await caret(page, 2, 3);
    await expect(styleBox(page)).toContainText('TOC 2');
    const styles = await savedPart(page, 'word/styles.xml');
    expect(styles).toContain('<w:name w:val="toc 1"/>');
    expect(styles).toContain('<w:name w:val="toc 2"/>');
    expect(styles).not.toContain('<w:name w:val="toc 3"/>');

    /* One step, styles and all. */
    await press(page, 'Control+z');
    expect((await lines(page)).slice(0, 2)).toEqual(['Contents', 'One']);
});

test('F9 fills in one a program left empty, by the switches of its code', async ({ page }) => {
    const entry = [
        '<w:p><w:r><w:t>words</w:t></w:r>',
        mark('begin'),
        code('TC &quot;A marked place&quot; \\l 2'),
        mark('end'),
        '</w:p>',
    ].join('');
    const contents =
        '<w:p><w:fldSimple w:instr=" TOC \\o &quot;1-1&quot; \\f \\n &quot;2-2&quot; "><w:r><w:t>Update me</w:t></w:r></w:fldSimple></w:p>';
    await boot(page);
    await open(page, [contents, heading('One', 1), entry, heading('Below', 2)].join(''));
    expect(await lines(page)).toEqual(['Update me', 'One', 'words', 'Below']);
    await press(page, 'F9');
    const updated = ['One\t1', 'A marked place', 'One', 'words', 'Below'];
    expect(await lines(page)).toEqual(updated);
    const xml = await savedPart(page, 'word/document.xml');
    expect(xml).not.toContain('fldSimple');
    expect(xml).toContain('TC &quot;A marked place&quot; \\l 2');
});

/* Issue #1147 — Word puts it where the caret is, in a table cell too. */
test('one in a table cell: from the ribbon, and F9 keeps it up to date', async ({ page }) => {
    const cell = (content: string) => `<w:tc><w:tcPr/>${content}</w:tc>`;
    const table = `<w:tbl><w:tblPr/><w:tblGrid><w:gridCol w:w="4000"/><w:gridCol w:w="4000"/></w:tblGrid><w:tr>${cell(text('Contents'))}${cell(text('beside'))}</w:tr></w:tbl>`;
    await boot(page);
    await open(page, [table, heading('One', 1), heading('Two', 1)].join(''));
    /* The caret into paragraph `block` of the first cell. */
    const inCell = async (block: number, offset: number) => {
        const cell = { kind: 'CELL', row: 0, col: 0 };
        const steps = [{ kind: 'BLOCK', idx: 0 }, cell, { kind: 'BLOCK', idx: block }];
        const at = { path: { steps }, offset };
        await dispatch(page, { type: 'SET_SELECTION', range: { start: at, end: at }, caret: at });
        await settle(page);
    };
    await inCell(0, 8);
    await (await ribbonTool(page, 'References', 'Table of Contents')).click();
    await settle(page);
    expect(await mirrorRows(page)).toEqual([['Contents|One\t1|Two\t1', 'beside']]);

    /* A heading of the body becomes another one; F9 with the caret in the list. */
    await caret(page, 2, 3);
    await page.keyboard.type(' and a half');
    await settle(page);
    await inCell(2, 1);
    await press(page, 'F9');
    expect(await mirrorRows(page)).toEqual([['Contents|One\t1|Two and a half\t1', 'beside']]);
    const xml = await savedPart(page, 'word/document.xml');
    const saved = xml.slice(xml.indexOf('<w:tc>'), xml.indexOf('</w:tc>'));
    expect(saved).toContain('Contents');
    expect(saved).toContain('Two and a half');
    expect(saved.split('w:fldCharType="end"').length).toBe(
        saved.split('w:fldCharType="begin"').length,
    );

    /* The update, the letters, the list: each is taken back on its own. */
    await press(page, 'Control+z');
    expect(await mirrorRows(page)).toEqual([['Contents|One\t1|Two\t1', 'beside']]);
    await press(page, 'Control+z');
    expect((await lines(page)).slice(1)).toEqual(['One', 'Two']);
    await press(page, 'Control+z');
    expect(await mirrorRows(page)).toEqual([['Contents', 'beside']]);
});

test('it is still updated after tracked typing where it ends', async ({ page }) => {
    const contents = [
        `<w:p>${mark('begin')}${code('TOC \\o &quot;1-3&quot;')}${mark('separate')}<w:r><w:t>Old</w:t></w:r></w:p>`,
        `<w:p>${mark('end')}</w:p>`,
    ].join('');
    await boot(page);
    await open(page, [contents, heading('One', 1)].join(''));
    await (await ribbonTool(page, 'Review', 'Track changes')).click();
    await settle(page);
    await caret(page, 1, 0);
    await page.keyboard.type('x');
    await settle(page);
    await press(page, 'Backspace');
    await page.keyboard.type('Below');
    await settle(page);
    await press(page, 'F9');
    /* The entries are new, what was typed below them is there. */
    expect(await lines(page)).toEqual(['One\t1', 'Below', 'One']);
    const xml = await savedPart(page, 'word/document.xml');
    const marks = (kind: string) => xml.split(`fldCharType="${kind}"`).length;
    expect(marks('end')).toBe(marks('begin'));
});

/* Issue #1177 — for Word everything behind a `begin` without an `end` is the
 * result of that field, and an update there replaces it. */
test('a deletion over one end of the list leaves text, and no half field', async ({ page }) => {
    await boot(page);
    await open(page, [text('above'), heading('One', 1), heading('Two', 1)].join(''));
    await caret(page, 1, 0);
    await (await ribbonTool(page, 'References', 'Table of Contents')).click();
    await settle(page);

    /** The saved fields; the characters of each are there. */
    const fields = async () => {
        const xml = await savedPart(page, 'word/document.xml');
        const marks = (kind: string) => xml.split(`fldCharType="${kind}"`).length;
        expect(marks('separate')).toBe(marks('begin'));
        expect(marks('end')).toBe(marks('begin'));
        return Array.from(xml.matchAll(/<w:instrText[^>]*> *(\w+)/g), (code) => code[1]);
    };
    const whole = ['above', 'One\t1', 'Two\t1', 'One', 'Two'];
    const expectList = async () => {
        expect(await lines(page)).toEqual(whole);
        expect(await fields()).toEqual(['TOC', 'PAGEREF', 'PAGEREF']);
    };
    await expectList();
    for (const over of [
        /* Its last entry and the text below. */
        { from: [2, 3], steps: 4, left: ['above', 'One\t1', 'Twone', 'Two'], numbers: 1 },
        /* The text above and its first entry. */
        { from: [0, 4], steps: 3, left: ['abovne\t1', 'Two\t1', 'One', 'Two'], numbers: 2 },
    ]) {
        await caret(page, over.from[0]!, over.from[1]!);
        for (let i = 0; i < over.steps; i++) await press(page, 'Shift+ArrowRight');
        await press(page, 'Delete');
        expect(await lines(page)).toEqual(over.left);
        expect(await fields()).toEqual(Array(over.numbers).fill('PAGEREF'));
        await press(page, 'Control+z');
        await expectList();
    }
});

/* Issues #1171 / #1218 — a second list: one that begins where the first ends
 * used to end the engine at F9, and one inserted below rebuilt the first. */
test('a second list has its own place and leaves the first one alone', async ({ page }) => {
    const begin = (instruction: string) =>
        `${mark('begin')}${code(instruction)}${mark('separate')}`;
    const run = (words: string) => `<w:r><w:t>${words}</w:t></w:r>`;
    const number = `${begin('SEQ Figure \\* ARABIC')}${run('1')}${mark('end')}`;
    const label = '<w:r><w:t xml:space="preserve">Figure </w:t></w:r>';
    const caption = `<w:p><w:pPr><w:pStyle w:val="Caption"/></w:pPr>${label}${number}${run(': Boats')}</w:p>`;
    await boot(page);
    await open(
        page,
        [
            `<w:p>${begin('TOC \\o &quot;1-3&quot; \\h')}${run('Old')}</w:p>`,
            `<w:p>${mark('end')}${begin('TOC \\h \\c &quot;Figure&quot;')}${run('Old too')}</w:p>`,
            `<w:p>${mark('end')}</w:p>`,
            heading('One', 1),
            text('words'),
            caption,
        ].join(''),
    );
    await caret(page, 4, 5);
    await press(page, 'F9');
    const both = ['One\t1', 'Figure 1: Boats\t1', '', 'One', 'words', 'Figure 1: Boats'];
    expect(await lines(page)).toEqual(both);

    /* A new heading, and a third list below: the first two wait for F9. */
    await caret(page, 3, 3);
    await press(page, 'Enter');
    await page.keyboard.type('Two');
    await settle(page);
    await press(page, 'Control+Alt+Digit1');
    await caret(page, 5, 0);
    await (await ribbonTool(page, 'References', 'Table of Contents')).click();
    await settle(page);
    /* The caret is behind it. (Reading the lines selects them all.) */
    await page.keyboard.type('x');
    await settle(page);
    expect(await lines(page)).toEqual([
        ...both.slice(0, 4),
        'Two',
        'One\t1',
        'Two\t1',
        'xwords',
        'Figure 1: Boats',
    ]);
    await press(page, 'F9');
    expect((await lines(page)).slice(0, 3)).toEqual(['One\t1', 'Two\t1', 'Figure 1: Boats\t1']);
});
