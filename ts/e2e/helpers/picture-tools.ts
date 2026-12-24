import { expect, type Locator, type Page } from '@playwright/test';
import { ribbonTool, settle, type RibbonTab } from './editor';

/* The picture's own controls through the real mouse (issues #853 / #137): the
 * ribbon's Picture tab, "Layout options" beside the picture, the black crop
 * handles, the rotation handle. */

const IN_ROTATE_MENU = [
    'Rotate right 90°',
    'Rotate left 90°',
    'Flip horizontal',
    'Flip vertical',
];

/** A tool of the selected picture, within reach: a turn or a flip is a row of
 *  the Rotate menu, which is opened. */
export async function tool(
    page: Page,
    name: string,
    tab: RibbonTab = 'Picture',
): Promise<Locator> {
    if (!IN_ROTATE_MENU.includes(name)) return ribbonTool(page, tab, name);
    await (await ribbonTool(page, tab, 'Rotate')).click();
    return page.getByRole('menuitem', { name, exact: true });
}
export const layoutOptions = (page: Page) => page.getByRole('button', { name: 'Layout options' });

/** The rows of the one open wrap menu, and the name of the checked one. */
export const wrapRow = (page: Page, name: string) =>
    page.getByRole('menuitemradio', { name, exact: true });
export const wrapNow = (page: Page) => page.getByRole('menuitemradio', { checked: true });

/** Word's Wrap Text, from the ribbon. */
export async function wrapText(page: Page, name: string, tab?: RibbonTab): Promise<void> {
    await (await tool(page, 'Wrap Text', tab)).click();
    await wrapRow(page, name).click();
    await expect(page.getByRole('menu')).toHaveCount(0);
    await settle(page);
}
export const cropLayer = (page: Page) => page.locator('.image-crop');
export const undoButton = (page: Page) => page.getByRole('button', { name: 'Undo', exact: true });

/** The selector of a black crop handle, by the side it stands on. */
export const handle = (id: string): string => `.image-crop__handle--${id}`;

/** The framing of a whole, upright picture. */
export const UNFRAMED = {
    crop_left: 0,
    crop_top: 0,
    crop_right: 0,
    crop_bottom: 0,
    rotation: 0,
    flip_h: false,
    flip_v: false,
};

/** The middle of an element, client px. */
export async function middle(page: Page, selector: string): Promise<{ x: number; y: number }> {
    const box = await page.locator(selector).boundingBox();
    if (!box) throw new Error(`${selector} is not on the page`);
    return { x: box.x + box.width / 2, y: box.y + box.height / 2 };
}

/** A real mouse drag from the middle of `selector` by `(dx, dy)` client px. */
export async function pull(
    page: Page,
    selector: string,
    dx: number,
    dy: number,
    held: 'Shift' | 'Control' | undefined = undefined,
): Promise<void> {
    const from = await middle(page, selector);
    await page.mouse.move(from.x, from.y);
    await page.mouse.down();
    if (held) await page.keyboard.down(held);
    await page.mouse.move(from.x + dx / 2, from.y + dy / 2, { steps: 4 });
    await page.mouse.move(from.x + dx, from.y + dy, { steps: 4 });
    await page.mouse.up();
    if (held) await page.keyboard.up(held);
    await settle(page);
}

/** Presses "Crop" and waits until the picture itself stands in the layer. */
export async function startCrop(page: Page): Promise<void> {
    await (await tool(page, 'Crop')).click();
    await expect(cropLayer(page)).toBeVisible();
    await expect(page.locator('.image-crop__picture img')).toHaveCSS('visibility', 'visible');
}

/** `got` is `want` thousandths of a percent, to half a pixel of the frame. */
export const share = (got: number | undefined, want: number): void =>
    expect(Math.abs((got ?? 0) - want), `${got} is about ${want}`).toBeLessThan(600);
