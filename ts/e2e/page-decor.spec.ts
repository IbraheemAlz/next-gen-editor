import { test, expect, type Locator, type Page } from '@playwright/test';
import { documentXml, readZipEntry, storedDocx, stylesXml } from './helpers/docx';
import { boot, documentText, ribbonTool, scrollViewportTo, settle } from './helpers/editor';
import { decide, reviewRows, saveThroughFileMenu, setTracking } from './helpers/review';
import { block, caretRectAt, inCell, openDocx, p, tbl } from './helpers/tables';

/* Issue #865 - Layout > Page Borders and Layout > Line Numbers, as Word for
 * the web has them, and Drop Cap. Every change is a real click or key press on
 * the real menus and dialogs; what is on the page is read back from the
 * worker's own surface (headless Chrome never composites the interactive
 * canvas). */

/** Letter at 100 %, 1 in margins, CSS px. */
const PAGE_W = 816;
const PAGE_H = 1056;
const MARGIN = 96;
/** 11 pt Liberation Sans, no paragraph spacing. */
const LINE = 16.86;
const STYLES = stylesXml(
    '<w:docDefaults><w:rPrDefault><w:rPr>' +
        '<w:rFonts w:ascii="Liberation Sans" w:hAnsi="Liberation Sans"/><w:sz w:val="22"/>' +
        '</w:rPr></w:rPrDefault></w:docDefaults>',
);
const SENTENCE =
    'Here is a line of text that is long enough to be broken in a column of any width we try. ';
/** Two pages; the first paragraph is several lines long. */
const BODY = Array.from({ length: 18 }, (_, i) => p(`H${i}. ${SENTENCE.repeat(5)}`)).join('');

const letter = (inner = ''): string =>
    '<w:sectPr><w:pgSz w:w="12240" w:h="15840"/>' +
    '<w:pgMar w:top="1440" w:right="1440" w:bottom="1440" w:left="1440" ' +
    `w:header="720" w:footer="720" w:gutter="0"/>${inner}</w:sectPr>`;

async function openLetter(page: Page, sectPr = letter(), body = BODY): Promise<void> {
    await boot(page);
    await openDocx(page, 'layout.docx', storedDocx(documentXml(body + sectPr), STYLES));
    const last = body.slice(0, body.lastIndexOf('</w:t>')).split('>').pop()!;
    await expect.poll(() => documentText(page), { timeout: 15_000 }).toContain(last);
    await focusDocument(page);
    await page.keyboard.press('ControlOrMeta+Home');
    await settle(page);
}

const focusDocument = (page: Page): Promise<void> =>
    page.locator('textarea[data-nge-hidden-input]').focus();

async function undo(page: Page): Promise<void> {
    await focusDocument(page);
    await page.keyboard.press('ControlOrMeta+z');
    await settle(page);
}

const savedXml = async (page: Page): Promise<string> =>
    readZipEntry(await saveThroughFileMenu(page), 'word/document.xml');

/* ---- what is painted ---------------------------------------------------- */

type Rgb = [number, number, number];

/** Pixels of page `idx`, on white paper. */
async function painted(
    page: Page,
    idx: number,
    points: { x: number; y: number }[],
): Promise<Rgb[]> {
    const read: ([number, number, number, number] | null)[] = await page.evaluate(
        ([i, at]) => (window as any).__engineClient.probePagePixels(i, at),
        [idx, points] as const,
    );
    return read.map((px) => {
        if (px === null) throw new Error(`page ${idx} is not painted`);
        const [r, g, b, a] = px;
        const on = (c: number) => Math.round(255 - (a / 255) * (255 - c));
        return [on(r), on(g), on(b)];
    });
}

const isInk = (c: Rgb): boolean => Math.min(...c) < 200;

type Side = 'top' | 'left' | 'bottom' | 'right';
const SIDES: readonly Side[] = ['top', 'left', 'bottom', 'right'];

/** The page border on one side, met on a walk across the middle of it: how
 *  many strokes, how thick in all, and the colour in the middle of the first.
 *  Word draws it 24 pt = 32 px inside the page's edge. */
