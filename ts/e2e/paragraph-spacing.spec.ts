import { readFileSync } from 'node:fs';
import { test, expect, type Locator, type Page } from '@playwright/test';
import { boot, documentText, openTab, settle } from './helpers/editor';
import { docxPackage, NS, REL, type Rel, sectPr, XML } from './helpers/picture-docx';
import { block, caretRectAt, client, drag, inCell, openDocx, selectionBoxes } from './helpers/tables';

/* Paragraph spacing and indents by Word's rules, through the REAL UI.
 *
 * - #826: the gap between two paragraphs is the LARGER of the space after the
 *   first and the space before the second (measured in Word for the web); we
 *   added them, so every document with headings ran long.
 * - #816: a header's paragraphs keep their spacing (they sat edge to edge).
 * - #818: "List Paragraph" items (`<w:contextualSpacing/>`) sit together;
 *   automatic gaps are 14 pt.
 * - #842: automatic gaps as Word's own page has them.
 * - #821: a table row the page cuts between two paragraphs.
 * - #819: `<w:ind w:left="0"/>` takes a style's indent back, the rest stays.
 * - #815: the Before / After boxes of the paragraph shelf, and the same two
 *   fields in the style dialog.
 *
 * The File menu opens `paragraph_spacing.docx`, real mouse drags select, and
 * the selection overlay's boxes (one per laid-out line) give the geometry;
 * the boxes are typed into. `__dispatch` only finds where to click (setup). */

const FIXTURE = readFileSync(
    new URL('../../crates/format-docx/tests/fixtures/paragraph_spacing.docx', import.meta.url),
);

/** A styles part that says nothing: no gap where a paragraph names none. */
const SILENT_STYLES = {
    rel: ['rId9', `${REL}styles`, 'styles.xml'] as Rel,
    xml: `${XML}<w:styles ${NS}/>`,
};

test.use({ viewport: { width: 1280, height: 1000 } });

const before = (page: Page): Locator => page.getByLabel('Spacing before (pt)', { exact: true });
const after = (page: Page): Locator => page.getByLabel('Spacing after (pt)', { exact: true });

/** CSS px per pt: a flush line's caret stands on the 1 in left margin. */
async function pxPerPt(page: Page): Promise<number> {
    const dpr = await page.evaluate(() => window.devicePixelRatio || 1);
    return (await caretRectAt(page, block(0))).x / dpr / 72;
}

/** Drag from the first letter of paragraph `from` to the end of `to`. */
async function dragOver(page: Page, from: number, to: number, length: number): Promise<void> {
    const a = await caretRectAt(page, block(from));
    const b = await caretRectAt(page, block(to), length);
    await drag(page, { x: a.x, y: a.y + a.h / 2 }, { x: b.x, y: b.y + b.h / 2 });
}

/** The gaps between the selected lines, in pt. */
async function gaps(page: Page, lines: number, ptPx: number): Promise<number[]> {
    const boxes = await selectionBoxes(page, lines);
    return boxes.slice(1).map((r, i) => (r.y - (boxes[i]!.y + boxes[i]!.h)) / ptPx);
}

function expectAll(got: number[], want: number[], what: string): void {
    expect(got, what).toHaveLength(want.length);
    got.forEach((g, i) => expect(g, `${what} ${i}`).toBeCloseTo(want[i]!, 0));
}

/** A real click on the first line of paragraph `i`. */
async function clickParagraph(page: Page, i: number): Promise<void> {
    const r = await caretRectAt(page, block(i), 1);
    const at = await client(page, r.x, r.y + r.h / 2);
    await page.mouse.click(at.x, at.y);
    await settle(page);
}

test('a document lays out with the larger gap, contextual and automatic spacing, and its own indents', async ({
    page,
}) => {
    test.setTimeout(60_000);
    await boot(page);
    await openDocx(page, 'paragraph_spacing.docx', FIXTURE);
    await expect.poll(() => documentText(page), { timeout: 15_000 }).toContain('Web cell');
    const ptPx = await pxPerPt(page);

    await dragOver(page, 0, 11, 'No first line'.length);
    expectAll(await gaps(page, 12, ptPx), [18, 4, 0, 0, 0, 14, 14, 14, 6, 8, 8], 'gap');
    const lines = await selectionBoxes(page, 12);
    const left = lines[0]!.x;
    expectAll(
        lines.map((r) => (r.x - left) / ptPx),
        [0, 0, 36, 36, 72, 36, 0, 0, 0, 54, 18, 36],
        'indent',
    );

    /* The header: double-click into it, select it, and its two paragraphs
       stand max(12, 6) pt apart. */
    const top = await client(page, 0, 0);
    await page.mouse.dblclick(top.x + 100 * ptPx, top.y + 42 * ptPx);
    await expect(page.locator('.story-band')).toBeVisible();
    await page.keyboard.press('ControlOrMeta+a');
    await settle(page);
    expectAll(await gaps(page, 2, ptPx), [12], 'header gap');
});

