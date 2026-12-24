import { readFileSync } from 'node:fs';
import { fileURLToPath } from 'node:url';
import { test, expect } from '@playwright/test';
import { boot, documentText } from './helpers/editor';
import { BLUE, ORANGE, PLACEHOLDER, is, lattice } from './helpers/charts';
import { images } from './helpers/images';
import { openFile } from './helpers/files';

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

test('the charts of an opened document are drawn on the page', async ({ page }) => {
    /* Ten charts, each looked at in 1 500 places. */
    test.setTimeout(180_000);
    await boot(page);
    /* The real File -> Open flow. */
    await openFile(page, {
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
        /* Grid lines are nearly that grey (217); a grey box is all of it. */
        const grey = px.filter((p) => is(p, PLACEHOLDER)).length;
        expect(grey, `chart ${i + 1} is no grey box`).toBeLessThan(px.length / 10);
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
    await expect
        .poll(() => documentText(page), { timeout: 15_000 })
        .toContain('Typed. Before the charts');
    const [first] = await images(page);
    const px = await lattice(page, first!);
    expect(px.filter((p) => is(p, BLUE)).length).toBeGreaterThan(3);
});