async function borderAt(
    page: Page,
    idx: number,
    side: Side,
): Promise<{ strokes: number; px: number; color: Rgb | undefined }> {
    const walk = Array.from({ length: 24 }, (_, i) => 20 + i);
    const got = await painted(
        page,
        idx,
        walk.map((d) => {
            if (side === 'top') return { x: PAGE_W / 2, y: d };
            if (side === 'bottom') return { x: PAGE_W / 2, y: PAGE_H - 1 - d };
            return { x: side === 'left' ? d : PAGE_W - 1 - d, y: PAGE_H / 2 };
        }),
    );
    const ink = got.map(isInk);
    const first = ink.indexOf(true);
    const length = ink.slice(first).findIndex((v) => !v);
    return {
        strokes: ink.filter((v, i) => v && !ink[i - 1]).length,
        px: ink.filter(Boolean).length,
        color: first < 0 ? undefined : got[first + Math.floor(length / 2)],
    };
}

async function framed(page: Page, idx: number): Promise<Side[]> {
    const out: Side[] = [];
    for (const side of SIDES) {
        if ((await borderAt(page, idx, side)).strokes > 0) out.push(side);
    }
    return out;
}

/** Where the number of line `n` (from 0) is painted on page `idx`: its ink in
 *  the left or the right margin, `undefined` for none. A stroke as tall as the
 *  line is no digit but the bar beside a tracked change (#47). */
async function numberAt(
    page: Page,
    idx: number,
    n: number,
    margin: 'left' | 'right' = 'left',
): Promise<{ left: number; right: number } | undefined> {
    const from = margin === 'left' ? 4 : PAGE_W - MARGIN + 4;
    const xs = Array.from({ length: MARGIN - 8 }, (_, i) => from + i);
    const ys = Array.from({ length: 12 }, (_, i) => Math.round(MARGIN + n * LINE + 2 + i));
    const got = await painted(page, idx, xs.flatMap((x) => ys.map((y) => ({ x, y }))));
    const inked = xs.filter((_, i) => {
        const column = got.slice(i * ys.length, (i + 1) * ys.length);
        return column.some(isInk) && !column.every(isInk);
    });
    if (inked.length === 0) return undefined;
    return { left: inked[0]!, right: inked[inked.length - 1]! + 1 };
}

/** How many digits line `n` is numbered with (a digit is 8 px wide). */
async function digits(page: Page, idx: number, n: number): Promise<number> {
    const at = await numberAt(page, idx, n);
    return at === undefined ? 0 : Math.ceil((at.right - at.left) / 8.2);
}

/** Bring page 2 into view, so that it is painted. */
async function showPage2(page: Page): Promise<void> {
    await scrollViewportTo(page, 700);
    await expect(page.locator('.editor-page[data-page-index="1"] canvas')).toBeVisible();
    await expect
        .poll(() => painted(page, 1, [{ x: 1, y: 1 }]).then(() => true, () => false))
        .toBe(true);
}

/* ---- the menus ---------------------------------------------------------- */

const bordersButton = (page: Page) => ribbonTool(page, 'Layout', 'Page Borders');
const numbersButton = (page: Page) => ribbonTool(page, 'Layout', 'Line Numbers');
const dropCapButton = (page: Page) => ribbonTool(page, 'Insert', 'Drop Cap');
const item = (page: Page, name: string): Locator =>
    page
        .getByRole('menuitem', { name, exact: true })
        .or(page.getByRole('menuitemradio', { name, exact: true }))
        .or(page.getByRole('menuitemcheckbox', { name, exact: true }));

/** The names and the checked ones of the open menu. */
async function menuItems(page: Page): Promise<{ names: string[]; checked: string[] }> {
    const read = await page
        .getByRole('menu')
        .locator('[role^="menuitem"]')
        .evaluateAll((els) =>
            els.map((el) => ({
                name: el.getAttribute('aria-label') ?? el.textContent!.trim(),
                checked: el.getAttribute('aria-checked') === 'true',
            })),
        );
    return {
        names: read.map((r) => r.name),
        checked: read.filter((r) => r.checked).map((r) => r.name),
    };
}