/** Word's own page (its reading view: the layout it prints), 12 pt lines, a 0
 *  beside every automatic switch: `[spacing, text, gap, off]`, `gap` the space
 *  above the line in pt and `off` the same with "Don't use HTML paragraph auto
 *  spacing" on. */
const AUTO = 'w:before="0" w:beforeAutospacing="1" w:after="0" w:afterAutospacing="1"';
const WORD_PAGE: Array<[spacing: string, text: string, gap: number, off: number]> = [
    [AUTO, 'first of the page', 0, 0],
    ['', 'plain', 14, 0],
    [AUTO, 'auto 1', 14, 0],
    [AUTO, 'auto 2', 14, 0],
    ['', 'plain', 14, 0],
    [AUTO, 'item 1', 14, 0],
    [AUTO, 'item 2', 0, 0],
    [AUTO, 'item 3', 0, 0],
    ['w:after="600"', '30 after', 14, 0],
    [AUTO, 'auto below 30', 30, 30],
    ['w:after="200"', '10 after', 14, 0],
    ['w:before="320"', '16 before', 16, 26],
];

function automaticDocx(off: boolean): Uint8Array {
    const paragraph = (spacing: string, text: string, before = ''): string =>
        `<w:p><w:pPr>${before}` +
        (text.startsWith('item')
            ? '<w:numPr><w:ilvl w:val="0"/><w:numId w:val="1"/></w:numPr>'
            : '') +
        `<w:spacing ${spacing} w:line="240" w:lineRule="exact"/></w:pPr>` +
        `<w:r><w:t>${text}</w:t></w:r></w:p>`;
    return docxPackage({
        body:
            WORD_PAGE.map(([spacing, text]) => paragraph(spacing, text)).join('') +
            paragraph(AUTO, 'first of page two', '<w:pageBreakBefore/>') +
            sectPr(1440),
        docRels: [
            ['rId1', `${REL}numbering`, 'numbering.xml'],
            ['rId2', `${REL}settings`, 'settings.xml'],
            SILENT_STYLES.rel,
        ],
        styles: SILENT_STYLES.xml,
        numbering:
            `${XML}<w:numbering ${NS}><w:abstractNum w:abstractNumId="0"><w:lvl w:ilvl="0">` +
            '<w:start w:val="1"/><w:numFmt w:val="decimal"/><w:lvlText w:val="%1."/><w:lvlJc w:val="left"/>' +
            '<w:pPr><w:ind w:left="720" w:hanging="360"/></w:pPr></w:lvl></w:abstractNum>' +
            '<w:num w:numId="1"><w:abstractNumId w:val="0"/></w:num></w:numbering>',
        settings:
            `${XML}<w:settings ${NS}><w:compat>` +
            `${off ? '<w:doNotUseHTMLParagraphAutoSpacing/>' : ''}</w:compat></w:settings>`,
    });
}

for (const off of [false, true]) {
    test(`automatic gaps measure like Word's page${off ? ' with them switched off' : ''}`, async ({
        page,
    }) => {
        test.setTimeout(60_000);
        await boot(page);
        await openDocx(page, 'automatic.docx', automaticDocx(off));
        await expect.poll(() => documentText(page), { timeout: 15_000 }).toContain('page two');
        const ptPx = await pxPerPt(page);
        await page.keyboard.press('ControlOrMeta+a');
        await settle(page);

        const want = WORD_PAGE.map((row) => (off ? row[3] : row[2]));
        expectAll(await gaps(page, want.length, ptPx), want.slice(1), 'gap');
        /* Neither page's first line stands below its 1 in margin. */
        const tops = await page.evaluate(() =>
            ['0', '1'].map((i) => {
                const sheet = document.querySelector(`.editor-page[data-page-index="${i}"]`)!;
                const line = sheet.querySelector('.selection-rect')!;
                const canvas = sheet.querySelector('canvas')!;
                return line.getBoundingClientRect().top - canvas.getBoundingClientRect().top;
            }),
        );
        expectAll(
            tops.map((px) => px / ptPx),
            [72, 72],
            'page top',
        );
    });
}

