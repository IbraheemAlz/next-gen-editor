import { test, expect, type Locator, type Page } from '@playwright/test';
import { bandBox, pageCard } from './helpers/bands';
import { boot, ribbonTool, settle } from './helpers/editor';
import { pickTableSize } from './helpers/tables';

/* Issue #776 (oracle row J4) — Backspace right after a letter and its
 * combining marks deletes the LAST mark alone, the next press the bare
 * letter: `كَتَبَ` → `كَتَب` → `كَتَ`. Word for the web and Google Docs both do;
 * ours deleted letter + haraka in one press, so a wrong haraka could not be
 * fixed without retyping its letter. The arrows, a forward Delete and
 * Ctrl+Backspace keep stepping whole grapheme clusters / words, and what a
 * reader sees as one symbol (an emoji sequence) still goes in one press.
 *
 * Every action is real input: the text is typed and the keys are pressed on
 * the hidden textarea, the table and the header are reached through the
 * toolbar and a double-click, review mode through its toolbar button. The
 * text is read from the accessibility mirror (valid under headless Chrome).
 * The tree-level rule is pinned in `engine::backspace_tests`, the notes and
 * text boxes in `engine-wasm::backspace_mark_tests`. */

test.use({ viewport: { width: 1280, height: 1000 } });

const KATABA = 'كَتَبَ';
const NO_FATHA = 'كَتَب';
const NO_BEH = 'كَتَ';

/** The mirror's text as code points: a missing haraka is invisible in a
 *  failure message, `U+064E` is not. */
const points = (s: string): string =>
    [...s].map((c) => c.codePointAt(0)!.toString(16).padStart(4, '0')).join(' ');

async function expectText(page: Page, at: Locator, text: string): Promise<void> {
    await settle(page);
    await expect.poll(async () => points((await at.textContent()) ?? '')).toBe(points(text));
}

/** Boot with an empty document, the caret in it. */
async function empty(page: Page): Promise<Locator> {
    await boot(page);
    await page.locator('textarea[data-nge-hidden-input]').focus();
    await page.keyboard.press('Control+A');
    await page.keyboard.press('Delete');
    const body = page.locator('.a11y-mirror > p').first();
    await expectText(page, body, '');
    return body;
}

/** Type the word, then the two presses. */
async function typeAndBackspace(page: Page, at: Locator): Promise<void> {
    await page.keyboard.type(KATABA);
    await expectText(page, at, KATABA);
    await page.keyboard.press('Backspace');
    await expectText(page, at, NO_FATHA);
    await page.keyboard.press('Backspace');
    await expectText(page, at, NO_BEH);
}

test('Backspace takes the haraka, then the letter; one undo brings both back', async ({ page }) => {
    const body = await empty(page);
    await typeAndBackspace(page, body);
    /* The two presses are one Backspace burst (#774). */
    await page.keyboard.press('Control+z');
    await expectText(page, body, KATABA);
    /* The corrected haraka lands on the letter that stayed. */
    await page.keyboard.press('Backspace');
    await page.keyboard.type('\u0650');
    await expectText(page, body, NO_FATHA + '\u0650');
});

test('a shadda and its vowel, a Hebrew point and a Latin accent take a press each', async ({ page }) => {
    const body = await empty(page);
    for (const text of ['\u0628\u0651\u064E', '\u05E9\u05C1\u05B8', 'e\u0302\u0301']) {
        await page.keyboard.type(text);
        await expectText(page, body, text);
        for (let left = 2; left >= 0; left--) {
            await page.keyboard.press('Backspace');
            await expectText(page, body, [...text].slice(0, left).join(''));
        }
    }
});

/* Issue #811 (Word for the web, 2026-12-24) — a ZWNJ (Persian Shift+Space)
 * or a ZWJ right before the caret goes alone, the letter stays: the `x`
 * typed next stands right behind the word. */