async function checkedIn(page: Page, trigger: Locator): Promise<string[]> {
    await trigger.click();
    const { checked } = await menuItems(page);
    await page.keyboard.press('Escape');
    await expect(page.getByRole('menu')).toHaveCount(0);
    return checked;
}

/** Open `trigger`'s menu and choose along `path` (a list inside a list). */
async function choose(page: Page, trigger: Locator, ...path: string[]): Promise<void> {
    await trigger.click();
    for (const name of path) await item(page, name).click();
    await expect(page.getByRole('menu')).toHaveCount(0);
    await settle(page);
}

const line = (side: string, val: string, sz: number, color = ''): string =>
    `<w:${side} w:val="${val}" w:sz="${sz}" w:space="24"${color && ` w:color="${color}"`}/>`;

test('Page Borders: the box, its line, its pages, and gone again, one step each (#865)', async ({
    page,
}) => {
    test.setTimeout(90_000);
    await openLetter(page);
    await showPage2(page);
    expect(await framed(page, 0)).toEqual([]);

    await (await bordersButton(page)).click();
    expect(await menuItems(page)).toEqual({
        names: [
            'Box',
            'Shadow',
            'Bottom border',
            'Top border',
            'Left border',
            'Right border',
            'Weight',
            'Style',
            'Color',
            'Whole document',
            'Only first page',
            'All except first page',
            'Remove Page Border',
        ],
        checked: ['Whole document'],
    });
    await expect(item(page, 'Remove Page Border')).toBeDisabled();
    await item(page, 'Box').click();
    await settle(page);
    expect(await framed(page, 0)).toEqual(SIDES);
    expect(await framed(page, 1), 'page 2 of the whole document').toEqual(SIDES);
    expect((await borderAt(page, 0, 'left')).px, 'a new line is 1 pt').toBeLessThanOrEqual(2);

    /* The line: 3 pt = 4 px, dark red, double. */
    await choose(page, await bordersButton(page), 'Weight', '3 pt');
    expect(await borderAt(page, 0, 'left')).toEqual({ strokes: 1, px: 4, color: [0, 0, 0] });
    await choose(page, await bordersButton(page), 'Color', 'Dark red');
    expect((await borderAt(page, 0, 'top')).color).toEqual([192, 0, 0]);
    await choose(page, await bordersButton(page), 'Style', 'Double');
    expect((await borderAt(page, 0, 'right')).strokes).toBe(2);

    /* One side off, then the first page only. */
    await choose(page, await bordersButton(page), 'Left border');
    expect(await framed(page, 0)).toEqual(['top', 'bottom', 'right']);
    await choose(page, await bordersButton(page), 'Only first page');
    expect(await framed(page, 0)).toEqual(['top', 'bottom', 'right']);
    expect(await framed(page, 1)).toEqual([]);
    expect(await checkedIn(page, await bordersButton(page))).toEqual([
        'Bottom border',
        'Top border',
        'Right border',
        'Only first page',
    ]);
    const xml = await savedXml(page);
    const C = 'C00000';
    expect(xml).toContain(
        `<w:pgBorders w:display="firstPage" w:offsetFrom="page">${line('top', 'double', 24, C)}` +
            `${line('bottom', 'double', 24, C)}${line('right', 'double', 24, C)}</w:pgBorders>`,
    );

    await choose(page, await bordersButton(page), 'Remove Page Border');
    expect(await framed(page, 0)).toEqual([]);
    expect(await savedXml(page)).not.toContain('pgBorders');

    /* Every choice was one step. */
    await undo(page);
    expect(await framed(page, 0)).toEqual(['top', 'bottom', 'right']);
    await undo(page);
    expect(await framed(page, 1)).toEqual(['top', 'bottom', 'right']);
    await undo(page);
    expect(await framed(page, 0)).toEqual(SIDES);
    await undo(page);
    expect((await borderAt(page, 0, 'right')).strokes).toBe(1);
    for (let i = 0; i < 3; i += 1) await undo(page);
    expect(await framed(page, 0)).toEqual([]);
});

