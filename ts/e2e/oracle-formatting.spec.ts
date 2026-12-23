import { test, expect, type Page } from '@playwright/test';
import { boot, burst, settle } from './helpers/editor';

/* Oracle epic #733 — paragraph styles and character formatting, read off
 * Word for the web, driven through the REAL shell: keys through the hidden
 * textarea (`HiddenInput`), the toolbar's X² button, the font size box, the
 * style menu, and (race) a canvas click + Ctrl+Alt+1 in one burst.
 *
 *  - #777: Enter at the end of a paragraph carries the formatting at the
 *    insertion point into the new paragraph — bold and italic ride it
 *    (Word for the web, checked live) — EXCEPT superscript / subscript:
 *    text after superscript `2z` + Enter types PLAIN, and the leak stops.
 *  - #747: Heading 1 resets the paragraph's text to the style: a 28 pt
 *    size typed over the whole paragraph goes (the size box reads the
 *    style's 20), and Enter after it types Normal at the Normal size.
 *  - #785: in a NEW document Enter at the end of a Heading 1 continues
 *    with Normal; Enter inside it keeps both halves Heading 1.
 *  - #748: Ctrl+Alt+1 / 2 / 3 apply Heading 1 / 2 / 3 (the menu names the
 *    shortcuts); posted with no range, so a click racing the shortcut
 *    styles the CLICKED paragraph.
 *  - #773: a mixed-size selection shows a blank size box, and entering the
 *    first run's size applies it to every run.
 *
 * `__dispatch` only seeds the document and reads engine truth
 * (`SET_SELECTION` replies) after the behaviour under test. */

const p = (idx: number, offset: number) => ({
    path: { steps: [{ kind: 'BLOCK', idx }] },
    offset,
});

/** Replace the seed document with `paras`, caret at the end of the last. */
async function seed(page: Page, paras: string[]): Promise<void> {
    await page.evaluate(async (paras) => {
        const d = (c: unknown): Promise<any> => (window as any).__dispatch(c);
        await d({ type: 'SELECT_ALL' });
        for (const [i, text] of paras.entries()) {
            if (i > 0) await d({ type: 'SPLIT_PARAGRAPH', at: undefined });
            await d({ type: 'INSERT_TEXT', at: undefined, text });
        }
        await d({ type: 'MOVE_CARET', direction: 'DocEnd', extend: false });
    }, paras);
    await page.locator('textarea[data-nge-hidden-input]').focus();
    await settle(page);
}

/** Engine truth for `[a, b)` of paragraph `idx` (moves the selection). */
async function read(page: Page, idx: number, a: number, b = a) {
    return page.evaluate(
        async ({ s, e }) => {
            const evt = await (window as any).__dispatch({
                type: 'SET_SELECTION',
                range: { start: s, end: e },
                caret: e,
            });
            return {
                style: evt.paragraph_style_id as string | undefined,
                script: evt.attrs_at_caret.script as string,
                bold: evt.attrs_at_caret.bold as boolean,
                italic: evt.attrs_at_caret.italic as boolean,
                size: evt.attrs_at_caret.font_size as number,
                mixedSize: evt.attrs_mixed.font_size as boolean,
            };
        },
        { s: p(idx, a), e: p(idx, b) },
    );
}

/** The style menu: open it, pick `id`. */
async function pickStyle(page: Page, id: string): Promise<void> {
    await page.locator('.nge-styles__trigger').click();
    await page.locator(`.nge-styles__item[data-nge-style="${id}"]`).click();
    await settle(page);
}

const trigger = (page: Page) => page.locator('.nge-styles__trigger');
const sizeBox = (page: Page) => page.locator('.nge-font__size');

