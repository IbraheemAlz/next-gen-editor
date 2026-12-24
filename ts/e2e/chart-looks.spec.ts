import { readFileSync } from 'node:fs';
import { fileURLToPath } from 'node:url';
import { test, expect } from '@playwright/test';
import { boot, documentText } from './helpers/editor';
import { BLUE, GREY, ORANGE, PLACEHOLDER, is, lattice } from './helpers/charts';
import { images } from './helpers/images';
import { openFile } from './helpers/files';

/* Issue #948 — the charts business reports have: columns with a line on a
 * second axis (from right to left too), parts placed by hand, a trend line, a
 * data table, single labels, a pie with a slice apart, a curve through points.
 *
 * Fixture: `format_docx::test_fixtures::report_charts_docx`. What each of them
 * looks like is the golden `charts-report`; here the real file goes through
 * the real app. */

const FIXTURE = fileURLToPath(
    new URL('../../crates/format-docx/tests/fixtures/report_charts.docx', import.meta.url),
);

test('the charts of a report are drawn whole', async ({ page }) => {
    /* Eight charts, each looked at in 1 500 places. */
    test.setTimeout(180_000);
    await boot(page);
    await openFile(page, {
        name: 'report_charts.docx',
        mimeType: 'application/vnd.openxmlformats-officedocument.wordprocessingml.document',
        buffer: readFileSync(FIXTURE),
    });
    await expect
        .poll(() => documentText(page), { timeout: 15_000 })
        .toContain('After the charts');

    const names = await page
        .locator('.a11y-mirror img')
        .evaluateAll((all) => all.map((e) => e.getAttribute('alt')));
    expect(names).toEqual([
        'Combination chart: Sales and margin',
        'Combination chart: المبيعات والهامش',
        'Column chart: Placed',
        'Column chart: Trend',
        'Column chart: Numbers',
        'Column chart: Remarks',
        'Pie chart: Shares',
        'Scatter chart: Curve',
    ]);

    const charts = await images(page);
    expect(charts).toHaveLength(names.length);
    for (const [i, chart] of charts.entries()) {
        const px = await lattice(page, chart);
        const count = (c: number[]) => px.filter((p) => is(p, c)).length;
        expect(count(PLACEHOLDER), `${names[i]}: no grey box`).toBeLessThan(px.length / 10);
        expect(count(BLUE), `${names[i]}: the first series`).toBeGreaterThan(3);
        expect(count(ORANGE), `${names[i]}: the second series`).toBeGreaterThan(3);
        /* The line on the second axis is the third series. */
        if (i < 2) expect(count(GREY), `${names[i]}: the line`).toBeGreaterThan(3);
    }
});
