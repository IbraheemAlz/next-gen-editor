import { test, expect, type Page } from '@playwright/test';
import { readFileSync } from 'node:fs';
import { fileURLToPath } from 'node:url';
import { boot, ribbonTool, settle } from './helpers/editor';
import { openFile } from './helpers/files';

/* Tab stops, end to end through the REAL shell:
 *
 * - #639: the automatic tab grid is the document's `<w:defaultTabStop>`
 *   (half an inch when it names none) at every zoom and on every display. It
 *   was 36 px of whatever the page was painted at: 27 pt at 100 % on an
 *   ordinary display, 13.5 pt on a high-DPI one, against 36 pt in the PDF.
 * - #807: a tab starts where its line starts. A stop clicked on the ruler
 *   stands under its marker in a paragraph with a first-line indent (the tab
 *   used to land an indent further right), and a hanging indent is a stop
 *   itself: the classic `1.` Tab `Text`.
 * - #808: the line breaker knows how wide a tab is, so a word typed behind a
 *   tab near the end of the line wraps instead of running past the margin.
 *
 * Every input under test is a key press, a mouse drag or a click; the caret
 * overlay (`.caret`, a DOM element, valid under headless Chrome) is read
 * against the page card, in points from the paragraph's leading margin. */

const INPUT = 'textarea[data-nge-hidden-input]';
const PAGE = '.editor-page[data-page-index="0"]';
/** A4, the page of a new document and of the fixture, 1-inch margins. */
const PAGE_PT = 595.3;
const MARGIN_PT = 72;
const COLUMN_PT = PAGE_PT - 2 * MARGIN_PT;
/** Half an inch. */
const TAB_PT = 36;

test.use({ viewport: { width: 1280, height: 1000 } });

interface Caret {
    /** Points from the leading margin, along the reading direction. */
    at: number;
    /** Page-local CSS px. */
    y: number;
}

/** Where the caret overlay is drawn. In a right-to-left paragraph the bar ends
 *  at its place (#1233). */
async function caret(page: Page, dir: 'ltr' | 'rtl' = 'ltr'): Promise<Caret> {
    await settle(page);
    await expect(page.locator('.caret')).toHaveCount(1);
    const { left, right, y, width } = await page.evaluate((card) => {
        const c = document.querySelector('.caret')!.getBoundingClientRect();
        const p = document.querySelector(card)!.getBoundingClientRect();
        return { left: c.left - p.left, right: c.right - p.left, y: c.top - p.top, width: p.width };
    }, PAGE);
    const pt = ((dir === 'ltr' ? left : right) * PAGE_PT) / width;
    return { at: dir === 'ltr' ? pt - MARGIN_PT : PAGE_PT - MARGIN_PT - pt, y };
}

/** The caret stands `pt` points from the leading margin. Half a point: the
 *  overlay is placed on whole device px. */
function expectAt(got: Caret, pt: number, what: string): void {
    expect(Math.abs(got.at - pt), `${what}: ${got.at.toFixed(2)} pt, not ${pt}`).toBeLessThan(0.75);
}

/** Boot, and leave the document one empty paragraph with the caret in it. */
async function emptyDocument(
    page: Page,
    direction: 'Left to right' | 'Right to left',
): Promise<void> {
    await boot(page);
    await page.locator(INPUT).focus();
    await page.keyboard.press('ControlOrMeta+a');
    await page.keyboard.press('Backspace');
    await (await ribbonTool(page, 'Home', direction)).click();
    /* Its box would lie over the ruler. */
    await page.keyboard.press('Escape');
    await page.locator(INPUT).focus();
    await settle(page);
}

async function setZoom(page: Page, zoom: number): Promise<void> {
    await page.locator('.nge-zoom__select').first().selectOption(String(zoom));
    await expect(page.locator('.nge-zoom__select').first()).toHaveValue(String(zoom));
    await page.locator(INPUT).focus();
    await settle(page);
}

/** Drag the ruler element `selector` by `dx` CSS px. */
async function dragOnRuler(page: Page, selector: string, dx: number): Promise<void> {
    const box = (await page.locator(selector).boundingBox())!;
    const from = { x: box.x + box.width / 2, y: box.y + box.height / 2 };
    await page.mouse.move(from.x, from.y);
    await page.mouse.down();
    await page.mouse.move(from.x + dx / 2, from.y, { steps: 3 });
    await page.mouse.move(from.x + dx, from.y, { steps: 3 });
    await page.mouse.up();
    await settle(page);
}

