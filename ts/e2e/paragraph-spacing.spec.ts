import { readFileSync } from 'node:fs';
import { test, expect, type Locator, type Page } from '@playwright/test';
import { boot, documentText, settle } from './helpers/editor';
import { block, caretRectAt, client, drag, openDocx, selectionBoxes } from './helpers/tables';

/* Paragraph spacing and indents by Word's rules, through the REAL UI.
 *
 * - #826: the gap between two paragraphs is the LARGER of the space after the
 *   first and the space before the second (measured in Word for the web); we
 *   added them, so every document with headings ran long.
 * - #816: a header's paragraphs keep their spacing (they sat edge to edge).
 * - #818: "List Paragraph" items (`<w:contextualSpacing/>`) sit together;
 *   automatic gaps are 14 pt.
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

test('the Before / After boxes read and set the selected paragraphs', async ({ page }) => {
    test.setTimeout(60_000);
    await boot(page);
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

test('the style dialog sets the space before / after of a style', async ({ page }) => {
    test.setTimeout(60_000);
    await boot(page);
    await openDocx(page, 'paragraph_spacing.docx', FIXTURE);
    await expect.poll(() => documentText(page), { timeout: 15_000 }).toContain('Web cell');
    await clickParagraph(page, 1);
    await page.locator('.nge-styles__trigger').click();
    await page.getByRole('menuitem', { name: 'Edit style Heading 1' }).click();
    const dialog = page.getByRole('dialog');
    await dialog.getByLabel('Spacing before (pt)').fill('42');
    await dialog.getByLabel('Spacing after (pt)').fill('0');
    await dialog.getByRole('button', { name: 'Apply' }).click();
    await expect(dialog).toBeHidden();
    await settle(page);
    await expect(before(page)).toHaveValue('42');
    await expect(after(page)).toHaveValue('0');
    const ptPx = await pxPerPt(page);
    await dragOver(page, 0, 1, 'Heading'.length);
    expectAll(await gaps(page, 2, ptPx), [42], 'gap');
});
