import { expect, test, type Page } from '@playwright/test';
import { documentXml, readZipEntry, storedDocx } from './helpers/docx';
import { boot, documentText, ribbonTool, settle } from './helpers/editor';
import { openDocx, type Rect } from './helpers/tables';

/* Issues #857 / #855 through the real UI: hidden text is not there for the
 * reader (page, screen reader, arrow keys) and never lost unseen; the Font
 * dialog hides text, brings it back, and spaces characters - Arabic ones
 * without breaking their joined shapes. Geometry is read off the selection
 * overlay (headless Chrome does not composite the page canvas). */

const run = (text: string, rpr = ''): string =>
    `<w:r>${rpr && `<w:rPr>${rpr}</w:rPr>`}<w:t xml:space="preserve">${text}</w:t></w:r>`;
const hidden = (text: string): string => run(text, '<w:vanish/>');
const para = (inner: string, ppr = ''): string =>
    `<w:p>${ppr && `<w:pPr>${ppr}</w:pPr>`}${inner}</w:p>`;
const SECT = '<w:sectPr><w:pgSz w:w="11906" w:h="16838"/></w:sectPr>';
const A4_WIDTH_PT = 11906 / 20;

const ARABIC = 'بيتنا';

async function open(page: Page, body: string): Promise<void> {
    await boot(page);
    await openDocx(page, 'hidden.docx', storedDocx(documentXml(body + SECT)));
}

/** The box of the line the caret is in, selected with the keyboard. */
async function lineBox(page: Page): Promise<Rect> {
    const caretAt = async (key: string): Promise<number> => {
        await page.keyboard.press(key);
        await settle(page);
        return (await page.locator('.caret').first().boundingBox())!.x;
    };
    /* The width of the text is the caret's way over it: the highlight goes over
     * the mark behind it too. */
    const [end, home] = [await caretAt('End'), await caretAt('Home')];
    await page.keyboard.press('Shift+End');
    await settle(page);
    /* One rectangle per formatting run. */
    const rects = page.locator('.editor-page[data-page-index="0"] .selection-rect');
    await expect(rects).not.toHaveCount(0);
    const { y, h } = await rects.evaluateAll((els) => {
        const all = els.map((el) => el.getBoundingClientRect());
        const y = Math.min(...all.map((r) => r.top));
        return { y, h: Math.max(...all.map((r) => r.bottom)) - y };
    });
    return { x: Math.min(end, home), y, w: Math.abs(end - home), h };
}

/** The caret at the very start of the document, by the keyboard. */
async function toStart(page: Page): Promise<void> {
    await page.locator('textarea').first().focus();
    await page.keyboard.press('Control+Home');
}

async function savedXml(page: Page): Promise<string> {
    const saved: number[] = await page.evaluate(async () => {
        const evt = await (window as any).__dispatch({ type: 'SAVE_DOCUMENT', format: 'docx' });
        if (evt.type !== 'DOCUMENT_SAVED') throw new Error(JSON.stringify(evt));
        return Array.from(evt.bytes as Uint8Array);
    });
    return readZipEntry(new Uint8Array(saved), 'word/document.xml');
}

const mirror = (page: Page) => page.locator('.a11y-mirror');

/** Change the Font dialog with `edit`, and apply it. */
async function fontDialog(
    page: Page,
    edit: (field: (name: string) => ReturnType<Page['locator']>) => Promise<void>,
): Promise<void> {
    await (await ribbonTool(page, 'Home', /^Font dialog/)).click();
    const dialog = page.locator('.nge-font-dialog');
    await expect(dialog).toBeVisible();
    await edit((name) => dialog.locator(`[data-nge-field="${name}"]`));
    await page.locator('.nge-dialog__footer button', { hasText: 'Apply' }).click();
    await expect(dialog).toHaveCount(0);
    await settle(page);
}

test('#857: hidden text is not on the page, not read out, and the keys step over it', async ({
    page,
}) => {
    await open(
        page,
        para(run('one ') + hidden('SECRET words') + run('two')) +
            para(hidden('SECRET paragraph'), '<w:rPr><w:vanish/></w:rPr>') +
            para(run('one two')),
    );
    await expect(mirror(page)).toContainText('one two');
    await expect(mirror(page)).not.toContainText('SECRET');
    await expect(mirror(page).locator('p')).toHaveCount(2);

    /* No gap where it stands, and no line for the hidden paragraph. */
    await toStart(page);
    const first = await lineBox(page);
    await page.keyboard.press('ArrowDown');
    const next = await lineBox(page);
    expect(next.w).toBeCloseTo(first.w, 1);
    expect(next.y - first.y).toBeLessThan(first.h * 1.5);

    /* Five steps lead behind the `t` of `two`. */
    await toStart(page);
    for (let i = 0; i < 5; i += 1) await page.keyboard.press('ArrowRight');
    await page.keyboard.type('X');
    await settle(page);
    await expect(mirror(page).locator('p').first()).toHaveText('one tXwo');
    expect(await documentText(page)).not.toContain('SECRET');

    /* Backspace beside it takes the visible character, not what nobody
     * sees. */
    await toStart(page);
    for (let i = 0; i < 4; i += 1) await page.keyboard.press('ArrowRight');
    await page.keyboard.press('Backspace');
    await settle(page);
    await expect(mirror(page).locator('p').first()).toHaveText('onetXwo');
    const xml = await savedXml(page);
    expect(xml).toContain('SECRET words');
    expect(xml).toContain('SECRET paragraph');
});