/** Click a left tab stop onto the ruler, `pt` points from the margin. */
async function clickStop(page: Page, pt: number): Promise<void> {
    const strip = (await page.locator('.nge-ruler__strip').boundingBox())!;
    const x = ((MARGIN_PT + pt) * strip.width) / PAGE_PT;
    await page.mouse.click(strip.x + x, strip.y + strip.height / 2);
    await settle(page);
    await expect(page.locator('.nge-ruler__tab')).toHaveCount(1);
}

for (const deviceScaleFactor of [1, 2]) {
    test.describe(`on a display with ${deviceScaleFactor} device px per CSS px`, () => {
        test.use({ deviceScaleFactor });

        test('#639: the Tab key moves the caret by half inches, at 100 % and at 200 %', async ({
            page,
        }) => {
            await emptyDocument(page, 'Left to right');
            for (const zoom of [1, 2]) {
                await setZoom(page, zoom);
                /* At the start of the paragraph. */
                const start = await caret(page);
                expectAt(start, 0, `an empty paragraph at ${zoom}`);
                for (const n of [1, 2, 3]) {
                    await page.keyboard.press('Tab');
                    expectAt(await caret(page), n * TAB_PT, `Tab ${n} at ${zoom}`);
                }
                /* Between words: on to the next half inch. */
                await page.keyboard.type('one');
                const word = await caret(page);
                await page.keyboard.press('Tab');
                const next = (Math.floor(word.at / TAB_PT) + 1) * TAB_PT;
                expectAt(await caret(page), next, `Tab after a word at ${zoom}`);
                await page.keyboard.type('two');
                await page.keyboard.press('ControlOrMeta+a');
                await page.keyboard.press('Backspace');
            }
        });

        test('#639: in a right-to-left paragraph the same stops count from the right margin', async ({
            page,
        }) => {
            await emptyDocument(page, 'Right to left');
            for (const zoom of [1, 2]) {
                await setZoom(page, zoom);
                expectAt(await caret(page, 'rtl'), 0, `an empty paragraph at ${zoom}`);
                for (const n of [1, 2]) {
                    await page.keyboard.press('Tab');
                    expectAt(await caret(page, 'rtl'), n * TAB_PT, `Tab ${n} at ${zoom}`);
                }
                await page.keyboard.press('ControlOrMeta+a');
                await page.keyboard.press('Backspace');
            }
        });
    });
}

const DOCX = 'application/vnd.openxmlformats-officedocument.wordprocessingml.document';
const FIXTURES = '../../crates/format-docx/tests/fixtures/';

test('#639 / #807: a document with a quarter-inch grid of its own, opened and typed into', async ({
    page,
}) => {
    await boot(page);
    const name = 'default_tab_stop.docx';
    await openFile(page, {
        name,
        mimeType: DOCX,
        buffer: readFileSync(fileURLToPath(new URL(FIXTURES + name, import.meta.url))),
    });
    await expect(page.locator('.a11y-mirror p').nth(1)).toContainText('Hanging');
    await page.locator(INPUT).focus();

    /* Paragraph 1 is `<tab>one<tab>two<tab><tab>three`. */
    await page.keyboard.press('ControlOrMeta+Home');
    expectAt(await caret(page), 0, 'the start of the document');
    await page.keyboard.press('ArrowRight');
    expectAt(await caret(page), 18, 'behind its first tab');
    await page.keyboard.press('Tab');
    expectAt(await caret(page), 36, 'behind a tab typed there');

    /* Paragraph 2 is `1.<tab>Hanging`, hung out by a third of an inch: its
       tab goes to the indent, not to the grid's stop in front of it. */
    await page.keyboard.press('ArrowDown');
    await page.keyboard.press('Home');
    expectAt(await caret(page), 0, 'the hanging label');
    for (let i = 0; i < 3; i++) await page.keyboard.press('ArrowRight');
    expectAt(await caret(page), 24, 'the text at the indent');
});

