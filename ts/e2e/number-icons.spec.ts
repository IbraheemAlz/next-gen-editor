/* The icons of the lists with numbers: three numbers one can tell apart, on the
 * side where the lines begin, and readable in an interface that runs from right
 * to left too (seen by the owner in the Arabic one, 2026-12-25). */
import { test, expect, type Page } from '@playwright/test';
import { boot, openTab } from './helpers/editor';

interface Row {
    left: number;
    right: number;
    top: number;
    bottom: number;
    /** Below 0 when it is turned round. */
    across: number;
}

async function parts(page: Page, icon: string): Promise<{ numbers: Row[]; lines: Row }> {
    return page.evaluate((name) => {
        const row = (path: SVGGraphicsElement) => {
            const { left, right, top, bottom } = path.getBoundingClientRect();
            return { left, right, top, bottom, across: path.getScreenCTM()!.a };
        };
        const shown = [...document.querySelectorAll<SVGElement>(`svg[data-icon="${name}"]`)];
        const svg = shown.find((s) => s.getBoundingClientRect().width > 0)!;
        const [lines, ...numbers] = [...svg.querySelectorAll('path')];
        return { numbers: numbers.map(row), lines: row(lines!) };
    }, icon);
}

for (const direction of ['ltr', 'rtl'] as const) {
    test(`the numbers of a list's icon stand apart and at the start of its lines (${direction})`, async ({
        page,
    }) => {
        await boot(page);
        await openTab(page, 'Home');
        await page.evaluate((dir) => (document.documentElement.dir = dir), direction);

        const { numbers, lines } = await parts(page, 'numbering');
        expect(numbers).toHaveLength(3);
        numbers.forEach((number, i) => {
            expect(number.across, 'a number is never turned round').toBeGreaterThan(0);
            if (direction === 'ltr') expect(number.right).toBeLessThan(lines.left);
            else expect(number.left).toBeGreaterThan(lines.right);
            /* The boxes are without the line's own width, 1 px. */
            const next = numbers[i + 1];
            if (next) expect(next.top - number.bottom, 'room between two').toBeGreaterThan(1.9);
        });
    });
}
