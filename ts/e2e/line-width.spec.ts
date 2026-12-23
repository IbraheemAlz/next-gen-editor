import { test, expect, type Page } from '@playwright/test';
import { readFileSync } from 'node:fs';
import { fileURLToPath } from 'node:url';
import { boot, burst, documentText, settle } from './helpers/editor';
import { RED, dispatch, insertPng, waitForImages } from './helpers/images';

/* The width every line is broken in, end to end through the REAL shell:
 *
 * - #760: a first-line indent set by dragging the ruler's first-line
 *   handle narrows the FIRST line — it is broken (and justified) in the
 *   column minus the indent and ends inside the column. It used to be
 *   filled to the whole column from the indent and overflow the right
 *   margin by about the indent.
 * - #767: a picture inserted through the toolbar's file input into a line
 *   of text takes its width in the line breaker: the line wraps around it
 *   instead of running the picture past the right margin.
 * - #761: in a document with automatic hyphenation, a typed word longer
 *   than a line breaks at the WHOLE word's hyphenation points on every
 *   line — the rest of the word after a hyphen is not hyphenated as a
 *   word of its own (whose left minimum hid the whole word's points near
 *   its start, so the line was cut bare, with no hyphen).
 *
 * Reads: the engine's own caret rectangle for a logical offset
 * (`SET_SELECTION` -> `SELECTION_CHANGED.caret`, device px, page-local) and
 * `GET_IMAGE_RECTS` — geometry READS after the input under test. The canvas
 * is never screenshotted (headless Chrome, see CLAUDE.md). */

const INPUT = 'textarea[data-nge-hidden-input]';

test.use({ viewport: { width: 1280, height: 1000 } });

interface Caret {
    x: number;
    y: number;
    h: number;
}

/** READ: the caret rectangle of byte `offset` in top-level paragraph
 *  `block` (default 0). */
async function caretAt(page: Page, offset: number, block = 0): Promise<Caret> {
    return page.evaluate(async ([off, idx]) => {
        const p = { path: { steps: [{ kind: 'BLOCK', idx }] }, offset: off };
        const sel = await (window as any).__dispatch({
            type: 'SET_SELECTION',
            range: { start: p, end: p },
            caret: p,
        });
        if (sel.type !== 'SELECTION_CHANGED') throw new Error(sel.type);
        const c = sel.caret as Caret;
        return { x: c.x, y: c.y, h: c.h };
    }, [offset, block] as const);
}

const bytes = (s: string): number => new TextEncoder().encode(s).length;

/** Replace the document's text with `text`, typed for real. */
async function typeOver(page: Page, text: string): Promise<void> {
    await page.locator(INPUT).focus();
    await page.keyboard.press('ControlOrMeta+a');
    await burst(page, [text]);
    await settle(page);
}

/** For each line of `text` (grouped by caret y, top to bottom), the
 *  `[left, right]` extent of its INK: the smallest caret x over the offsets
 *  that start a word and the largest over those that end one. */
async function inkExtents(page: Page, text: string): Promise<Array<[number, number]>> {
    const starts: number[] = [0];
    const ends: number[] = [];
    for (let i = 0; i < text.length; i++) {
        if (text[i] !== ' ') continue;
        ends.push(bytes(text.slice(0, i)));
        starts.push(bytes(text.slice(0, i + 1)));
    }
    ends.push(bytes(text));
    const byLine = new Map<number, [number, number]>();
    const note = (y: number, x: number) => {
        const [lo, hi] = byLine.get(y) ?? [Infinity, -Infinity];
        byLine.set(y, [Math.min(lo, x), Math.max(hi, x)]);
    };
    for (const off of starts) {
        const c = await caretAt(page, off);
        note(c.y, c.x);
    }
    for (const off of ends) {
        const c = await caretAt(page, off);
        note(c.y, c.x);
    }
    return [...byLine.entries()].sort((a, b) => a[0] - b[0]).map(([, e]) => e);
}

