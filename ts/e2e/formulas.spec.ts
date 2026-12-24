import { test, expect, type Page } from '@playwright/test';
import { readFileSync } from 'node:fs';
import { boot, burst, documentText, settle } from './helpers/editor';
import { readZipEntry, storedDocx } from './helpers/docx';

/* Issue #858 — a formula used to be invisible: the text around it closed up,
 * a displayed one was an empty line. The document (one paragraph per kind of
 * formula, `format_docx::test_fixtures::formulas`) goes through File > Open;
 * the keys are real; the ink is read back in the worker (headless Chrome
 * never composites the interactive canvas, CLAUDE.md); the file is what
 * File > Save downloads. */

const SOURCE = readFileSync(
    new URL('../../crates/format-docx/tests/fixtures/formulas_document.xml', import.meta.url),
    'utf8',
);
const FIRST = 'x=(-b±√(b^2-4ac))/2a';
const FORMULAS = 14;
const FACE = 'DejaVuMathTeXGyre.ttf';

const math = (page: Page) => page.locator('.a11y-mirror [role="math"]');

async function openFormulas(page: Page): Promise<void> {
    await page.locator('.nge-fm__trigger').click();
    await page.locator('.nge-fm input[type="file"]').setInputFiles({
        name: 'formulas.docx',
        mimeType: 'application/vnd.openxmlformats-officedocument.wordprocessingml.document',
        buffer: Buffer.from(storedDocx(SOURCE)),
    });
    await expect(math(page)).toHaveCount(FORMULAS, { timeout: 15_000 });
    await page.waitForFunction(() => (window as any).__fontRegistry.isLoaded('dejavu-math'));
    await page.locator('.editor-page canvas').first().click({ position: { x: 200, y: 90 } });
    await settle(page);
}

/** File > Save: the downloaded `word/document.xml`. */
async function savedXml(page: Page): Promise<string> {
    const download = page.waitForEvent('download', { timeout: 20_000 });
    await page.locator('.nge-fm__trigger').click();
    await page.locator('.nge-fm__item[data-nge-command="SAVE_DOCUMENT"]').first().click();
    const bytes = readFileSync(await (await download).path());
    return readZipEntry(new Uint8Array(bytes), 'word/document.xml');
}

interface Caret {
    x: number;
    y: number;
    h: number;
}

/** The caret overlay, page-local CSS px. */
async function caret(page: Page): Promise<Caret> {
    await settle(page);
    return page.evaluate(() => {
        const el = document.querySelector<HTMLElement>('.caret')!;
        const box = el.getBoundingClientRect();
        const origin = el.closest('.editor-page')!.getBoundingClientRect();
        return { x: box.x - origin.x, y: box.y - origin.y, h: box.height };
    });
}

/** The share of dark pixels between two caret places on one line. */
async function ink(page: Page, from: Caret, to: Caret): Promise<number> {
    return page.evaluate(
        async ([a, b]) => {
            const dpr = window.devicePixelRatio || 1;
            const points = [];
            for (let x = a.x + 3; x < b.x - 3; x += 0.5) {
                for (let y = a.y - a.h / 2; y < a.y + 1.5 * a.h; y += 0.5) {
                    points.push({ x: Math.round(x * dpr), y: Math.round(y * dpr) });
                }
            }
            const read: Array<number[] | null> = await (
                window as any
            ).__engineClient.probePagePixels(0, points);
            return read.filter((p) => p && p[3]! > 0 && p[0]! < 128).length / points.length;
        },
        [from, to] as const,
    );
}

/** The caret in front of the first formula ("The roots are |x=…"). */
async function beforeFirstFormula(page: Page): Promise<void> {
    await page.keyboard.press('Control+Home');
    for (let i = 0; i < 'The roots are '.length; i++) await page.keyboard.press('ArrowRight');
}

test.use({ viewport: { width: 1280, height: 900 } });

