import { expect, test, type Page } from '@playwright/test';
import { settle } from './helpers/editor';
import { blank, keys, type } from './helpers/arabic';

/* Issue #1472: a line of Arabic with numbers and Latin names is highlighted in
 * pieces, one for each stretch read one way. Where two pieces meet they have
 * ONE edge: a 64th of a pixel between them shows as a white line through the
 * highlight, wherever the middle of a pixel lies in it. */

const REPORT = [
    'حصيلة عام 2026: استفاد من البرامج 12,480 شخصا (منهم 6,830 طفلا)، بزيادة 18.5% عن عام 2025',
    'وقعت الجمعية اتفاقية مع UNICEF ومنصة Google Classroom لتدريب 340 معلما في 27 مدرسة',
    'أرسلت الوثائق بصيغة PDF وصيغة Excel إلى info@example.org يوم 14/03/2026 مع 3 ملاحق',
];

/** The pieces that nearly touch the one beside them, and how far they are from it. */
const seams = (page: Page, of: string) =>
    page.evaluate((of) => {
        const pieces = [...document.querySelectorAll(of)].map((e) => e.getBoundingClientRect());
        const lines = new Map<number, DOMRect[]>();
        for (const r of pieces.filter((r) => r.width > 0)) {
            lines.set(Math.round(r.top), [...(lines.get(Math.round(r.top)) ?? []), r]);
        }
        const gaps = [...lines.values()].flatMap((line) =>
            line
                .sort((a, b) => a.left - b.left)
                .slice(1)
                .map((r, i) => r.left - line[i]!.right),
        );
        return gaps.filter((gap) => Math.abs(gap) < 0.5);
    }, of);

test('the pieces of a highlighted line touch each other', async ({ page }) => {
    await blank(page);
    await type(page, REPORT.join('\n'));
    /* Justified lines lie at every fraction of a pixel. */
    await keys(page, 'Control+a', 'Control+j');
    await settle(page);
    const selected = await seams(page, '.editor-page .selection-rect');
    expect(selected.length).toBeGreaterThan(20);
    expect(selected.filter((gap) => gap !== 0)).toEqual([]);
});

test('so do the pieces of a word that was looked for', async ({ page }) => {
    await blank(page);
    await type(page, `${'من عام 2026 مع UNICEF في '.repeat(24)}`);
    await keys(page, 'Control+a', 'Control+j', 'Control+Home', 'Control+f');
    await page.keyboard.insertText('عام 2026 مع UNICEF في');
    await expect.poll(() => page.locator('.nge-find-highlight').count()).toBeGreaterThan(60);
    const found = await seams(page, '.editor-page .nge-find-highlight');
    expect(found.length).toBeGreaterThan(40);
    expect(found.filter((gap) => gap !== 0)).toEqual([]);
});
