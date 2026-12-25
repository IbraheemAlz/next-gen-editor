import { test, expect } from '@playwright/test';
import { boot, settle } from './helpers/editor';
import { newDocument } from './helpers/files';

/* Found by walking: a right click on a tab stop's mark made it a stop of the
 * next kind, as a click does, and the text at it jumped to another place. */
test('the right button of the mouse changes no mark of the ruler', async ({ page }) => {
    await boot(page);
    await newDocument(page);
    await page.keyboard.type('Desk\tSAR 700');
    const strip = (await page.locator('.nge-ruler__strip').boundingBox())!;
    await page.mouse.click(strip.x + strip.width / 2, strip.y + strip.height / 2);
    const mark = page.locator('.nge-ruler__tab');
    await expect(mark).toHaveAttribute('data-kind', 'Left');

    await mark.click({ button: 'right' });
    await settle(page);
    await expect(mark).toHaveAttribute('data-kind', 'Left');
    const start = page.locator('.nge-ruler__handle--left-indent');
    const from = (await start.boundingBox())!;
    const y = from.y + from.height / 2;
    await page.mouse.move(from.x + from.width / 2, y);
    await page.mouse.down({ button: 'right' });
    await page.mouse.move(from.x + 60, y, { steps: 4 });
    await page.mouse.up({ button: 'right' });
    await settle(page);
    expect((await start.boundingBox())!.x).toBeCloseTo(from.x, 0);

    await mark.click();
    await expect(mark).toHaveAttribute('data-kind', 'Center');
});