test('Page Borders by keyboard; a list that has no room opens to the other side (#865)', async ({
    page,
}) => {
    test.setTimeout(60_000);
    await openLetter(page);
    await (await bordersButton(page)).focus();
    await page.keyboard.press('Enter');
    await page.keyboard.press('Home');
    await expect(item(page, 'Box')).toBeFocused();
    await page.keyboard.press('Enter');
    await settle(page);
    expect(await framed(page, 0)).toEqual(SIDES);

    await expect(await bordersButton(page)).toBeFocused();
    await page.keyboard.press('Enter');
    await page.keyboard.press('Home');
    for (let i = 0; i < 6; i += 1) await page.keyboard.press('ArrowDown');
    await expect(item(page, 'Weight')).toBeFocused();
    await page.keyboard.press('ArrowRight');
    await expect(item(page, '1 pt'), 'opens on what the line has').toBeFocused();
    await page.keyboard.press('ArrowLeft');
    await expect(item(page, 'Weight')).toBeFocused();
    await page.keyboard.press('ArrowRight');
    for (let i = 0; i < 5; i += 1) await page.keyboard.press('ArrowDown');
    await expect(item(page, '6 pt')).toBeFocused();
    await page.keyboard.press('Enter');
    await expect(page.getByRole('menu')).toHaveCount(0);
    await settle(page);
    expect((await borderAt(page, 0, 'bottom')).px).toBe(8);

    /* Wherever the toolbar puts the button, the whole list is in the window. */
    const flipped: boolean[] = [];
    for (const width of [1280, 1100, 950, 800, 700]) {
        await page.setViewportSize({ width, height: 800 });
        await (await bordersButton(page)).click();
        await item(page, 'Style').click();
        const list = page.getByRole('menu').filter({ has: page.getByText('Dashed') }).last();
        const box = (await list.boundingBox())!;
        expect(box.x, `${width} px: the start`).toBeGreaterThanOrEqual(0);
        expect(box.x + box.width, `${width} px: the end`).toBeLessThanOrEqual(width);
        flipped.push((await list.getAttribute('data-flip')) !== null);
        await page.keyboard.press('Escape');
        await page.keyboard.press('Escape');
        await expect(page.getByRole('menu')).toHaveCount(0);
    }
    expect(flipped, 'one of the widths needs the other side').toContain(true);
});

test('Line Numbers: continuous, per page, none, and a paragraph left out (#865)', async ({
    page,
}) => {
    test.setTimeout(60_000);
    await openLetter(page);
    await showPage2(page);
    expect(await numberAt(page, 0, 0)).toBeUndefined();

    await (await numbersButton(page)).click();
    expect(await menuItems(page)).toEqual({
        names: [
            'None',
            'Continuous',
            'Restart Each Page',
            'Restart Each Section',
            'Suppress for Current Paragraph',
            'Line Numbering Options...',
        ],
        checked: ['None'],
    });
    await item(page, 'Continuous').click();
    await settle(page);
    const one = (await numberAt(page, 0, 0))!;
    /* Word's automatic distance: 0.25 in from the text. */
    expect(Math.abs(one.right - (MARGIN - 24))).toBeLessThanOrEqual(2);
    expect(await digits(page, 0, 0)).toBe(1);
    expect(await digits(page, 0, 11), 'line 12').toBe(2);
    expect(await digits(page, 1, 0), 'the count goes on').toBe(2);
    expect(await checkedIn(page, await numbersButton(page))).toEqual(['Continuous']);

    await choose(page, await numbersButton(page), 'Restart Each Page');
    expect(await digits(page, 1, 0), 'page 2 starts at 1').toBe(1);
    expect(await checkedIn(page, await numbersButton(page))).toEqual(['Restart Each Page']);

    /* The caret is in the first paragraph. */
    await choose(page, await numbersButton(page), 'Suppress for Current Paragraph');
    expect(await numberAt(page, 0, 0)).toBeUndefined();
    expect(await checkedIn(page, await numbersButton(page))).toEqual([
        'Restart Each Page',
        'Suppress for Current Paragraph',
    ]);
    const xml = await savedXml(page);
    expect(xml.match(/<w:suppressLineNumbers\/>/g)).toHaveLength(1);
    expect(xml).toMatch(/<w:lnNumType w:countBy="1"\/>/);

    await choose(page, await numbersButton(page), 'Suppress for Current Paragraph');
    expect(await digits(page, 0, 0)).toBe(1);
    await choose(page, await numbersButton(page), 'None');
    expect(await numberAt(page, 0, 0)).toBeUndefined();

    /* None, counted again, suppressed, per page: one step each. */
    await undo(page);
    expect(await digits(page, 0, 0)).toBe(1);
    await undo(page);
    expect(await numberAt(page, 0, 0)).toBeUndefined();
    await undo(page);
    expect(await digits(page, 0, 0)).toBe(1);
    await undo(page);
    expect(await digits(page, 1, 0), 'continuous again').toBe(2);
});

