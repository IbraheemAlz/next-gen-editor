import { readFileSync } from 'node:fs';
import { fileURLToPath } from 'node:url';
import { test, expect, type Page } from '@playwright/test';
import { boot, documentText } from './helpers/editor';
import { images, pixels, type Img } from './helpers/images';

/* Issue #859 — the charts of an opened document are drawn, not grey boxes.
 *
 * Fixture: `crates/format-docx/tests/fixtures/charts.docx`
 * (`format_docx::test_fixtures::charts_docx`): ten charts, two in a row —
 * columns, stacked bars, 100 % columns, lines, a pie, stacked areas, a
 * doughnut, a scatter chart, columns with data labels, and a kind the editor
 * names in a frame instead of drawing it. The evidence is the
 * worker-side pixel read-back (`probePagePixels`): headless Chrome never
 * composites the interactive canvas (CLAUDE.md). */

const FIXTURE = fileURLToPath(
    new URL('../../crates/format-docx/tests/fixtures/charts.docx', import.meta.url),
);

type Px = [number, number, number, number] | null;

/** The first two automatic series colours (accent 1 and 2 of Word's default
 *  theme) and the grey of a picture that has nothing to show. */
const BLUE = [0x44, 0x72, 0xc4];
const ORANGE = [0xed, 0x7d, 0x31];
const PLACEHOLDER = [221, 221, 221];

const is = (p: Px, c: number[]): boolean => !!p && c.every((v, i) => Math.abs(p[i]! - v) <= 6);

/** The colours of a lattice of points over `rect`. */
async function lattice(page: Page, { rect }: Img): Promise<Px[]> {
    const pts = [];
    for (let i = 1; i < 40; i++) {
        for (let j = 1; j < 40; j++) {
            pts.push({
                x: Math.round(rect.x + (rect.w * i) / 40),
                y: Math.round(rect.y + (rect.h * j) / 40),
            });
        }
    }
    return (await pixels(page, pts)) as Px[];
}

test('the charts of an opened document are drawn on the page', async ({ page }) => {
    test.setTimeout(60_000);
    await boot(page);
    /* The real File -> Open flow. */
    await page.locator('.nge-fm input[type="file"]').setInputFiles({
        name: 'charts.docx',
        mimeType: 'application/vnd.openxmlformats-officedocument.wordprocessingml.document',
        buffer: readFileSync(FIXTURE),
    });
    await expect
        .poll(() => documentText(page), { timeout: 15_000 })
        .toContain('After the charts');

    const charts = await images(page);
    expect(charts).toHaveLength(10);
    for (const [i, chart] of charts.entries()) {
        const px = await lattice(page, chart);
        /* The soft edge of a hairline may hit the same grey once. */
        const grey = px.filter((p) => is(p, PLACEHOLDER)).length;
        expect(grey, `chart ${i + 1} is no grey box`).toBeLessThan(px.length / 50);
        const blue = px.filter((p) => is(p, BLUE)).length;
        const orange = px.filter((p) => is(p, ORANGE)).length;
        if (i === 9) {
            expect(blue + orange, 'a kind that is not drawn').toBe(0);
        } else {
            expect(blue, `chart ${i + 1}: the first series`).toBeGreaterThan(3);
            expect(orange, `chart ${i + 1}: the second series`).toBeGreaterThan(3);
        }
    }

    /* A screen reader hears what each chart is. */
    const names = await page
        .locator('.a11y-mirror img')
        .evaluateAll((all) => all.map((e) => [e.getAttribute('role'), e.getAttribute('alt')]));
    expect(names).toEqual([
        ['img', 'Column chart: Columns'],
        ['img', 'Bar chart: المبيعات (bars)'],
        ['img', 'Column chart: Shares'],
        ['img', 'Line chart: Lines'],
        ['img', 'Pie chart: Pie'],
        ['img', 'Area chart: Areas'],
        ['img', 'Doughnut chart: Rings'],
        ['img', 'Scatter chart: Points'],
        ['img', 'Column chart: Labels'],
        ['img', 'Surface chart: Surface'],
    ]);

    /* Typing above them keeps them drawn. */
    await page.keyboard.press('Control+Home');
    await page.keyboard.type('Typed. ');
    await expect.poll(() => documentText(page)).toContain('Typed. Before the charts');
    const [first] = await images(page);
    const px = await lattice(page, first!);
    expect(px.filter((p) => is(p, BLUE)).length).toBeGreaterThan(3);
});
