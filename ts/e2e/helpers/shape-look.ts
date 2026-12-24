import { expect, type Page } from '@playwright/test';
import { ribbonTool, settle } from './editor';
import { pixels } from './images';
import type { Framed } from './framed-pictures';

/* The Shape tab's menus through the real mouse, and what the page and the file
 * say after them (issues #1304 / #1305). */

type Menu = 'Shape Fill' | 'Shape Outline';

/** Opens one of the two menus. */
export async function openLook(page: Page, menu: Menu): Promise<void> {
    await (await ribbonTool(page, 'Shape', menu)).click();
    await expect(page.getByRole('menu').first()).toBeVisible();
}

/** Opens the menu, and the menu `inside` it, and picks the row `name`. */
export async function pickLook(
    page: Page,
    menu: Menu,
    name: string | RegExp,
    inside?: 'Weight' | 'Dashes',
): Promise<void> {
    await openLook(page, menu);
    if (inside) await page.getByRole('menuitem', { name: inside, exact: true }).click();
    await page
        .getByRole('menuitemradio', { name, exact: typeof name === 'string' })
        .first()
        .click();
    await expect(page.getByRole('menu')).toHaveCount(0);
    await settle(page);
}

/** The colour the worker painted at `(fx, fy)` of `box`, moved by `(dx, dy)`
 *  device px, as `#rrggbb`. */
export async function painted(
    page: Page,
    box: Framed,
    fx: number,
    fy: number,
    dx = 0,
    dy = 0,
): Promise<string> {
    const { x, y, w, h } = box.rect;
    const [px] = await pixels(page, [{ x: x + fx * w + dx, y: y + fy * h + dy }]);
    return `#${(px ?? [0, 0, 0]).slice(0, 3).map((v) => v.toString(16).padStart(2, '0')).join('')}`;
}

/** The markup of the first object of a saved part. */
export const drawn = (xml: string): string =>
    /<w:drawing\b.*?<\/w:drawing>/s.exec(xml)?.[0] ?? '';