test('Line Numbering Options: closed until it is on, one step for OK, nothing for Cancel (#865)', async ({
    page,
}) => {
    test.setTimeout(60_000);
    await openLetter(page);
    const dialog = page.getByRole('dialog', { name: 'Line Numbers' });
    const field = (name: string) => dialog.getByLabel(name, { exact: true });
    const open = async () => {
        await (await numbersButton(page)).click();
        await item(page, 'Line Numbering Options...').click();
        await expect(dialog).toBeVisible();
    };
    const ok = dialog.getByRole('button', { name: 'OK' });

    await open();
    await expect(field('Add line numbering')).not.toBeChecked();
    await expect(field('Start at')).toHaveValue('1');
    await expect(field('From text (in)')).toHaveAttribute('placeholder', 'Auto');
    await expect(field('Count by')).toHaveValue('1');
    await expect(field('Restart each page')).toBeChecked();
    for (const name of ['Start at', 'From text (in)', 'Count by', 'Continuous']) {
        await expect(field(name)).toBeDisabled();
    }
    await field('Add line numbering').check();
    await expect(field('Start at')).toBeEnabled();
    await field('Start at').fill('10');
    await field('From text (in)').fill('0.5');
    await field('Count by').fill('5');
    await field('Continuous').check();
    await dialog.getByRole('button', { name: 'Cancel' }).click();
    await settle(page);
    expect(await numberAt(page, 0, 0), 'Cancel').toBeUndefined();

    await open();
    await expect(field('Add line numbering'), 'the draft is gone').not.toBeChecked();
    await field('Add line numbering').check();
    await field('Start at').fill('10');
    await field('From text (in)').fill('0.5');
    /* What Word does not take stays in the dialog, with the reason. */
    await field('Count by').fill('101');
    await page.keyboard.press('Enter');
    await expect(dialog.getByRole('alert')).toHaveText('Enter a step from 1 to 100.');
    await expect(field('Count by')).toHaveValue('1');
    await field('Count by').fill('5');
    await field('Continuous').check();
    await ok.click();
    await expect(dialog).toHaveCount(0);
    await settle(page);

    const ten = (await numberAt(page, 0, 0))!;
    expect(Math.abs(ten.right - (MARGIN - 48)), '0.5 in from the text').toBeLessThanOrEqual(2);
    expect(await digits(page, 0, 0)).toBe(2);
    expect(await numberAt(page, 0, 1), 'line 11 shows none').toBeUndefined();
    expect(await digits(page, 0, 5), 'line 15 does').toBe(2);
    expect(await savedXml(page)).toContain(
        '<w:lnNumType w:countBy="5" w:start="9" w:distance="720" w:restart="continuous"/>',
    );

    /* It opens on what the section has. */
    await open();
    await expect(field('Add line numbering')).toBeChecked();
    await expect(field('Start at')).toHaveValue('10');
    await expect(field('From text (in)')).toHaveValue('0.5');
    await expect(field('Count by')).toHaveValue('5');
    await expect(field('Continuous')).toBeChecked();
    await page.keyboard.press('Escape');
    await undo(page);
    expect(await numberAt(page, 0, 0), 'one step').toBeUndefined();
});

test('A right-to-left section: numbers on the right, "Left border" stays the left one (#865)', async ({
    page,
}) => {
    await openLetter(page, letter('<w:bidi/>'));
    await choose(page, await numbersButton(page), 'Restart Each Page');
    expect(await numberAt(page, 0, 0, 'left')).toBeUndefined();
    const one = (await numberAt(page, 0, 0, 'right'))!;
    expect(Math.abs(one.left - (PAGE_W - MARGIN + 24))).toBeLessThanOrEqual(2);
    await choose(page, await bordersButton(page), 'Left border');
    expect(await framed(page, 0)).toEqual(['left']);
});