test('#760: a first-line indent dragged on the ruler keeps the first line inside the column', async ({
    page,
}) => {
    await boot(page);
    const text = Array.from({ length: 60 }, (_, i) => `word${i % 10}`).join(' ');
    await typeOver(page, text);

    /* The column: with End alignment every line's ink ends on the right
       margin (the last line has no trailing space); with Start alignment
       every line starts on the left one. */
    await page.getByRole('button', { name: 'Align end' }).click();
    await settle(page);
    const endAligned = await inkExtents(page, text);
    const right = endAligned[endAligned.length - 1]![1];
    await page.getByRole('button', { name: 'Align start' }).click();
    await settle(page);
    const left = (await caretAt(page, 0)).x;
    expect(right - left, 'a real column').toBeGreaterThan(200);

    /* The input under test: drag the ruler's first-line handle (▽) about
       1.5 in to the right, with the caret in the paragraph. */
    await caretAt(page, bytes(text));
    const handle = page.locator('.nge-ruler__handle--first-line');
    const box = (await handle.boundingBox())!;
    const from = { x: box.x + box.width / 2, y: box.y + box.height / 2 };
    await page.mouse.move(from.x, from.y);
    await page.mouse.down();
    await page.mouse.move(from.x + 72, from.y, { steps: 4 });
    await page.mouse.move(from.x + 144, from.y, { steps: 4 });
    await page.mouse.up();
    await settle(page);

    const indented = await inkExtents(page, text);
    expect(indented.length, 'the paragraph wraps').toBeGreaterThanOrEqual(4);
    const [first0, first1] = indented[0]!;
    const indent = first0 - left;
    expect(indent, `the first line moved right by the indent (${indent})`).toBeGreaterThan(100);
    /* The bug: the first line was filled to the whole column from the
       indent, its ink ending ~`indent` past the right margin. */
    expect(first1, `first line ink ends at ${first1}, right margin ${right}`).toBeLessThanOrEqual(
        right + 0.75,
    );
    indented.slice(1).forEach(([l, r], i) => {
        expect(Math.abs(l - left), `line ${i + 1} starts on the left margin`).toBeLessThan(0.75);
        expect(r, `line ${i + 1} ink ends at ${r}`).toBeLessThanOrEqual(right + 0.75);
    });

    /* Justified, the first line is stretched to [indent, right margin]. */
    await page.getByRole('button', { name: 'Justify' }).click();
    await settle(page);
    const justified = await inkExtents(page, text);
    expect(justified.length).toBe(indented.length);
    const [j0, j1] = justified[0]!;
    expect(Math.abs(j0 - first0), 'the first line still starts at the indent').toBeLessThan(0.75);
    expect(Math.abs(j1 - right), `justified first line ends at ${j1}, margin ${right}`).toBeLessThan(
        0.75,
    );

    /* Enter at the end: the new, EMPTY paragraph keeps the indent, and its
       caret rests at the first-line indent — where typed text will start —
       not at the left margin. */
    await page.locator(INPUT).focus();
    await page.keyboard.press('ControlOrMeta+End');
    await page.keyboard.press('Enter');
    await settle(page);
    const empty = await caretAt(page, 0, 1);
    expect(Math.abs(empty.x - first0), `empty paragraph caret at ${empty.x}`).toBeLessThan(0.75);
    await burst(page, ['next']);
    await settle(page);
    expect(Math.abs((await caretAt(page, 0, 1)).x - first0)).toBeLessThan(0.75);
});

