import { expect, type Page } from '@playwright/test';
import { settle } from './editor';

/* The picture's own controls through the real mouse (issue #853): the bar
 * above the picture, the black crop handles, the rotation handle. */

export const bar = (page: Page) => page.getByRole('toolbar', { name: 'Picture', exact: true });
export const tool = (page: Page, name: string) =>
    bar(page).getByRole('button', { name, exact: true });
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
    await tool(page, 'Crop').click();
    await expect(cropLayer(page)).toBeVisible();
    await expect(page.locator('.image-crop__picture img')).toHaveCSS('visibility', 'visible');
}

/** `got` is `want` thousandths of a percent, to half a pixel of the frame. */
export const share = (got: number | undefined, want: number): void =>
    expect(Math.abs((got ?? 0) - want), `${got} is about ${want}`).toBeLessThan(600);