test('Track Changes records the borders, the numbers and the paragraph (#967)', async ({ page }) => {
    test.setTimeout(60_000);
    await openLetter(page, letter('<w:lnNumType w:countBy="1"/>'));
    const before = await savedXml(page);
    await setTracking(page, true);
    await choose(page, await bordersButton(page), 'Box');
    await choose(page, await numbersButton(page), 'None');
    expect(await framed(page, 0)).toEqual(SIDES);
    expect(await numberAt(page, 0, 0)).toBeUndefined();
    /* A section has one record, whatever was done to it. */
    await expect(reviewRows(page)).toHaveCount(1);
    await expect(reviewRows(page)).toContainText('Section formatted');
    const [, was] = (await savedXml(page)).split('<w:sectPrChange ');
    expect(was).toContain('<w:lnNumType w:countBy="1"/>');
    expect(was).not.toContain('pgBorders');
    /* Made one by one, taken back one by one. */
    await undo(page);
    expect(await digits(page, 0, 0)).toBe(1);
    expect(await framed(page, 0)).toEqual(SIDES);

    await decide(reviewRows(page).first(), 'Reject');
    await expect(reviewRows(page)).toHaveCount(0);
    expect(await framed(page, 0)).toEqual([]);
    expect(await digits(page, 0, 0)).toBe(1);
    expect(await savedXml(page)).toBe(before);

    /* What a paragraph is kept out of is the paragraph's. */
    await choose(page, await numbersButton(page), 'Suppress for Current Paragraph');
    expect(await numberAt(page, 0, 0)).toBeUndefined();
    await expect(reviewRows(page)).toContainText('Paragraph formatted');
    await decide(reviewRows(page).first(), 'Reject');
    await expect(reviewRows(page)).toHaveCount(0);
    expect(await digits(page, 0, 0)).toBe(1);

    /* What cannot be recorded says so. */
    const closed = 'This change cannot be tracked yet: turn off Track Changes first';
    await expect(await dropCapButton(page)).toBeDisabled();
    await expect(await dropCapButton(page)).toHaveAttribute('title', closed);
    await setTracking(page, false);
    await expect(await bordersButton(page)).toBeEnabled();
});

/* ---- Drop Cap ------------------------------------------------------------ */

/** The tallest unbroken vertical stroke at the top of page 1, in the columns
 *  from `x` on: a letter of the text is at most 15 px tall. */
async function tallest(page: Page, x: number, width = 56, rows = 64): Promise<number> {
    const top = MARGIN - 4;
    const got = await painted(
        page,
        0,
        Array.from({ length: width * rows }, (_, i) => ({
            x: x + Math.floor(i / rows),
            y: top + (i % rows),
        })),
    );
    let best = 0;
    let run = 0;
    got.forEach((c, i) => {
        run = isInk(c) ? (i % rows === 0 ? 1 : run + 1) : 0;
        best = Math.max(best, run);
    });
    return best;
}

/** A capital of the text is 10.1 px tall: the letter that stands `n` lines
 *  tall reaches from its top to the baseline of line `n`. */
const lettersHeight = (n: number): number => (n - 1) * LINE + 10.1;
const DROPPED = (lines: number, kind = 'drop', space = '', anchor = 'text'): string =>
    `<w:framePr w:dropCap="${kind}" w:lines="${lines}"${space} w:wrap="around" ` +
    `w:vAnchor="text" w:hAnchor="${anchor}"/>`;

/** The caret `n` steps into the document (`documentText` selects it all). */
async function caretAfter(page: Page, n: number): Promise<void> {
    await focusDocument(page);
    await page.keyboard.press('ControlOrMeta+Home');
    for (let i = 0; i < n; i++) await page.keyboard.press('ArrowRight');
    await settle(page);
}

