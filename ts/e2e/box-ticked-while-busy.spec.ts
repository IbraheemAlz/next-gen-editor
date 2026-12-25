import { expect, test, type Locator, type Page } from '@playwright/test';
import { readFileSync } from 'node:fs';
import { fileURLToPath } from 'node:url';
import { boot, documentText, ENGINE_START, settle } from './helpers/editor';
import { crash, engineIsBusy, snapshotted } from './helpers/event-log';
import { block, caretRectAt, client, openDocx } from './helpers/tables';

/* Issues #1465 / #1490 - a check box that is clicked while the engine is busy is ticked,
 * also when the engine crashes before it comes to the click, or the page is loaded anew,
 * and whatever is typed meanwhile. The press only selects the box; what ticks it goes
 * right behind the press, before anybody knows whether there is one. */

const FIXTURE = readFileSync(
    fileURLToPath(
        new URL('../../crates/format-docx/tests/fixtures/content_controls.docx', import.meta.url),
    ),
);

test.use({ viewport: { width: 1280, height: 1400 } });
/* Two or three engines start in each. */
test.beforeEach(() => test.setTimeout(3 * ENGINE_START));

/** Paragraphs of the fixture: "Agree: ☐ yes", and its last line. */
const CHECK = 1;
const END = 16;

const line = (page: Page, idx: number): Locator => page.locator('.a11y-mirror p').nth(idx);

interface Place {
    x: number;
    y: number;
}

/** A form with a check box, the caret in its last line. */
async function openForm(page: Page): Promise<{ box: Place; start: Place; end: Place }> {
    await boot(page);
    await openDocx(page, 'controls.docx', FIXTURE);
    await expect.poll(() => documentText(page), { timeout: 15_000 }).toContain('Every kind');
    const spot = async (idx: number, at: number, beside = 4): Promise<Place> => {
        const from = await caretRectAt(page, block(idx), at);
        const { x, y } = await client(page, from.x, from.y + from.h / 2);
        return { x: x + beside, y };
    };
    const box = await spot(CHECK, 7);
    const start = await spot(CHECK, 0, 1);
    const end = await spot(END, 0);
    await settle(page);
    await expect(line(page, CHECK)).toHaveText('Agree: ☐ yes');
    return { box, start, end };
}

/** The page is loaded anew while the engine still has all of it to do, and somebody
 *  presses Recover. */
async function loadedAnew(page: Page): Promise<void> {
    await page.reload();
    await page.waitForFunction(() => (window as any).__paintIdle === true, undefined, {
        timeout: ENGINE_START,
    });
    await page.evaluate(() => ((window as any).__recovered = false));
    await page
        .locator('[data-kind="previous-session"]')
        .getByRole('button', { name: 'Recover' })
        .click();
    await back(page);
}

/** The document is there again, with whatever is to follow from an answer. */
async function back(page: Page): Promise<void> {
    await page.waitForFunction(() => (window as any).__recovered === true, undefined, {
        timeout: ENGINE_START,
    });
    await settle(page);
    await settle(page);
}

/* The page used to wait for the answer to the press and named the place of the box: what
 * was typed in front of it meanwhile had moved it away from there. */
test('the box is ticked although one types in front of it before the engine answers', async ({
    page,
}) => {
    const { box, start } = await openForm(page);
    await engineIsBusy(page, 1_500);
    await page.mouse.click(box.x, box.y);
    await page.mouse.click(start.x, start.y);
    await page.keyboard.type('My ');
    await settle(page);
    await settle(page);
    await expect(line(page, CHECK)).toHaveText('My Agree: ☒ yes');

    /* The words are one step, the tick is the one before it. */
    await page.keyboard.press('Control+z');
    await expect(line(page, CHECK)).toHaveText('Agree: ☒ yes');
    await page.keyboard.press('Control+z');
    await expect(line(page, CHECK)).toHaveText('Agree: ☐ yes');
});

test('the page is loaded anew: the box is ticked once, and one wrote on where one clicked next', async ({
    page,
}) => {
    const { box, end } = await openForm(page);
    const last = await line(page, END).innerText();
    await engineIsBusy(page);
    await page.mouse.click(box.x, box.y);
    await page.mouse.click(end.x, end.y);
    await page.keyboard.press('Home');
    await page.keyboard.type('My ');
    await loadedAnew(page);
    await expect(line(page, CHECK)).toHaveText('Agree: ☒ yes');
    await expect(line(page, END)).toHaveText(`My ${last}`);
    await expect(page.locator('[data-kind="change-lost"]')).toHaveCount(0);

    /* It is a change like any other: the next crash does not tick it again. */
    await crash(page);
    await expect(line(page, CHECK)).toHaveText('Agree: ☒ yes');
});

test('the engine crashes in a letter: the box clicked behind it is ticked', async ({ page }) => {
    const { box } = await openForm(page);
    await snapshotted(page);
    await page.evaluate(async () => {
        const w = window as any;
        w.__recovered = false;
        await w.__engineClient.armTrap(1, { inside: true });
    });
    await engineIsBusy(page, 2_000);
    await page.keyboard.type('x');
    await page.mouse.click(box.x, box.y);
    /* The mouse is over what the page shows meanwhile. */
    await back(page);
    await expect(line(page, CHECK)).toHaveText('Agree: ☒ yes');
});

test('neither a drag nor a click for the menu ticks it', async ({ page }) => {
    const { box, end } = await openForm(page);
    await engineIsBusy(page);
    await page.mouse.move(box.x, box.y);
    await page.mouse.down();
    await page.mouse.move(box.x + 40, box.y, { steps: 4 });
    await page.mouse.up();
    await page.mouse.click(end.x, end.y);
    await page.mouse.click(box.x, box.y, { button: 'right' });
    await page.keyboard.press('Escape');
    await page.mouse.click(end.x, end.y);
    await page.keyboard.type('.');
    await loadedAnew(page);
    await expect(line(page, CHECK)).toHaveText('Agree: ☐ yes');
});
