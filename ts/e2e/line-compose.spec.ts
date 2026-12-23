import { test, expect, type Page } from '@playwright/test';
import { boot, burst, documentText, settle } from './helpers/editor';

/* The greedy line composer and its per-line BiDi, end to end: text typed
 * through the REAL hidden textarea (`beforeinput` insertText, Shift+Enter,
 * Ctrl+A) and alignment set with the REAL toolbar buttons, laid out by the
 * wasm engine in the worker.
 *
 * - #706: UAX #9 levels are resolved over the PARAGRAPH and only reordered
 *   per line — `123 456` after an Arabic word reads right to left on the
 *   next line too (456 is drawn left of 123).
 * - #676: text after a U+2029 PARAGRAPH SEPARATOR on a line is laid out
 *   (it had no run: no glyph, no caret stop).
 * - #702: a wrapped line's trailing space hangs past the margin — End and
 *   Justify put every wrapped line's INK on the right margin.
 * - #703: after a wrap, the next word is placed on the fresh line on its
 *   own — never measured together with the word after it and cut mid-word.
 *
 * Reads: the engine's own caret rectangle for a logical offset
 * (`SET_SELECTION` -> `SELECTION_CHANGED.caret`, device px, page-local) —
 * a geometry READ after the text is typed, never the input under test.
 * The canvas is never screenshotted (headless Chrome, see CLAUDE.md). */

declare global {
    interface Window {
        __dispatch: (cmd: unknown) => Promise<any>;
    }
}

const INPUT = 'textarea[data-nge-hidden-input]';

test.use({ viewport: { width: 1280, height: 1000 } });

interface Caret {
    x: number;
    y: number;
    h: number;
}

/** READ: the caret rectangle of byte `offset` in top-level paragraph 0. */
async function caretAt(page: Page, offset: number): Promise<Caret> {
    return page.evaluate(async (off) => {
        const p = { path: { steps: [{ kind: 'BLOCK', idx: 0 }] }, offset: off };
        const sel = await window.__dispatch({
            type: 'SET_SELECTION',
            range: { start: p, end: p },
            caret: p,
        });
        if (sel.type !== 'SELECTION_CHANGED') throw new Error(sel.type);
        const c = sel.caret as { x: number; y: number; h: number };
        return { x: c.x, y: c.y, h: c.h };
    }, offset);
}

const bytes = (s: string): number => new TextEncoder().encode(s).length;

/** Replace the seeded document's text with `text`, typed for real. */
async function typeOver(page: Page, text: string): Promise<void> {
    await page.locator(INPUT).focus();
    await page.keyboard.press('ControlOrMeta+a');
    await burst(page, [text]);
    await settle(page);
}

test('#706: numbers after an Arabic word keep their paragraph level on the next line', async ({
    page,
}) => {
    await boot(page);
    await page.locator(INPUT).focus();
    await page.keyboard.press('ControlOrMeta+a');
    await burst(page, ['abcdefgh عربي']);
    await page.keyboard.press('Shift+Enter');
    await burst(page, ['123 456 xyz']);
    await settle(page);
    const line2 = bytes('abcdefgh عربي\u2028');
    expect(await documentText(page)).toContain('123 456 xyz');

    const first = await caretAt(page, 1);
    const in123 = await caretAt(page, line2 + 1); // 1|23
    const in456 = await caretAt(page, line2 + 5); // 4|56
    const inXyz = await caretAt(page, line2 + 9); // x|yz
    expect(in123.y, 'the soft break starts a second line').toBeGreaterThan(first.y);
    expect(in456.y).toBe(in123.y);
    /* W2: both numbers follow an Arabic letter, so they are Arabic numbers
       and the run `123 456` reads right to left: 456 left of 123. */
    expect(in456.x, `4|56 at ${in456.x}, 1|23 at ${in123.x}`).toBeLessThan(in123.x);
    expect(in123.x).toBeLessThan(inXyz.x);

    /* A real click where the engine draws 4|56 lands there. */
    const canvas = page.locator('.editor-page[data-page-index="0"] canvas').first();
    const box = (await canvas.boundingBox())!;
    const dpr = await page.evaluate(() => window.devicePixelRatio || 1);
    await page.mouse.click(box.x + in456.x / dpr, box.y + (in456.y + in456.h / 2) / dpr);
    await page.keyboard.type('|');
    await expect.poll(() => documentText(page)).toContain('123 4|56 xyz');
});