test('Drop Cap: dropped, in margin and gone, the caret stays at its character (#865)', async ({
    page,
}) => {
    test.setTimeout(60_000);
    await openLetter(page);
    const source = await savedXml(page);
    expect(await tallest(page, MARGIN)).toBeLessThan(16);
    await caretAfter(page, 3);
    await (await dropCapButton(page)).click();
    expect(await menuItems(page)).toEqual({
        names: ['None', 'Dropped', 'In margin', 'Drop Cap Options...'],
        checked: ['None'],
    });
    await item(page, 'Dropped').click();
    await settle(page);
    const three = await tallest(page, MARGIN);
    expect(Math.abs(three - lettersHeight(3))).toBeLessThanOrEqual(2);
    expect(await checkedIn(page, await dropCapButton(page))).toEqual(['Dropped']);
    expect(await savedXml(page)).toContain(DROPPED(3));

    /* The caret was behind "H0.". */
    await focusDocument(page);
    await page.keyboard.type('xyz');
    await settle(page);
    expect(await documentText(page)).toMatch(/^H\n0\.xyz Here is/);
    await undo(page);
    expect(await documentText(page)).toMatch(/^H\n0\. Here is/);

    /* The lines beside the letter are the text's own to click (#1047). */
    const beside = { x: MARGIN + 200, y: MARGIN + 1.5 * LINE };
    await page.locator('.editor-canvas').first().click({ position: beside });
    await page.keyboard.type('QQ');
    await settle(page);
    expect(await documentText(page)).toMatch(/^H\n0\. Here is[^\n]*QQ/);
    await undo(page);

    await caretAfter(page, 0);
    await choose(page, await dropCapButton(page), 'In margin');
    expect(await tallest(page, MARGIN), 'the text is where it was').toBeLessThan(16);
    expect(Math.abs((await tallest(page, MARGIN - 56)) - three)).toBeLessThanOrEqual(1);
    expect(await savedXml(page)).toContain(DROPPED(3, 'margin', '', 'page'));

    await choose(page, await dropCapButton(page), 'None');
    expect(await documentText(page)).toMatch(/^H0\. Here is/);
    expect(await savedXml(page)).toBe(source);

    /* None, in margin, dropped: one step each. */
    await undo(page);
    expect(await tallest(page, MARGIN - 56)).toBeGreaterThan(40);
    await undo(page);
    expect(await tallest(page, MARGIN)).toBeGreaterThan(40);

    /* Backspace in front of the text: the letter goes back. */
    await caretAfter(page, 2);
    await page.keyboard.press('Backspace');
    await settle(page);
    expect(await documentText(page)).toMatch(/^H0\. Here is/);
    expect(await tallest(page, MARGIN)).toBeLessThan(16);
    await undo(page);
    await undo(page);
    expect(await documentText(page), 'as it was opened').toMatch(/^H0\. Here is/);
    await expect(page.getByRole('button', { name: 'Undo', exact: true })).toBeDisabled();
});