test('formulas show, act as one object, and are saved as they came', async ({ page }) => {
    test.setTimeout(90_000);
    let fetched = 0;
    page.on('request', (r) => {
        if (r.url().includes(FACE)) fetched += 1;
    });
    await boot(page);
    await settle(page);
    expect(fetched, 'the face for formulas is not part of the boot').toBe(0);

    await openFormulas(page);
    expect(fetched).toBe(1);
    await expect(math(page).first()).toHaveAttribute('aria-label', FIRST);
    /* The formulas' own face has every symbol of them: none is missing. */
    await page.evaluate(() => (window as any).__fontRegistry.settled());
    await expect(page.locator('[data-kind="missing-font"]')).toHaveCount(0);

    /* One arrow press steps over it, and it is drawn between the two stops. */
    await beforeFirstFormula(page);
    const before = await caret(page);
    await page.keyboard.press('ArrowRight');
    const after = await caret(page);
    expect(Math.abs(after.y - before.y)).toBeLessThan(1);
    expect(after.x - before.x).toBeGreaterThan(60);
    const drawn = await ink(page, before, after);
    expect(drawn).toBeGreaterThan(0.03);
    await page.keyboard.press('ArrowLeft');
    expect((await caret(page)).x).toBeCloseTo(before.x, 0);
    await page.keyboard.press('ArrowRight');

    /* Backspace takes the whole of it; undo brings it back. */
    await page.keyboard.press('Backspace');
    await expect(math(page)).toHaveCount(FORMULAS - 1);
    expect((await documentText(page)).split('\n')[0]).toBe('The roots are  in a line of text.');
    await page.keyboard.press('Control+z');
    await expect(math(page)).toHaveCount(FORMULAS);
    expect((await documentText(page)).split('\n')[0]).toBe(
        `The roots are ${FIRST} in a line of text.`,
    );
    expect(await ink(page, before, after)).toBeCloseTo(drawn, 2);
    expect(await savedXml(page)).toBe(SOURCE);

    /* Text typed on both sides of a formula is all an edited save adds. */
    await page.keyboard.press('Control+Home');
    await page.keyboard.type('Q');
    await beforeFirstFormula(page);
    await page.keyboard.press('ArrowRight');
    await page.keyboard.press('ArrowRight');
    await page.keyboard.type('Z');
    await settle(page);
    expect(await savedXml(page)).toBe(
        SOURCE.replace('>The roots', '>QThe roots').replace(
            '</m:oMath>',
            '</m:oMath><w:r><w:t xml:space="preserve">Z</w:t></w:r>',
        ),
    );
});

test('an export asked for right after opening has a far formula in its own face', async ({
    page,
}) => {
    test.setTimeout(90_000);
    /* The face stays on its way until the export has been asked for. */
    let arrive = () => {};
    const held = new Promise<void>((done) => (arrive = done));
    await page.route(`**/${FACE}`, async (route) => {
        await held;
        await route.continue();
    });
    await boot(page);
    const [head, sect] = [SOURCE.indexOf('<w:body>') + 8, SOURCE.lastIndexOf('<w:sectPr>')];
    const line = '<w:p><w:r><w:t>line</w:t></w:r></w:p>';
    const formula = SOURCE.slice(SOURCE.indexOf('<m:oMath>'), SOURCE.indexOf('</m:oMath>') + 10);
    const xml = `${SOURCE.slice(0, head)}${line.repeat(400)}<w:p>${formula}</w:p>${SOURCE.slice(sect)}`;
    await page.locator('.nge-fm input[type="file"]').setInputFiles({
        name: 'far.docx',
        mimeType: 'application/vnd.openxmlformats-officedocument.wordprocessingml.document',
        buffer: Buffer.from(storedDocx(xml)),
    });
    await expect(math(page)).toHaveCount(1, { timeout: 15_000 });
    await settle(page);

    const download = page.waitForEvent('download', { timeout: 30_000 });
    await page.locator('.nge-fm__trigger').click();
    await page.getByRole('menuitem', { name: 'Export', exact: true }).click();
    await page.getByRole('menuitem', { name: 'PDF…', exact: true }).click();
    await page.getByRole('menuitem', { name: /PDF\/A-1b/ }).click();
    await settle(page);
    arrive();
    const pdf = readFileSync(await (await download).path()).toString('latin1');
    expect(pdf.startsWith('%PDF-1.4')).toBe(true);
    expect(pdf).toContain('+dejavu-math');
});

test('a formula travels through the clipboard as a formula', async ({ page }) => {
    test.setTimeout(90_000);
    await boot(page);
    await openFormulas(page);
    const copied = await page.evaluate(async () => {
        const dispatch = (window as any).__dispatch;
        await dispatch({ type: 'SELECT_ALL' });
        return dispatch({ type: 'GET_SELECTION_AS_CLIPBOARD' });
    });
    expect(copied.plain).toContain(`The roots are ${FIRST} in a line of text.`);
    await page.keyboard.press('Control+End');
    await page.evaluate((html) => {
        const clipboardData = new DataTransfer();
        clipboardData.setData('text/html', html);
        document
            .querySelector('textarea[data-nge-hidden-input]')!
            .dispatchEvent(
                new ClipboardEvent('paste', { clipboardData, bubbles: true, cancelable: true }),
            );
    }, copied.html as string);
    await expect(math(page)).toHaveCount(2 * FORMULAS);
    await expect(math(page).nth(FORMULAS)).toHaveAttribute('aria-label', FIRST);
});

/* A letter typed in the same task as the step over the formula lands behind
 * it (fails with the arrow key's dispatch deferred by one task). */
test('typing right after stepping over a formula lands behind it', async ({ page }) => {
    test.setTimeout(60_000);
    await boot(page);
    await openFormulas(page);
    await beforeFirstFormula(page);
    await settle(page);
    await burst(page, [{ key: 'ArrowRight' }, 'k']);
    expect((await documentText(page)).split('\n')[0]).toBe(
        `The roots are ${FIRST}k in a line of text.`,
    );
});