test('#777 — Enter after superscript text types plain, and the leak stops', async ({ page }) => {
    await boot(page);
    await seed(page, ['small mc']);
    const sup = page.locator('.nge-vscript__btn[aria-label="Superscript"]');
    await sup.click();
    await page.locator('textarea[data-nge-hidden-input]').focus();
    await page.keyboard.type('2z');
    await page.keyboard.press('End');
    await page.keyboard.press('Enter');
    await settle(page);
    await expect(sup, 'X² is off in the new paragraph').toHaveAttribute('aria-pressed', 'false');
    await page.keyboard.type('q');
    await page.keyboard.press('Enter');
    await page.keyboard.type('r');
    await settle(page);
    expect((await read(page, 0, 8, 9)).script, '`2` is superscript').toBe('Superscript');
    expect((await read(page, 1, 0, 1)).script, '`q` is plain').toBe('Normal');
    expect((await read(page, 2, 0, 1)).script, '`r` is plain').toBe('Normal');
});

test('#777 — without End: the armed superscript does not ride the Enter', async ({ page }) => {
    await boot(page);
    await seed(page, ['small mc']);
    await page.locator('.nge-vscript__btn[aria-label="Superscript"]').click();
    await page.locator('textarea[data-nge-hidden-input]').focus();
    await page.keyboard.type('2z');
    await page.keyboard.press('Enter');
    await page.keyboard.type('q');
    await settle(page);
    expect((await read(page, 1, 0, 1)).script).toBe('Normal');
});

/* Word for the web, live: `abc ` + Ctrl+B + `def` + Enter + `ghi` → `ghi`
 * is BOLD; `p ` + Ctrl+I + `q` + Enter + `r` → `r` is ITALIC. The toolbar
 * previews it in the empty paragraph, before the first keystroke. */
for (const { name, key, label, lead, run, next } of [
    { name: 'bold', key: 'KeyB', label: 'Bold', lead: 'abc ', run: 'def', next: 'ghi' },
    { name: 'italic', key: 'KeyI', label: 'Italic', lead: 'p ', run: 'q', next: 'r' },
] as const) {
    test(`#777 — Enter at the end of ${name} text keeps typing ${name}`, async ({ page }) => {
        await boot(page);
        await seed(page, [lead]);
        const mod = process.platform === 'darwin' ? 'Meta' : 'Control';
        const btn = page.locator(`.nge-tfmt__btn[aria-label="${label}"]`);
        await page.keyboard.press(`${mod}+${key}`);
        await page.keyboard.type(run);
        await page.keyboard.press('Enter');
        await settle(page);
        await expect(btn, `${label} stays on in the new paragraph`).toHaveAttribute(
            'aria-pressed',
            'true',
        );
        await page.keyboard.type(next);
        await settle(page);
        const typed = await read(page, 1, 0, next.length);
        expect(typed[name], `\`${next}\` is ${name}`).toBe(true);
        const before = await read(page, 0, 0, 1);
        expect(before[name], `\`${lead.trim()}\` stays plain`).toBe(false);
    });
}

test('#747 — Heading 1 resets a typed 28 pt; Enter after it types Normal size', async ({
    page,
}) => {
    await boot(page);
    await seed(page, ['intro']);
    const normalSize = await sizeBox(page).inputValue();
    await page.keyboard.press('Enter');
    await sizeBox(page).fill('28');
    await sizeBox(page).press('Enter');
    await page.keyboard.type('Gal');
    await settle(page);
    await expect(sizeBox(page)).toHaveValue('28');
    await pickStyle(page, 'Heading1');
    await expect(trigger(page)).toContainText('Heading 1');
    await expect(sizeBox(page), "the style's size shows").toHaveValue('20');
    await page.locator('textarea[data-nge-hidden-input]').focus();
    await page.keyboard.press('End');
    await page.keyboard.press('Enter');
    await page.keyboard.type('body');
    await settle(page);
    await expect(trigger(page)).toContainText('Normal');
    await expect(sizeBox(page), 'Normal size, no 28 pt carried').toHaveValue(normalSize);
    expect((await read(page, 1, 0, 3)).size, 'Gal took the style').toBe(20);
});