test('Drop Cap Options: lines, distance and font in one step (#865)', async ({ page }) => {
    test.setTimeout(60_000);
    await openLetter(page);
    const dialog = page.getByRole('dialog', { name: 'Drop Cap' });
    const field = (name: string) => dialog.getByLabel(name, { exact: true });
    const open = async () => {
        await (await dropCapButton(page)).click();
        await item(page, 'Drop Cap Options...').click();
        await expect(dialog).toBeVisible();
    };

    await open();
    await expect(field('None')).toBeChecked();
    await expect(field('Font')).toHaveValue('');
    await expect(field('Lines to drop')).toHaveValue('3');
    await expect(field('Distance from text (in)')).toHaveValue('0');
    for (const name of ['Font', 'Lines to drop', 'Distance from text (in)']) {
        await expect(field(name)).toBeDisabled();
    }
    await field('Dropped').check();
    /* What Word does not take stays in the dialog, with the reason. */
    await field('Lines to drop').fill('11');
    await page.keyboard.press('Enter');
    await expect(dialog.getByRole('alert')).toHaveText('Enter a number of lines from 1 to 10.');
    await expect(field('Lines to drop')).toHaveValue('3');
    /* A font that is loaded when it is chosen. */
    await field('Font').selectOption({ label: 'Liberation Serif' });
    await field('Lines to drop').fill('2');
    await field('Distance from text (in)').fill('0.25');
    await dialog.getByRole('button', { name: 'OK' }).click();
    await expect(dialog).toHaveCount(0);
    await settle(page);

    expect(Math.abs((await tallest(page, MARGIN)) - lettersHeight(2))).toBeLessThanOrEqual(2);
    const xml = await savedXml(page);
    expect(xml).toContain(DROPPED(2, 'drop', ' w:hSpace="360"'));
    const letterRun = /<w:r>(?:(?!<\/w:r>).)*<w:t[^>]*>H<\/w:t><\/w:r>/s.exec(xml)![0];
    expect(letterRun).toContain('w:ascii="Liberation Serif"');
    /* The text keeps 0.25 in from the letter. */
    const text = await caretRectAt(page, block(1));
    const ratio = await page.evaluate(() => window.devicePixelRatio);
    expect(text.x / ratio).toBeGreaterThan(MARGIN + 24 + 20);

    /* It opens on what the paragraph has. */
    await open();
    await expect(field('Dropped')).toBeChecked();
    await expect(field('Font')).toHaveValue('liberation-serif');
    await expect(field('Lines to drop')).toHaveValue('2');
    await expect(field('Distance from text (in)')).toHaveValue('0.25');
    await page.keyboard.press('Escape');
    await undo(page);
    expect(await documentText(page), 'one step').toMatch(/^H0\. Here is/);
});

test('A right-to-left paragraph has its drop cap on the right (#865)', async ({ page }) => {
    const arabic = 'انتهى العمل على هذا النص الطويل الذي يملأ أكثر من سطر واحد في الصفحة. '.repeat(6);
    await openLetter(page, letter(), p(arabic, '<w:bidi/>') + p('Two'));
    const [start, end] = [PAGE_W - MARGIN - 56, PAGE_W - MARGIN];
    await choose(page, await dropCapButton(page), 'Dropped');
    expect(await tallest(page, start)).toBeGreaterThan(30);
    expect(await tallest(page, MARGIN)).toBeLessThan(24);
    await choose(page, await dropCapButton(page), 'In margin');
    expect(await tallest(page, end)).toBeGreaterThan(30);
    expect(await tallest(page, start)).toBeLessThan(24);
    await choose(page, await dropCapButton(page), 'None');
    expect(await documentText(page)).toContain(arabic.trim());
});

/* The mark of the right-to-left line is in the taller Arabic face: the letter
 * is as tall as the lines of the text all the same. */
for (const [where, pPr, x] of [
    ['one line', '', MARGIN],
    ['one right-to-left line', '<w:bidi/>', PAGE_W - MARGIN - 56],
] as const) {
    test(`A drop cap on ${where} hangs beside it, what follows runs beside it too (#865)`, async ({
        page,
    }) => {
        await openLetter(page, letter(), p('Hello world', pPr) + p(SENTENCE.repeat(5)));
        await choose(page, await dropCapButton(page), 'Dropped');
        const tall = await tallest(page, x, 56, 100);
        expect(Math.abs(tall - lettersHeight(3)), `${tall} px`).toBeLessThanOrEqual(2);
        const next = await caretRectAt(page, block(2));
        expect(next.y).toBeGreaterThan(MARGIN + LINE - 1);
        expect(next.y).toBeLessThan(MARGIN + 2 * LINE);
        await undo(page);
        expect(await documentText(page)).toMatch(/^Hello world\nHere is/);
    });
}

test('Drop Cap says where there can be none (#865)', async ({ page }) => {
    await openLetter(
        page,
        letter(),
        p(' A space comes first') + tbl([4680], [[p('Cell text')]]) + p('Last'),
    );
    const why = /begins with a letter, outside lists, tables and headers/;
    await expect(await dropCapButton(page)).toBeDisabled();
    await expect(await dropCapButton(page)).toHaveAttribute('title', why);
    await caretRectAt(page, inCell(block(1), 0, 0));
    await expect(await dropCapButton(page)).toBeDisabled();
    await caretRectAt(page, block(2));
    await expect(await dropCapButton(page)).toBeEnabled();
});
