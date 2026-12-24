import { test, expect, type Page } from '@playwright/test';
import { readFileSync } from 'node:fs';
import { fileURLToPath } from 'node:url';
import { boot, documentText } from './helpers/editor';
import { pixels } from './helpers/images';
import { openFile } from './helpers/files';

/* Issue #487 — border line styles. Every border (page `<w:pgBorders>`,
 * paragraph `<w:pBdr>`, table cell) is lowered by ONE routine,
 * `layout::border_pieces`, into the display list both backends paint; a
 * double line used to paint as one solid line and a dashed one as a solid
 * rule.
 *
 * Fixture: `crates/format-docx/tests/fixtures/border_styles.docx`
 * (`format_docx::test_fixtures::border_styles_docx`): a 1.5 pt dark-red
 * DOUBLE page border 24 pt outside the 1-inch text margins
 * (`w:offsetFrom="text"`), then one paragraph per line style, the first
 * DASHED (navy, 1 pt).
 *
 * The document goes through the REAL File -> Open flow. Evidence is the
 * worker-side pixel read-back of page 0 (`probePagePixels`) — headless
 * Chrome never composites the interactive canvas (CLAUDE.md), so a
 * screenshot would be blank. A scan line across a border counts its ink
 * runs: a solid line is one run, a double line two, a dashed edge many. */

const FIXTURE = fileURLToPath(
    new URL('../../crates/format-docx/tests/fixtures/border_styles.docx', import.meta.url),
);

type Px = [number, number, number, number] | null;

const reddish = (p: Px): boolean => !!p && p[0] - p[1] > 40 && p[0] - p[2] > 40;
const navy = (p: Px): boolean => !!p && p[2] - p[0] > 25 && p[2] > p[1];

/** Ink runs along a scan line: how many times `ink` switches on. */
const runs = (line: Px[], ink: (p: Px) => boolean): number =>
    line.reduce<{ n: number; on: boolean }>(
        (acc, p) => {
            const now = ink(p);
            return { n: acc.n + (now && !acc.on ? 1 : 0), on: now };
        },
        { n: 0, on: false },
    ).n;

/** Device px per point on page 0 (A4 is 595.3 pt wide). */
async function pxPerPt(page: Page): Promise<number> {
    const box = await page.locator('.editor-page[data-page-index="0"] canvas').first().boundingBox();
    if (!box) throw new Error('page 0 canvas has no box');
    const dpr = await page.evaluate(() => window.devicePixelRatio || 1);
    return (box.width * dpr) / 595.3;
}

const row = (y: number, x0: number, x1: number) =>
    Array.from({ length: Math.round(x1 - x0) }, (_, i) => ({ x: Math.round(x0) + i, y: Math.round(y) }));
const column = (x: number, y0: number, y1: number) =>
    Array.from({ length: Math.round(y1 - y0) }, (_, i) => ({ x: Math.round(x), y: Math.round(y0) + i }));

test('a double page border paints two lines and a dashed paragraph border many dashes', async ({
    page,
}) => {
    test.setTimeout(60_000);
    await boot(page);

    /* The real File -> Open flow. */
    await openFile(page, {
        name: 'border_styles.docx',
        mimeType: 'application/vnd.openxmlformats-officedocument.wordprocessingml.document',
        buffer: readFileSync(FIXTURE),
    });
    await expect
        .poll(() => documentText(page), { timeout: 15_000 })
        .toContain('boxed in a doubleWave border');

    const s = await pxPerPt(page);
    /* The left page-border edge is centred 48 pt from the page's left
       edge; a scan line across it, half-way down the page, crosses TWO
       dark-red lines (one, before #487). */
    await expect
        .poll(async () => runs(await pixels(page, row(421 * s, 36 * s, 60 * s)), reddish), {
            message: 'two lines across the double page border',
            timeout: 15_000,
        })
        .toBe(2);
    /* Down the page's horizontal middle, the top and the bottom edge are
       two lines each. */
    expect(runs(await pixels(page, column(297 * s, 36 * s, 60 * s)), reddish)).toBe(2);
    expect(runs(await pixels(page, column(297 * s, 782 * s, 806 * s)), reddish)).toBe(2);

    /* The first paragraph's top edge (DASHED) sits on the top text margin
       (72 pt); find its scan row — over a dozen neighbouring columns, so
       one of them hits a dash rather than a gap — then count the dashes
       along it. */
    const candidates = Array.from({ length: 12 }, (_, k) => column(297 * s + k, 68 * s, 76 * s)).flat();
    const probe = await pixels(page, candidates);
    const at = probe.findIndex(navy);
    expect(at, 'the dashed top edge is on the top margin').toBeGreaterThanOrEqual(0);
    const y = candidates[at]!.y;
    const dashes = runs(await pixels(page, row(y, 90 * s, 500 * s)), navy);
    expect(dashes, 'a dashed edge is many dashes, not one rule').toBeGreaterThan(20);
});
