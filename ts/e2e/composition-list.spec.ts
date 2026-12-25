/* Issue #2 - an input method opens its list of signs below the caret of the
 * text input. That caret is as tall as the input's letters, so they are as
 * tall as the line on the page: the list stands under the word one composes,
 * not on it.
 *
 * Seen with a real input method (ibus with the Cangjie table) on 2026-12-25;
 * a browser test cannot ask where the system's window is. */
import { test, expect, type Page } from '@playwright/test';
import { boot, ribbonTool, settle } from './helpers/editor';

interface Places {
    /** Top and bottom of the caret on the page. */
    caret: [number, number];
    /** Top and bottom of the caret the text input has. */
    input: [number, number];
}

async function places(page: Page): Promise<Places> {
    return page.evaluate(() => {
        const input = document.querySelector<HTMLElement>('textarea[data-nge-hidden-input]')!;
        const box = document.querySelector('.caret')!.getBoundingClientRect();
        const { fontFamily, fontSize, paddingTop, borderTopWidth } = getComputedStyle(input);
        const letter = document.createElement('span');
        letter.textContent = 'x';
        Object.assign(letter.style, { position: 'absolute', lineHeight: 'normal', fontFamily, fontSize });
        document.body.append(letter);
        const top =
            input.getBoundingClientRect().top + parseFloat(paddingTop) + parseFloat(borderTopWidth);
        const height = letter.getBoundingClientRect().height;
        letter.remove();
        return { caret: [box.top, box.bottom], input: [top, top + height] };
    });
}

for (const [size, steps] of [
    ['12', 0],
    ['24', 0],
    ['48', 0],
    ['24', 3],
] as const) {
    test(`the list is below a line of ${size} points, ${steps} steps nearer`, async ({ page }) => {
        await boot(page);
        await page.keyboard.press('Control+a');
        await page.keyboard.press('Delete');
        const box = await ribbonTool(page, 'Home', 'Font size (pt)', 'spinbutton');
        await box.fill(size);
        await box.press('Enter');
        for (let i = 0; i < steps; i++) {
            await page.locator('.nge-zoom').getByRole('button', { name: 'Zoom in' }).click();
        }
        await settle(page);
        await page.keyboard.type('word');
        await settle(page);

        const { caret, input } = await places(page);
        expect(Math.abs(input[0] - caret[0]), 'both begin at the top of the line').toBeLessThan(1.5);
        const height = caret[1] - caret[0];
        expect(input[1], 'the list opens below the line').toBeGreaterThan(caret[1] - 0.03 * height);
        expect(input[1], 'and not a line further down').toBeLessThan(caret[1] + 0.35 * height);
    });
}
