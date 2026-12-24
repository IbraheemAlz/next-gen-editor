import { test, expect, type Page } from '@playwright/test';
import { boot, settle } from './helpers/editor';
import { crash } from './helpers/event-log';
import { setTracking } from './helpers/review';

/* Issue #1230 - what is typed in one go comes back with one Ctrl+Z, whichever
 * keyboard it is typed on. Where the accent is a key of its own (Spanish,
 * Portuguese, US International), and with every input method, the browser sends
 * such a letter as a composition: each one cut the text into two more steps.
 *
 * Composed through Chrome's own input method, so the text input gets the events
 * a user's gets. They were read off a real dead key (`ibus`, Chrome on Linux):
 * `compositionstart`, `compositionupdate ´`, `compositionupdate é`,
 * `compositionend é`; a Mac sends the same. The rule and its native tests:
 * `crates/engine-wasm/src/undo_burst.rs`, `composed_typing_tests.rs`. */

const INPUT = 'textarea[data-nge-hidden-input]';

/** The system's input method: `shows` one text after the other, and then
 *  commits `text`, or gives it up. */
async function compose(page: Page, shows: readonly string[], text?: string): Promise<void> {
    const cdp = await page.context().newCDPSession(page);
    for (const shown of text === undefined ? [...shows, ''] : shows) {
        const end = shown.length;
        const at = { selectionStart: end, selectionEnd: end };
        await cdp.send('Input.imeSetComposition', { text: shown, ...at });
    }
    if (text !== undefined) await cdp.send('Input.insertText', { text });
    await cdp.detach();
}

/** The document's one line, as the screen reader has it: reading it moves no
 *  caret, which would end the typing. */
async function says(page: Page, text: string): Promise<void> {
    await settle(page);
    await expect(page.locator('.a11y-mirror p')).toHaveText([text]);
}

const press = async (page: Page, key: string): Promise<void> => {
    await page.keyboard.press(key);
    await settle(page);
};

/** `Base`, and the caret behind it: what is typed next is another step. */
async function start(page: Page): Promise<void> {
    await boot(page);
    await page.locator(INPUT).focus();
    /* Over the words a new window shows. */
    await page.keyboard.press('ControlOrMeta+a');
    await page.keyboard.type('Base');
    await page.keyboard.press('End');
    await says(page, 'Base');
}

/** Everything typed since {@link start} goes with one Ctrl+Z, and comes back. */
async function oneStep(page: Page, text: string): Promise<void> {
    await says(page, text);
    await press(page, 'ControlOrMeta+z');
    await says(page, 'Base');
    await press(page, 'ControlOrMeta+y');
    await says(page, text);
}

/** ` café mañana Übung ok`, the accents from dead keys. */
async function sentence(page: Page): Promise<void> {
    await page.keyboard.type(' caf');
    await compose(page, ['´'], 'é');
    await page.keyboard.type(' ma');
    await compose(page, ['~'], 'ñ');
    await page.keyboard.type('ana ');
    await compose(page, ['¨'], 'Ü');
    await page.keyboard.type('bung ok');
}

test('a sentence with accents from dead keys is one step to undo', async ({ page }) => {
    await start(page);
    await sentence(page);
    await oneStep(page, 'Base café mañana Übung ok');
});

test('so are Arabic words from an input method', async ({ page }) => {
    await start(page);
    await page.keyboard.type(' ');
    await compose(page, ['م', 'مر', 'مرح', 'مرحب'], 'مرحبا');
    await page.keyboard.type(' ');
    await compose(page, ['ب', 'بك'], 'بكم');
    await oneStep(page, 'Base مرحبا بكم');
});

test('an accent that is given up cuts nothing', async ({ page }) => {
    await start(page);
    await page.keyboard.type(' caf');
    await compose(page, ['´']);
    await page.keyboard.type('e');
    await oneStep(page, 'Base cafe');
});

test('recorded in review mode, and after a crash', async ({ page }) => {
    await start(page);
    await setTracking(page, true);
    await page.locator(INPUT).focus();
    await sentence(page);
    const text = 'Base café mañana Übung ok';
    await says(page, text);
    await crash(page);
    await page.locator(INPUT).focus();
    await says(page, text);
    /* The run goes on, with a letter of either kind. */
    await compose(page, ['´'], 'é');
    await page.keyboard.type('!');
    await oneStep(page, `${text}é!`);
});

/** How many pixels of the first page are painted. */
const ink = (page: Page): Promise<number> =>
    page.evaluate(async () => (await (window as any).__engineClient.probePageInk())[0]);

/* Issue #673 - Chrome on Linux ends the composition without an event then: the
 * accent stayed on the page until the next one. */
test('Ctrl+Z in the middle of a dead key takes the accent off the page', async ({ page }) => {
    await start(page);
    const before = await ink(page);
    await page.keyboard.type(' caf');
    await compose(page, ['´'], '´');
    await press(page, 'ControlOrMeta+z');
    expect(await ink(page), 'the word went').toBe(before);

    await page.keyboard.type(' caf');
    const cdp = await page.context().newCDPSession(page);
    const accent = { text: '´', selectionStart: 1, selectionEnd: 1 };
    await cdp.send('Input.imeSetComposition', accent);
    await settle(page);
    expect(await ink(page)).toBeGreaterThan(before);
    await press(page, 'ControlOrMeta+z');
    await says(page, 'Base');
    expect(await ink(page), 'and so did the accent').toBe(before);
    await page.keyboard.type(' ok');
    await oneStep(page, 'Base ok');
});

/* The browser does not know that the engine stopped: its input method goes on. */
test('a letter that is composed while the engine crashes arrives', async ({ page }) => {
    await start(page);
    await page.keyboard.type(' caf');
    const cdp = await page.context().newCDPSession(page);
    const letter = { text: 'é', selectionStart: 1, selectionEnd: 1 };
    await cdp.send('Input.imeSetComposition', letter);
    await settle(page);
    await crash(page);
    await cdp.send('Input.insertText', { text: 'é' });
    await page.keyboard.type('!');
    await oneStep(page, 'Base café!');
});