test('a row cut between two paragraphs opens the next page with the rest of their gap', async ({
    page,
}) => {
    /* Word's own page: 300 x 200 pt, 20 pt margins and lines. Five lines, then a
       row with two more (10 pt after) and three that ask for 20 pt before. */
    test.setTimeout(60_000);
    const lines = (n: number, name: string, spacing = ''): string =>
        `<w:p><w:pPr><w:spacing ${spacing} w:line="400" w:lineRule="exact"/></w:pPr><w:r>` +
        Array.from({ length: n }, (_, i) => `<w:t>${name} ${i + 1}</w:t>`).join('<w:br/>') +
        '</w:r></w:p>';
    const docx = docxPackage({
        docRels: [SILENT_STYLES.rel],
        styles: SILENT_STYLES.xml,
        body:
            lines(5, 'line') +
            '<w:tbl><w:tblPr><w:tblW w:w="5000" w:type="dxa"/></w:tblPr>' +
            '<w:tblGrid><w:gridCol w:w="5000"/></w:tblGrid><w:tr><w:tc>' +
            '<w:tcPr><w:tcW w:w="5000" w:type="dxa"/></w:tcPr>' +
            lines(2, 'above', 'w:after="200"') +
            lines(3, 'below', 'w:before="400"') +
            '</w:tc></w:tr></w:tbl><w:p/>' +
            '<w:sectPr><w:pgSz w:w="6000" w:h="4000"/><w:pgMar w:top="400" w:right="400" ' +
            'w:bottom="400" w:left="400" w:header="200" w:footer="200" w:gutter="0"/></w:sectPr>',
    });
    await boot(page);
    await openDocx(page, 'cut-row.docx', docx);
    await expect.poll(() => documentText(page), { timeout: 15_000 }).toContain('below 3');
    const dpr = await page.evaluate(() => window.devicePixelRatio || 1);
    const ptPx = (await caretRectAt(page, block(0))).x / dpr / 20;
    /* The five lines of the cell, selected with the keys from a real click:
       inside one cell the overlay has one box per line. */
    const start = await caretRectAt(page, inCell(block(1), 0, 0));
    await caretRectAt(page, block(0));
    const at = await client(page, start.x + 1, start.y + start.h / 2);
    await page.mouse.click(at.x, at.y);
    await settle(page);
    await page.keyboard.press('Home');
    for (let i = 0; i < 4; i++) await page.keyboard.press('Shift+ArrowDown');
    await page.keyboard.press('Shift+End');
    await settle(page);
    const tops = await page.evaluate(() =>
        ['0', '1'].map((i) => {
            const sheet = document.querySelector(`.editor-page[data-page-index="${i}"]`)!;
            const paper = sheet.querySelector('canvas')!.getBoundingClientRect().top;
            return [...sheet.querySelectorAll('.selection-rect')]
                .map((el) => el.getBoundingClientRect().top - paper)
                .sort((a, b) => a - b);
        }),
    );
    expectAll(
        tops[0]!.map((px) => px / ptPx),
        [120, 140],
        'first page, under the five lines of the body',
    );
    expectAll(
        tops[1]!.map((px) => px / ptPx),
        [30, 50, 70],
        'second page',
    );
});