test('Backspace behind a ZWNJ or a ZWJ takes the invisible character alone', async ({ page }) => {
    const body = await empty(page);
    for (const [word, joiner] of [
        ['\u0645\u06CC', '\u200C'],
        ['\u0628\u0647', '\u200D'],
    ] as const) {
        await page.keyboard.type(word + joiner);
        await expectText(page, body, word + joiner);
        await page.keyboard.press('Backspace');
        await expectText(page, body, word);
        await page.keyboard.type('x');
        await expectText(page, body, word + 'x');
        /* The next presses are letters: nothing invisible was left behind. */
        for (const left of [word, word.slice(0, 1), '']) {
            await page.keyboard.press('Backspace');
            await expectText(page, body, left);
        }
    }
});

test('an emoji sequence goes in one press', async ({ page }) => {
    const body = await empty(page);
    for (const emoji of ['\u{1F468}\u200D\u{1F469}\u200D\u{1F467}', '\u2764\uFE0F', '1\uFE0F\u20E3']) {
        await page.keyboard.insertText('x' + emoji);
        await expectText(page, body, 'x' + emoji);
        await page.keyboard.press('Backspace');
        await expectText(page, body, 'x');
        await page.keyboard.press('Backspace');
        await expectText(page, body, '');
    }
});

test('the arrows, Delete and Ctrl+Backspace still step whole clusters and words', async ({ page }) => {
    const body = await empty(page);
    await page.keyboard.type(KATABA);
    await expectText(page, body, KATABA);
    /* Right is logically backward in a right-to-left paragraph: one press
       lands before `بَ`, not between the letter and its fatha. */
    await page.keyboard.press('ArrowRight');
    await page.keyboard.type('Q');
    await expectText(page, body, NO_BEH + 'Q' + '\u0628\u064E');
    await page.keyboard.press('Delete');
    await expectText(page, body, NO_BEH + 'Q');
    await page.keyboard.press('Backspace');
    await expectText(page, body, NO_BEH);
    await page.keyboard.press('Control+Backspace');
    await expectText(page, body, '');
});

test('the same in a table cell and in a header', async ({ page }) => {
    await empty(page);
    await pickTableSize(page);
    const cell = page.locator('.a11y-mirror td[role="gridcell"]').first();
    await expect(cell).toHaveCount(1);
    await page.locator('textarea[data-nge-hidden-input]').focus();
    await typeAndBackspace(page, cell);

    const card = await pageCard(page, 0);
    await page.mouse.dblclick((card.left + card.right) / 2, card.top + 30);
    await bandBox(page, 0, false);
    await typeAndBackspace(page, page.locator('.a11y-mirror [role="banner"] p').first());
    await expectText(page, cell, NO_BEH);
});

test('review mode records the haraka alone as deleted', async ({ page }) => {
    const body = await empty(page);
    await page.keyboard.type(KATABA);
    await expectText(page, body, KATABA);
    const track = await ribbonTool(page, 'Review', 'Track changes');
    await track.click();
    await expect(track).toHaveAttribute('aria-pressed', 'true');
    const input = page.locator('textarea[data-nge-hidden-input]');
    /* Asked for at each click: a folded group closes behind it. */
    const acceptAll = async () =>
        (await ribbonTool(page, 'Review', 'Accept all revisions')).click();

    /* One press: nothing is removed yet; accepting removes the fatha alone. */
    await input.focus();
    await page.keyboard.press('Control+End');
    await page.keyboard.press('Backspace');
    await expectText(page, body, KATABA);
    await acceptAll();
    await expectText(page, body, NO_FATHA);
    await input.focus();
    await page.keyboard.press('Control+z');
    await expectText(page, body, KATABA);

    /* The caret stepped over the struck fatha, so a second press strikes the
       bare letter: accepting both leaves the rest of the word. */
    await page.keyboard.press('Control+z');
    await page.keyboard.press('Control+End');
    await page.keyboard.press('Backspace');
    await page.keyboard.press('Backspace');
    await expectText(page, body, KATABA);
    await acceptAll();
    await expectText(page, body, NO_BEH);
});