test('#767: a picture inserted into a line of text makes the line wrap', async ({ page }) => {
    await boot(page);
    const before = 'alpha beta gamma ';
    const text = `${before}delta epsilon zeta`;
    await typeOver(page, text);
    const left = (await caretAt(page, 0)).x;

    /* A picture 80 % of the text column wide (natural size: the insert
       keeps it, it is narrower than the column — #720). */
    const evt = await dispatch(page, { type: 'MOVE_CARET', direction: 'DocHome', extend: false });
    const g = evt.section_geometry;
    if (!g) throw new Error(`no section_geometry on ${evt.type}`);
    const columnPx = ((g.width_pt - g.margin_left_pt - g.margin_right_pt) * 96) / 72;
    const width = Math.round(columnPx * 0.8);

    /* The caret after `gamma `, then the real toolbar file input. */
    await caretAt(page, bytes(before));
    await insertPng(page, RED, { width, height: 40 });
    const [img] = await waitForImages(page, 1);
    await settle(page);
    expect(await documentText(page)).toContain('delta epsilon zeta');

    /* Device px per CSS px of the picture: its rect is `width` CSS px. */
    const scale = img!.rect.w / width;
    const right = left + columnPx * scale;
    /* The bug: the breaker measured the picture as its placeholder glyph
       (a few px), kept it beside `alpha beta gamma` and ran it ~1.6 x the
       remaining room past the right margin. */
    expect(
        img!.rect.x + img!.rect.w,
        `the picture ends at ${img!.rect.x + img!.rect.w}, right margin ${right}`,
    ).toBeLessThanOrEqual(right + 1);
    expect(Math.abs(img!.rect.x - left), 'the picture starts a line').toBeLessThan(1);
    const a = await caretAt(page, 0);
    const z = await caretAt(page, bytes(text) + bytes('\uFFFC'));
    expect(z.x, `the text after the picture ends at ${z.x}`).toBeLessThanOrEqual(right + 1);
    expect(z.y, 'the text wrapped below the first line').toBeGreaterThan(a.y);
});

/** `hyphenation_on.docx` (issue #326): justified en-US prose, A4 with 1 in
 *  margins, 11 pt, `<w:autoHyphenation/>`, a 0.25 in hyphenation zone and a
 *  consecutive-hyphen limit of 2. */
const HYPHENATION_ON = fileURLToPath(
    new URL('../../crates/format-docx/tests/fixtures/hyphenation_on.docx', import.meta.url),
);

test('#761: a word longer than a line hyphenates at its own points on every line', async ({
    page,
}) => {
    await boot(page);
    /* The real File -> Open flow. */
    await page.locator('.nge-fm input[type="file"]').setInputFiles({
        name: 'hyphenation_on.docx',
        mimeType: 'application/vnd.openxmlformats-officedocument.wordprocessingml.document',
        buffer: readFileSync(HYPHENATION_ON),
    });
    await expect.poll(() => documentText(page)).toContain('Hyphenation lets justified text');

    /* SETUP: a 25.4 pt measure for paragraph 0 (an end indent), so the
       word typed below needs five lines. */
    const evt = await dispatch(page, { type: 'MOVE_CARET', direction: 'DocHome', extend: false });
    const g = evt.section_geometry;
    if (!g) throw new Error(`no section_geometry on ${evt.type}`);
    const columnPt = g.width_pt - g.margin_left_pt - g.margin_right_pt;
    const at = { path: { steps: [{ kind: 'BLOCK', idx: 0 }] }, offset: 0 };
    const ind = await dispatch(page, {
        type: 'SET_PARAGRAPH_INDENT',
        range: { start: at, end: at },
        start_pt: 0,
        end_pt: columnPt - 25.4,
        first_line_pt: 0,
    });
    expect(ind.type).not.toBe('ERROR');

    /* The input under test: the word typed for real at the start of the
       paragraph (Ctrl+Home, then the hidden textarea). */
    const word = 'disproportionately';
    await page.locator(INPUT).focus();
    await page.keyboard.press('ControlOrMeta+Home');
    await burst(page, [`${word} `]);
    await settle(page);
    expect(await documentText(page)).toContain(`${word} Hyphenation`);

    /* READ: where each line of the word starts (the caret of an offset
       that starts a line sits on that line). */
    const starts: number[] = [];
    let prev = (await caretAt(page, 0)).y;
    for (let off = 1; off < word.length; off++) {
        const y = (await caretAt(page, off)).y;
        if (y > prev) starts.push(off);
        prev = y;
    }
    /* en-US gives the WHOLE word the points dis-pro-por-tion-ately (3, 6,
       9, 13). Lines: `dis-` `pro-` (two hyphenated lines: the limit), then
       a bare cut `porti`, then `on-` — the whole word's point 13. Before
       #761 the rest `onately` was hyphenated as a word of its own: no point
       past its left minimum, so the line was cut bare at `onat`. */
    expect(starts).toEqual([3, 6, 11, 13]);
});
