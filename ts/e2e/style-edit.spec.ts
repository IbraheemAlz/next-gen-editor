import { readFileSync } from 'node:fs';
import { fileURLToPath } from 'node:url';
import { test, expect, type Locator, type Page } from '@playwright/test';
import { boot, settle } from './helpers/editor';
import { openThroughFileMenu } from './helpers/review';

/* "Edit style" on a German document with a header, a footnote and a text box:
 * the page follows at once wherever the style is used (#966). */

const GERMAN = readFileSync(
    fileURLToPath(
        new URL('../../crates/format-docx/tests/fixtures/lists_and_headings.docx', import.meta.url),
    ),
);
const mirror = (page: Page): Locator => page.locator('.a11y-mirror');

test.beforeEach(async ({ page }) => {
    await boot(page);
    await openThroughFileMenu(page, GERMAN);
    await expect(mirror(page)).toContainText('Note item');
});

/** "Edit style <name>", `change` made, applied. */
async function editStyle(
    page: Page,
    name: string,
    change: (dialog: Locator) => Promise<void>,
): Promise<void> {
    await page.locator('.nge-styles__trigger').click();
    await page.getByRole('menuitem', { name: `Edit style ${name}`, exact: true }).click();
    const dialog = page.getByRole('dialog', { name: /Edit style/ });
    await change(dialog);
    await dialog.getByRole('button', { name: 'Apply' }).click();
    await expect(dialog).toHaveCount(0);
    await settle(page);
}

/* Where the stories stand on the A4 page (CSS px; the page has no other ink
 * there): the header, the body, the text box at its right, the two lines of
 * the footnote. */
const PLACES: Record<string, [x: number, y: number, w: number, h: number]> = {
    header: [96, 48, 200, 40],
    body: [96, 100, 200, 250],
    'text box': [440, 100, 200, 800],
    footnote: [96, 994, 200, 33],
};

/** Which colours the text of each place has. */
async function inks(page: Page): Promise<Record<string, string[]>> {
    return page.evaluate(async (places) => {
        const dpr = window.devicePixelRatio;
        const out: Record<string, string[]> = {};
        for (const [name, [x, y, w, h]] of Object.entries(places)) {
            const points = [];
            for (let i = 0; i < w * h; i += 1) {
                points.push({ x: (x! + (i % w!)) * dpr, y: (y! + Math.floor(i / w!)) * dpr });
            }
            const seen = new Set<string>();
            for (const px of await (window as any).__engineClient.probePagePixels(0, points)) {
                const [r, g, b, a] = px as number[];
                if (a! < 200 || g! > 60 || b! > 60) continue;
                if (r! < 60) seen.add('black');
                if (r! > 200) seen.add('red');
            }
            out[name] = [...seen].sort();
        }
        return out;
    }, PLACES);
}

const all = (colour: string): Record<string, string[]> =>
    Object.fromEntries(Object.keys(PLACES).map((place) => [place, [colour]]));

test('the header, the footnote and the text box follow an edited style at once', async ({
    page,
}) => {
    expect(await inks(page)).toEqual(all('black'));
    await editStyle(page, 'Normal', (dialog) =>
        dialog.getByRole('button', { name: '#ff0000' }).click(),
    );
    expect(await inks(page)).toEqual(all('red'));
    await page.keyboard.press('Control+z');
    await settle(page);
    expect(await inks(page)).toEqual(all('black'));
});