test('#857: the Font dialog hides a selection and brings it back', async ({ page }) => {
    await open(page, para(run('one two three')));
    await toStart(page);
    for (let i = 0; i < 4; i += 1) await page.keyboard.press('ArrowRight');
    for (let i = 0; i < 4; i += 1) await page.keyboard.press('Shift+ArrowRight');
    await fontDialog(page, (field) => field('hidden').check());
    const line = mirror(page).locator('p').first();
    await expect(line).toHaveText('one three');
    expect(await savedXml(page)).toContain('<w:vanish/>');

    /* One undo step. */
    await page.keyboard.press('Control+z');
    await expect(line).toHaveText('one two three');
    await page.keyboard.press('Control+y');
    await expect(line).toHaveText('one three');

    /* Selected across, the box is neither on nor off; cleared, the text is
     * back. */
    await page.keyboard.press('Control+a');
    await settle(page);
    await fontDialog(page, async (field) => {
        const box = field('hidden');
        await expect
            .poll(() => box.evaluate((el: HTMLInputElement) => el.indeterminate))
            .toBe(true);
        await box.click();
        await expect(box).toBeChecked();
        await box.uncheck();
    });
    await expect(line).toHaveText('one two three');
    expect(await savedXml(page)).not.toContain('<w:vanish/>');
});

test('#855: spacing, scale and position from the Font dialog reach the page', async ({ page }) => {
    await open(page, para(run('spaced out')) + para(run(ARABIC, '<w:rtl/>'), '<w:bidi/>'));
    const card = await page.locator('.editor-page[data-page-index="0"]').boundingBox();
    const pxPerPt = card!.width / A4_WIDTH_PT;

    await toStart(page);
    const plain = await lineBox(page);
    await fontDialog(page, async (field) => {
        await expect(field('spacing-by')).toHaveCount(0);
        await field('spacing').selectOption('more');
        await expect(field('spacing-by')).toHaveValue('1');
        /* Issue #979 - key by key: "2." is no number yet, and the box was
         * emptied there. */
        await field('spacing-by').press('Control+a');
        await page.keyboard.type('2.5');
        await expect(field('spacing-by')).toHaveValue('2.5');
    });
    const spaced = await lineBox(page);
    expect(spaced.w - plain.w).toBeCloseTo(10 * 2.5 * pxPerPt, 0);

    /* The dialog shows what is there; scale and position join it. */
    await fontDialog(page, async (field) => {
        await expect(field('spacing')).toHaveValue('more');
        await expect(field('spacing-by')).toHaveValue('2.5');
        await field('spacing').selectOption('normal');
        await field('scale').fill('150');
        await field('position').selectOption('more');
        await field('position-by').fill('6');
    });
    const raised = await lineBox(page);
    expect(raised.w).toBeCloseTo(plain.w * 1.5, 0);
    /* 6 pt more above the baseline; nothing stands below it any more (#1288, the
     * numbers are pinned natively: `moved_text_takes_its_room_along`). */
    expect(raised.h - plain.h).toBeGreaterThan(2 * pxPerPt);
    expect(raised.h - plain.h).toBeLessThan(5 * pxPerPt);
    expect(await savedXml(page)).toContain('<w:w w:val="150"/><w:position w:val="12"/>');

    /* Arabic: one gap per letter and still one word of joined letters (the
     * shapes are pinned natively, `layout/src/char_fx_tests.rs`). */
    await page.keyboard.press('Control+End');
    const word = await lineBox(page);
    await fontDialog(page, async (field) => {
        await field('spacing').selectOption('more');
        await field('spacing-by').fill('3');
    });
    const apart = await lineBox(page);
    expect(apart.w - word.w).toBeCloseTo(ARABIC.length * 3 * pxPerPt, 0);
    await expect(mirror(page).locator('p').nth(1)).toHaveText(ARABIC);
});