test('#807: a stop clicked on the ruler stands under its marker in an indented first line', async ({
    page,
}) => {
    await emptyDocument(page, 'Left to right');
    await dragOnRuler(page, '.nge-ruler__handle--first-line', 56);
    const indent = await caret(page);
    expect(indent.at, 'the first line is indented').toBeGreaterThan(30);

    await clickStop(page, 150);

    await page.keyboard.press('Tab');
    /* The bug: an indent further right than the marker. */
    expectAt(await caret(page), 150, 'behind the tab');
    /* A tab past the last stop: the half-inch grid from the margin. */
    await page.keyboard.press('Tab');
    expectAt(await caret(page), 5 * TAB_PT, 'behind the next tab');
});

test('#807: a hanging indent made on the ruler is where the tab behind `1.` goes', async ({
    page,
}) => {
    await emptyDocument(page, 'Left to right');
    /* Both handles in by about 0.7 in (off the grid), then the first line
       back out to the margin. */
    await dragOnRuler(page, '.nge-ruler__handle--left-indent', 68);
    const indent = (await caret(page)).at;
    expect(indent, 'indented, past the first half inch').toBeGreaterThan(TAB_PT + 6);
    await dragOnRuler(page, '.nge-ruler__handle--first-line', -68);
    expectAt(await caret(page), 0, 'the first line hangs out');

    await page.keyboard.type('1.');
    await page.keyboard.press('Tab');
    expectAt(await caret(page), indent, 'the text behind the label');
});

test('#808: words typed behind a stop near the right margin wrap inside the column', async ({
    page,
}) => {
    await emptyDocument(page, 'Left to right');
    const first = await caret(page);
    const stop = COLUMN_PT - 60;
    await clickStop(page, stop);
    await page.keyboard.type('ab');
    await page.keyboard.press('Tab');
    expectAt(await caret(page), stop, 'behind the tab');
    /* The bug: the breaker took the tab for a few px, so it filled the line
       with ten more words and painted them past the page. */
    for (const letter of 'mm mm mm') {
        await page.keyboard.type(letter);
        const c = await caret(page);
        expect(c.at, `the caret inside the column: ${c.at}`).toBeLessThanOrEqual(COLUMN_PT + 0.75);
    }
    const end = await caret(page);
    expect(end.y, 'the second word is on the second line').toBeGreaterThan(first.y + 5);
    await page.keyboard.press('Home');
    expectAt(await caret(page), 0, 'where it starts at the margin');
    await page.keyboard.press('ArrowUp');
    await page.keyboard.press('End');
    const line1 = await caret(page);
    expect(line1.y, 'the first word stayed').toBeCloseTo(first.y, 0);
    expect(line1.at, 'behind the stop').toBeGreaterThan(stop + 20);
});

test('#808: a word that does not fit behind a tab takes the tab to the next line', async ({
    page,
}) => {
    await emptyDocument(page, 'Left to right');
    const first = await caret(page);
    /* A line of text that ends right behind the column's last but one half
       inch, so the tab goes to the last one … */
    const last = Math.floor(COLUMN_PT / TAB_PT) * TAB_PT;
    let at = first;
    while (at.at < last - TAB_PT - 40) {
        await page.keyboard.type('mm ');
        at = await caret(page);
    }
    while (at.at < last - TAB_PT + 3) {
        await page.keyboard.type('i');
        at = await caret(page);
    }
    expect(at.y, 'still one line').toBeCloseTo(first.y, 0);
    await page.keyboard.press('Tab');
    const tab = await caret(page);
    expectAt(tab, last, 'the tab near the end of the line');
    expect(tab.y, 'on the first line').toBeCloseTo(first.y, 0);

    /* … where a word is typed that is wider than what is left. */
    const room = COLUMN_PT - last;
    let word = 0;
    const seen: Caret[] = [];
    while (word <= room + 2) {
        await page.keyboard.type('n');
        const c = await caret(page);
        seen.push(c);
        expect(c.at, `the caret inside the column: ${c.at}`).toBeLessThanOrEqual(COLUMN_PT + 0.75);
        const from = c.y > first.y + 5 ? TAB_PT : last;
        word = c.at - from;
    }
    /* It took its tab along: line 2 starts with the tab. */
    const end = seen[seen.length - 1]!;
    expect(end.y, 'on the second line').toBeGreaterThan(first.y + 5);
    await page.keyboard.press('Home');
    expectAt(await caret(page), 0, 'line 2 starts with the tab');
    await page.keyboard.press('ArrowRight');
    expectAt(await caret(page), TAB_PT, 'the word at its first stop');
});