test('the Before / After boxes read and set the selected paragraphs', async ({ page }) => {
    test.setTimeout(60_000);
    await boot(page);
    await openTab(page, 'Layout');
    await openDocx(page, 'paragraph_spacing.docx', FIXTURE);
    await expect.poll(() => documentText(page), { timeout: 15_000 }).toContain('Web cell');
    const ptPx = await pxPerPt(page);

    await clickParagraph(page, 0);
    await expect(before(page)).toHaveValue('0');
    await expect(after(page)).toHaveValue('8');
    await clickParagraph(page, 1);
    await expect(before(page)).toHaveValue('18');
    await expect(after(page)).toHaveValue('4');
    /* An automatic gap shows what it amounts to. */
    await clickParagraph(page, 6);
    await expect(before(page)).toHaveValue('14');

    /* Typed and committed with Enter: the text moves, focus is back in the
       document. */
    await clickParagraph(page, 0);
    await after(page).fill('30');
    await after(page).press('Enter');
    await settle(page);
    await page.keyboard.type('!');
    await expect.poll(() => documentText(page)).toContain('!');
    await dragOver(page, 0, 1, 'Heading'.length);
    expectAll(await gaps(page, 2, ptPx), [30], 'gap after 30');

    /* The two paragraphs differ: both boxes are blank. A value set there
       goes to both, and leaves the other side of each alone. */
    await expect(before(page)).toHaveValue('');
    await expect(after(page)).toHaveValue('');
    await before(page).fill('24');
    await before(page).press('Enter');
    await settle(page);
    await expect(before(page)).toHaveValue('24');
    await expect(after(page)).toHaveValue('');
    await clickParagraph(page, 1);
    await expect(before(page)).toHaveValue('24');
    await expect(after(page)).toHaveValue('4');

    /* The stepper goes by 6 pt; a blank box is no value. */
    await before(page).focus();
    await before(page).press('ArrowUp');
    await settle(page);
    await expect(before(page)).toHaveValue('30');
    await before(page).fill('');
    await before(page).press('Enter');
    await expect(before(page)).toHaveValue('30');

    /* Zero is a value: the heading's own gap goes, and one undo brings it
       back. */
    await after(page).fill('0');
    await after(page).press('Enter');
    await settle(page);
    await expect(after(page)).toHaveValue('0');
    await page.keyboard.press('ControlOrMeta+z');
    await settle(page);
    await expect(after(page)).toHaveValue('4');
});

/* ---- The boxes while the engine answers (#838) -------------------------- */

const input = (page: Page): Locator => page.locator('textarea[data-nge-hidden-input]');

/** An engine reply that says what the boxes already knew: the caret is where
 *  it was. Made to land while a box is being edited, so these specs do not
 *  depend on the machine's speed. Resolves once the shell has handled it. */
async function engineReplies(page: Page, paragraph: number): Promise<void> {
    await page.evaluate(async (steps) => {
        const caret = { path: { steps }, offset: 1 };
        const evt = await (window as any).__dispatch({
            type: 'SET_SELECTION',
            range: { start: caret, end: caret },
            caret,
        });
        if (evt.type !== 'SELECTION_CHANGED') throw new Error(evt.type);
        await new Promise((r) => requestAnimationFrame(() => requestAnimationFrame(r)));
    }, block(paragraph));
}

/** The gaps of paragraph `i` as the engine holds them (moves the caret). */
async function engineGaps(page: Page, i: number): Promise<{ before: number; after: number }> {
    return page.evaluate(async (steps) => {
        const at = { path: { steps }, offset: 0 };
        const evt = await (window as any).__dispatch({
            type: 'SET_SELECTION',
            range: { start: at, end: at },
            caret: at,
        });
        const { before_pt, after_pt } = evt.paragraph_spacing;
        return { before: before_pt, after: after_pt };
    }, block(i));
}

async function openedAt(page: Page, paragraph: number): Promise<void> {
    await boot(page);
    await openTab(page, 'Layout');
    await openDocx(page, 'paragraph_spacing.docx', FIXTURE);
    await expect.poll(() => documentText(page), { timeout: 15_000 }).toContain('Web cell');
    await clickParagraph(page, paragraph);
    await expect(after(page)).toHaveValue('8');
}

test('a reply that lands while a gap is being typed does not replace it', async ({ page }) => {
    await openedAt(page, 0);
    /* 2, reply, 4 is 24: neither the old 8 nor 84 / 824. */
    await after(page).click({ clickCount: 3 });
    await page.keyboard.type('2');
    await engineReplies(page, 0);
    await expect(after(page), 'the first digit stays').toHaveValue('2');
    await page.keyboard.type('4');
    await engineReplies(page, 0);
    await expect(after(page)).toHaveValue('24');
    /* The other box is nobody's: it keeps following the engine. */
    await expect(before(page)).toHaveValue('0');
    await page.keyboard.press('Enter');
    await expect(input(page), 'Enter hands the focus back').toBeFocused();
    await settle(page);
    await expect(after(page)).toHaveValue('24');
    expect(await engineGaps(page, 0)).toEqual({ before: 0, after: 24 });
});

