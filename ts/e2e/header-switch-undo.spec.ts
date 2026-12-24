import { test, expect, type Page } from '@playwright/test';
import { boot, openTab, settle } from './helpers/editor';
import { press } from './helpers/cells';
import { pageCard } from './helpers/bands';
import { savedXml } from './helpers/outline';

/* Issue #1118 - ticking "Different first page" inside an open header makes an
 * empty header for the first page and puts the caret into it. It was two undo
 * steps: the first Ctrl+Z took back a part nobody had seen being made, and the
 * box stayed ticked. Real clicks and keys. */

const first = (page: Page) => page.getByRole('checkbox', { name: 'Different first page' });

/** The header the page shows, as the screen reader has it. */
const header = (page: Page) => page.locator('.a11y-mirror [role="banner"]').first();

/** The header of page 1 with a text in it, and its tab open. */
async function inTheHeader(page: Page): Promise<void> {
    await boot(page);
    const card = await pageCard(page, 0);
    await page.mouse.dblclick((card.left + card.right) / 2, card.top + 30);
    await expect(page.locator('.story-band')).toHaveCount(1);
    await page.keyboard.type('On every page');
    await expect(header(page)).toHaveText('On every page');
    await openTab(page, 'Header & Footer');
}

test('one Ctrl+Z takes "Different first page" back, header and all', async ({ page }) => {
    await inTheHeader(page);
    await first(page).check();
    await settle(page);
    expect(await savedXml(page)).toContain('<w:titlePg');

    await press(page, 'Control+z');
    await expect(first(page)).not.toBeChecked();
    expect(await savedXml(page)).not.toContain('<w:titlePg');
    /* Still in the header, where the caret was. */
    await expect(page.locator('.story-band')).toHaveCount(1);
    await page.keyboard.type('!');
    await expect(header(page)).toHaveText('On every page!');
    /* The next step is what was typed, never something unseen. */
    await press(page, 'Control+z');
    await expect(header(page)).toHaveText('On every page');
});

test('what is typed behind the tick is a step of its own', async ({ page }) => {
    await inTheHeader(page);
    await first(page).check();
    await page.locator('textarea[data-nge-hidden-input]').focus();
    await page.keyboard.type('On the first page');
    await settle(page);
    const both = await savedXml(page);
    expect(both.match(/<w:headerReference\b/g)).toHaveLength(2);

    await press(page, 'Control+z');
    await expect(first(page)).toBeChecked();
    await press(page, 'Control+z');
    await expect(first(page)).not.toBeChecked();
    expect((await savedXml(page)).match(/<w:headerReference\b/g)).toHaveLength(1);
    await press(page, 'Control+y');
    await press(page, 'Control+y');
    await expect(first(page)).toBeChecked();
    expect(await savedXml(page)).toBe(both);
});
