import { test, expect } from '@playwright/test';
import { boot, documentText } from './helpers/editor';
import { newDocument } from './helpers/files';

/* Found by walking: `Thanks for ` selected with the keys, `Many thanks to you `
 * typed, and two spaces stood in front of the next word. The space of a
 * selection made with the MOUSE stays (word-select-rules.spec.ts); who selects
 * it with the keys types over it, as in Word (measured; Google Docs was not). */

test('words selected with the keys are typed over with the space behind them', async ({ page }) => {
    await boot(page);
    await newDocument(page);
    await page.keyboard.type('Thank Thanks for all');
    await page.keyboard.press('Control+ArrowLeft');
    for (let i = 0; i < 2; i++) await page.keyboard.press('Control+Shift+ArrowLeft');
    await page.keyboard.type('Many thanks to you ');
    expect(await documentText(page)).toBe('Thank Many thanks to you all');
    /* Undone, the words are selected as before: the space goes again. (Nothing
     * reads the text in between: `documentText` selects all of it.) */
    await page.keyboard.press('Control+z');
    await page.keyboard.type('you ');
    expect(await documentText(page)).toBe('Thank you all');
});