test('#676: text after a paragraph separator on the same line is laid out', async ({ page }) => {
    await boot(page);
    await typeOver(page, 'abc\u2029def');
    const end = await caretAt(page, 3);
    const d = await caretAt(page, bytes('abc\u2029d'));
    const e = await caretAt(page, bytes('abc\u2029de'));
    const f = await caretAt(page, bytes('abc\u2029def'));
    expect(d.y).toBe(end.y);
    expect(d.x, 'a caret stop inside `def`').toBeGreaterThan(end.x);
    expect(e.x).toBeGreaterThan(d.x);
    expect(f.x).toBeGreaterThan(e.x);
});

/** For each line of `text` (grouped by caret y), the largest caret x over
 *  the offsets right after a word (before its space, or the text end): the
 *  right edge of the line's INK. */
async function inkRightEdges(page: Page, text: string): Promise<number[]> {
    const ends: number[] = [];
    for (let i = 0; i < text.length; i++) if (text[i] === ' ') ends.push(bytes(text.slice(0, i)));
    ends.push(bytes(text));
    const byLine = new Map<number, number>();
    for (const off of ends) {
        const c = await caretAt(page, off);
        byLine.set(c.y, Math.max(byLine.get(c.y) ?? -Infinity, c.x));
    }
    return [...byLine.entries()].sort((a, b) => a[0] - b[0]).map(([, x]) => x);
}

test('#702: right-aligned and justified wrapped lines put their ink on the margin', async ({
    page,
}) => {
    await boot(page);
    const text = Array.from({ length: 60 }, (_, i) => `word${i % 10}`).join(' ');
    await typeOver(page, text);

    await page.getByRole('button', { name: 'Align end' }).click();
    await settle(page);
    const end = await inkRightEdges(page, text);
    expect(end.length, 'the paragraph wraps').toBeGreaterThanOrEqual(3);
    /* The last line has no trailing space: its end is the margin. */
    const margin = end[end.length - 1]!;
    end.forEach((x, i) =>
        expect(Math.abs(x - margin), `End: line ${i} ink ends at ${x}, margin ${margin}`).toBeLessThan(
            0.75,
        ),
    );

    await page.getByRole('button', { name: 'Justify' }).click();
    await settle(page);
    const just = await inkRightEdges(page, text);
    expect(just.length).toBe(end.length);
    just.slice(0, -1).forEach((x, i) =>
        expect(
            Math.abs(x - margin),
            `Justify: line ${i} ink ends at ${x}, margin ${margin}`,
        ).toBeLessThan(0.75),
    );
});

test('#703: after a wrap the next word is never cut mid-word', async ({ page }) => {
    await boot(page);
    /* How many `x` fit on one line: a long run force-breaks; the first
       offset whose caret sits lower starts the second line. */
    await typeOver(page, 'x'.repeat(400));
    const top = (await caretAt(page, 0)).y;
    let lo = 1;
    let hi = 400;
    while (lo < hi) {
        const mid = (lo + hi) >> 1;
        if ((await caretAt(page, mid)).y > top) hi = mid;
        else lo = mid + 1;
    }
    const perLine = lo;
    expect(perLine).toBeLessThan(400);

    /* Words of 60 % of a line: one fits a line, two never do. */
    const n = Math.ceil(perLine * 0.6);
    const words = Array.from({ length: 5 }, () => 'x'.repeat(n));
    const text = words.join(' ');
    await typeOver(page, text);
    expect(await documentText(page)).toBe(text);
    for (let i = 0; i < words.length; i++) {
        const start = i * (n + 1);
        const a = await caretAt(page, start);
        const b = await caretAt(page, start + n);
        expect(b.y, `word ${i} is split across lines`).toBe(a.y);
        if (i > 0) {
            const prev = await caretAt(page, start - 1);
            expect(a.y, `word ${i} starts its own line`).toBeGreaterThan(prev.y);
        }
    }
});
