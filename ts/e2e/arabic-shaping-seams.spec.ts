import { test, expect, type Page } from '@playwright/test';
import { boot, settle } from './helpers/editor';

/* Issues #700 / #701 — Arabic shaping across clusters and style seams,
 * driven through the real toolbar.
 *
 * #701: every style-span boundary used to be shaped as a buffer of its own
 * with no context, so colouring the middle letter of `كتاب` red broke the
 * word into isolated letters (much wider). Now a stretch that shares face
 * and size shapes as ONE buffer and is split back into runs by cluster: the
 * colour changes, the word's glyphs (and so its width) do not.
 *
 * #700: Kashida sites were scored from the first character of a glyph's
 * cluster, so the lam + alef of a lam-alef took the elongation. Now a site
 * is a junction between clusters read off their characters, and a lam
 * never stretches into its alef: justified, `الأول` takes no Tatweel at all
 * and `كلام` stretches only after its kaf.
 *
 * Evidence is the caret overlay (`.caret`, a DOM element — valid under
 * headless Chrome, which never composites the interactive canvas): the
 * caret at a byte offset is drawn at that boundary of the shaped line.
 * `__dispatch` only opens the fixture text and parks the caret / selection
 * (setup); the colour and the alignment are applied by clicking the
 * toolbar. */

test.use({ viewport: { width: 1280, height: 1000 } });

async function open(page: Page, text: string): Promise<void> {
    const type = await page.evaluate(async (t) => {
        const evt = await (window as any).__dispatch({
            type: 'OPEN_DOCUMENT',
            bytes: new TextEncoder().encode(t),
            format: 'plain_text',
            name: 'arabic.txt',
        });
        return evt.type as string;
    }, text);
    expect(type).toBe('DOCUMENT_LOADED');
    await settle(page);
}

const at = (offset: number) => ({ path: { steps: [{ kind: 'BLOCK', idx: 0 }] }, offset });

/** UTF-8 byte offset of character index `chars` in `text`. */
const bytes = (text: string, chars: number): number =>
    new TextEncoder().encode([...text].slice(0, chars).join('')).length;

/** SETUP: select `[start, end)` of paragraph 0 (bytes). */
async function select(page: Page, start: number, end: number): Promise<void> {
    await page.evaluate(
        ({ s, e }) =>
            (window as any).__dispatch({
                type: 'SET_SELECTION',
                range: { start: s, end: e },
                caret: e,
            }),
        { s: at(start), e: at(end) },
    );
    await settle(page);
}

/** Where the caret is drawn (CSS px, left edge) at byte `offset`. */
async function caretX(page: Page, offset: number): Promise<number> {
    await select(page, offset, offset);
    await expect(page.locator('.caret')).toHaveCount(1);
    return page.evaluate(() => document.querySelector<HTMLElement>('.caret')!.getBoundingClientRect().left);
}

test('colouring one letter of an Arabic word keeps the word joined (#701)', async ({ page }) => {
    await boot(page);
    const text = 'كتاب';
    await open(page, text);
    const width = async () => Math.abs((await caretX(page, 0)) - (await caretX(page, bytes(text, 4))));
    const plain = await width();
    expect(plain).toBeGreaterThan(5);

    /* Select the teh and paint it red through the toolbar. */
    await select(page, bytes(text, 1), bytes(text, 2));
    await page.getByRole('button', { name: 'Text colour' }).click();
    await page.getByRole('radio', { name: 'Red', exact: true }).click();
    await settle(page);

    /* The red span really landed on the teh alone: the toolbar's colour
       bar follows the character before the caret. */
    const bar = async (offset: number) => {
        await select(page, offset, offset);
        return page.evaluate(
            () => getComputedStyle(document.querySelector<HTMLElement>(
                        'button[aria-label="Text colour"] .nge-color__bar',
                    )!).backgroundColor,
        );
    };
    expect(await bar(bytes(text, 2))).toBe('rgb(255, 0, 0)');
    expect(await bar(bytes(text, 1))).not.toBe('rgb(255, 0, 0)');
    expect(await bar(bytes(text, 3))).not.toBe('rgb(255, 0, 0)');

    /* Same glyphs, same width: the colour is paint, not shaping. Shaped
       as three separate buffers the letters were isolated forms and the
       word grew by more than half. */
    const coloured = await width();
    expect(Math.abs(coloured - plain), `${plain} -> ${coloured}`).toBeLessThan(0.5);
});

test('a justified Arabic line never stretches a lam into its alef (#700)', async ({ page }) => {
    await boot(page);
    /* Line 1 is the two short words; the long run after them cannot share
       their line, so line 1 is justified with a lot of slack to give. */
    const words = 'الأول كلام ';
    const text = words + 'و'.repeat(400);
    await open(page, text);
    const awwal = [0, bytes(text, 5)] as const; // الأول
    const kalam = bytes(text, 6); // ك
    const afterKaf = bytes(text, 7); // ل
    const kalamEnd = bytes(text, 10);

    const measure = async () => ({
        awwal: Math.abs((await caretX(page, awwal[0])) - (await caretX(page, awwal[1]))),
        kaf: Math.abs((await caretX(page, kalam)) - (await caretX(page, afterKaf))),
        lamAlefMeem: Math.abs((await caretX(page, afterKaf)) - (await caretX(page, kalamEnd))),
    });
    const before = await measure();

    await select(page, 0, 0);
    await page.getByRole('button', { name: 'Justify' }).click();
    await settle(page);
    await expect(page.getByRole('button', { name: 'Justify' })).toHaveAttribute('aria-pressed', 'true');
    const after = await measure();

    /* `الأول`: alef, lam + alef-hamza, waw, lam — every stroke leaves a
       right-joining letter or lies inside the lam-alef: no elongation. */
    expect(Math.abs(after.awwal - before.awwal), `${before.awwal} -> ${after.awwal}`).toBeLessThan(0.5);
    /* `كلام`: the line's slack lands after the kaf… */
    expect(after.kaf - before.kaf, `${before.kaf} -> ${after.kaf}`).toBeGreaterThan(20);
    /* …and never between the lam and the alef (or after the alef): the
       rest of the word moves by at most the sub-Tatweel remainder. */
    expect(
        Math.abs(after.lamAlefMeem - before.lamAlefMeem),
        `${before.lamAlefMeem} -> ${after.lamAlefMeem}`,
    ).toBeLessThan(6);
});