test('a fraction goes through, with replies on every key: 7.5', async ({ page }) => {
    await openedAt(page, 0);
    await after(page).click({ clickCount: 3 });
    for (const key of '7.5') {
        await page.keyboard.type(key);
        await engineReplies(page, 0);
    }
    await expect(after(page)).toHaveValue('7.5');
    await page.keyboard.press('Enter');
    await settle(page);
    expect(await engineGaps(page, 0)).toEqual({ before: 0, after: 7.5 });
});

test('Escape puts the old gap back and returns to the document', async ({ page }) => {
    await openedAt(page, 0);
    await after(page).fill('40');
    await after(page).press('Escape');
    await expect(after(page)).toHaveValue('8');
    await expect(input(page)).toBeFocused();
    await settle(page);
    expect(await engineGaps(page, 0), 'nothing was applied').toEqual({ before: 0, after: 8 });
});

test('leaving the box applies what was typed, to the paragraph it was typed for', async ({
    page,
}) => {
    await openedAt(page, 9);
    /* A press on another paragraph takes the focus away. The gap is applied
       before the press is: the paragraph above it is where it was. */
    const target = await caretRectAt(page, block(0), 1);
    await clickParagraph(page, 9);
    await after(page).fill('30');
    const at = await client(page, target.x, target.y + target.h / 2);
    await page.mouse.click(at.x, at.y);
    await settle(page);
    expect(await engineGaps(page, 9)).toEqual({ before: 0, after: 30 });
    expect(await engineGaps(page, 0), 'the paragraph clicked').toEqual({ before: 0, after: 8 });
});

test('Enter on an untouched or a blank box changes nothing and takes no undo step', async ({
    page,
}) => {
    await openedAt(page, 0);
    /* One real edit, so an undo has something of its own to take back. */
    await before(page).fill('18');
    await before(page).press('Enter');
    await settle(page);
    /* The value it shows already... */
    await before(page).focus();
    await before(page).press('Enter');
    await expect(input(page)).toBeFocused();
    /* ...and, over two paragraphs that differ, a blank box. */
    await dragOver(page, 0, 1, 'Heading'.length);
    await expect(after(page)).toHaveValue('');
    await after(page).focus();
    await after(page).press('Enter');
    await expect(input(page)).toBeFocused();
    await settle(page);
    expect(await engineGaps(page, 0)).toEqual({ before: 18, after: 8 });
    expect(await engineGaps(page, 1)).toEqual({ before: 18, after: 4 });
    await page.keyboard.press('ControlOrMeta+z');
    await settle(page);
    expect(await engineGaps(page, 0), 'one undo is the real edit').toEqual({
        before: 0,
        after: 8,
    });
});

test('the style dialog sets the space before / after of a style', async ({ page }) => {
    test.setTimeout(60_000);
    await boot(page);
    await openDocx(page, 'paragraph_spacing.docx', FIXTURE);
    await expect.poll(() => documentText(page), { timeout: 15_000 }).toContain('Web cell');
    await clickParagraph(page, 1);
    await page.locator('.nge-styles__trigger').click();
    await page.getByRole('menuitem', { name: 'Edit style Heading 1' }).click();
    const dialog = page.getByRole('dialog');
    /* Typed key by key: a number box reads "42." as no value at all, and the
       field must not take the 42 away for it. */
    await dialog.getByLabel('Spacing before (pt)').click();
    await page.keyboard.type('42.5');
    await expect(dialog.getByLabel('Spacing before (pt)')).toHaveValue('42.5');
    /* Past Word's 1584 pt: refused in words, never another number. */
    const below = dialog.getByLabel('Spacing after (pt)');
    await below.click();
    await page.keyboard.type('2000');
    await dialog.getByRole('button', { name: 'Apply' }).click();
    await expect(dialog.getByRole('alert')).toHaveText('Spacing must be between 0 and 1584 pt.');
    await expect(below).toHaveValue('2000');
    await below.click({ clickCount: 3 });
    await page.keyboard.type('0');
    await dialog.getByRole('button', { name: 'Apply' }).click();
    await expect(dialog).toBeHidden();
    await settle(page);
    await expect(before(page)).toHaveValue('42.5');
    await expect(after(page)).toHaveValue('0');
    const ptPx = await pxPerPt(page);
    await dragOver(page, 0, 1, 'Heading'.length);
    expectAll(await gaps(page, 2, ptPx), [42.5], 'gap');
});