test('#785 — a new document: Enter after Heading 1 is Normal; inside it both halves stay', async ({
    page,
}) => {
    await boot(page);
    await seed(page, ['HH']);
    await pickStyle(page, 'Heading1');
    await page.locator('textarea[data-nge-hidden-input]').focus();
    await page.keyboard.press('End');
    await page.keyboard.press('Enter');
    await page.keyboard.type('x');
    await settle(page);
    await expect(trigger(page), 'the new paragraph').toContainText('Normal');
    expect((await read(page, 0, 0)).style).toBe('Heading1');
    expect((await read(page, 1, 0)).style).toBe('Normal');
    /* Enter in the middle of the heading (`H|H`). */
    await read(page, 0, 1);
    await page.locator('textarea[data-nge-hidden-input]').focus();
    await page.keyboard.press('Enter');
    await settle(page);
    expect((await read(page, 0, 0)).style).toBe('Heading1');
    expect((await read(page, 1, 0)).style).toBe('Heading1');
    expect((await read(page, 2, 0)).style).toBe('Normal');
});

test('#748 — Ctrl+Alt+1 / 2 / 3 apply Heading 1 / 2 / 3; the menu names them', async ({
    page,
}) => {
    await boot(page);
    await seed(page, ['one', 'two', 'three']);
    const mod = process.platform === 'darwin' ? 'Meta' : 'Control';
    for (const [idx, digit] of [
        [0, '1'],
        [1, '2'],
        [2, '3'],
    ] as const) {
        await read(page, idx, 1);
        await page.locator('textarea[data-nge-hidden-input]').focus();
        await page.keyboard.press(`${mod}+Alt+Digit${digit}`);
        await settle(page);
        await expect(trigger(page)).toContainText(`Heading ${digit}`);
    }
    expect((await read(page, 0, 0)).style).toBe('Heading1');
    expect((await read(page, 1, 0)).style).toBe('Heading2');
    expect((await read(page, 2, 0)).style).toBe('Heading3');
    await trigger(page).click();
    await expect(page.locator('.nge-styles__item[data-nge-style="Heading2"]')).toContainText(
        /Ctrl\+Alt\+2|⌘⌥2/,
    );
    await page.keyboard.press('Escape');
});

test('#748 — a click racing Ctrl+Alt+1 styles the CLICKED paragraph', async ({ page }) => {
    await boot(page);
    await seed(page, ['first line', 'second line']);
    /* The caret is settled in paragraph 1; the click on paragraph 0's line
       and the shortcut land in ONE synchronous burst (no reply between). */
    await burst(page, [
        { pointerdown: { x: 150, y: 110 } },
        { pointerup: true },
        { key: '1', code: 'Digit1', ctrl: true, alt: true },
    ]);
    await settle(page);
    expect((await read(page, 0, 0)).style, 'the clicked paragraph').toBe('Heading1');
    expect((await read(page, 1, 0)).style, 'the stale caret paragraph').not.toBe('Heading1');
});

test('#773 — a mixed-size selection shows a blank size box; entering 28 applies it', async ({
    page,
}) => {
    await boot(page);
    await seed(page, ['big small']);
    /* `big` at 28 pt through the size box. */
    await read(page, 0, 0, 3);
    await sizeBox(page).fill('28');
    await sizeBox(page).press('Enter');
    await settle(page);
    /* Select the whole paragraph with Ctrl+A. */
    await page.locator('textarea[data-nge-hidden-input]').focus();
    await page.keyboard.press(process.platform === 'darwin' ? 'Meta+A' : 'Control+A');
    await settle(page);
    await expect(sizeBox(page), 'blank for a mixed selection').toHaveValue('');
    await expect(sizeBox(page)).toHaveAttribute('data-nge-mixed', '');
    await sizeBox(page).fill('28');
    await sizeBox(page).press('Enter');
    await settle(page);
    await expect(sizeBox(page)).toHaveValue('28');
    const all = await read(page, 0, 0, 9);
    expect(all.mixedSize, 'one size now').toBe(false);
    expect(all.size).toBe(28);
});
