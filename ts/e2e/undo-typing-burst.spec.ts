import { test, expect, type Page } from '@playwright/test';
import { boot, settle } from './helpers/editor';

/* Issue #774 — oracle epic #733, scenario H1: Word for the web (and Google
 * Docs) undo a continuous burst of typing with ONE Ctrl+Z, the caret back
 * where the burst started, and Ctrl+Y brings it all back with the caret at
 * its end. Before #774 every typed character was its own undo step.
 *
 * Every action under test is REAL input: keys through the hidden textarea
 * (`page.keyboard` -> `beforeinput` / `HiddenInput.onKeyDown`), the click
 * through a page canvas (`page.mouse` -> `pointer.ts`). `__dispatch` only
 * opens the fixture document and parks the starting caret (setup). State is
 * read from the engine's own `SELECTION_CHANGED` replies and from the
 * accessibility mirror — both valid under headless Chrome, which never
 * composites the interactive canvas (CLAUDE.md). The engine-side rule and
 * its native tests: `crates/engine-wasm/src/undo_burst.rs`,
 * `undo_burst_tests.rs`. */

test.use({ viewport: { width: 1280, height: 900 } });

const INPUT = 'textarea[data-nge-hidden-input]';

type Step = { kind: 'BLOCK'; idx: number } | { kind: 'CELL'; row: number; col: number };

interface Pos {
    path: { steps: Step[] };
    offset: number;
}

interface Sel {
    range: { start: Pos; end: Pos };
    undo_depth: number;
}

/** Record the latest SELECTION_CHANGED the client fans out (setup). */
async function recordSelection(page: Page): Promise<void> {
    await page.evaluate(() => {
        const w = window as any;
        if (w.__burstSelLog) return;
        w.__burstSelLog = true;
        w.__engineClient.subscribe((e: any) => {
            if (e.type === 'SELECTION_CHANGED') w.__burstSel = e;
        });
    });
}

/** The engine's selection after every command already posted. */
async function sel(page: Page): Promise<Sel> {
    await settle(page);
    return page.evaluate(() => (window as any).__burstSel as Sel);
}

/** `[block, offset]` of the collapsed caret. */
async function caret(page: Page): Promise<[number, number]> {
    const s = await sel(page);
    expect(s.range.start).toEqual(s.range.end);
    const first = s.range.end.path.steps[0];
    return [first && first.kind === 'BLOCK' ? first.idx : -1, s.range.end.offset];
}

/** The body paragraphs' text, from the accessibility mirror. */
async function paragraphs(page: Page): Promise<string[]> {
    await settle(page);
    return page.locator('.a11y-mirror > p').allTextContents();
}

/** Replace the document with plain text, caret parked at the end of
 *  paragraph `block` (setup). */
async function openText(page: Page, text: string, block: number, offset: number): Promise<void> {
    const type = await page.evaluate(
        async ({ t, block, offset }) => {
            const d = (c: unknown): Promise<any> => (window as any).__dispatch(c);
            const evt = await d({
                type: 'OPEN_DOCUMENT',
                bytes: new TextEncoder().encode(t),
                format: 'plain_text',
                name: 'burst.txt',
            });
            const at = { path: { steps: [{ kind: 'BLOCK', idx: block }] }, offset };
            await d({ type: 'SET_SELECTION', range: { start: at, end: at }, caret: at });
            return evt.type as string;
        },
        { t: text, block, offset },
    );
    expect(type).toBe('DOCUMENT_LOADED');
    await settle(page);
    await page.locator(INPUT).focus();
}

/** A real click on page 0 a little right of the drawn caret, on its line:
 *  past the line's ink, so the caret lands at the line's end — where it
 *  already is. Only the click itself is new. */
async function clickRightOfCaret(page: Page): Promise<void> {
    await settle(page);
    const box = await page.locator('.editor-page[data-page-index="0"] .caret').boundingBox();
    if (!box) throw new Error('no caret drawn');
    await page.mouse.click(box.x + 80, box.y + box.height / 2);
}

test.beforeEach(async ({ page }) => {
    test.setTimeout(90_000);
    await boot(page);
    await recordSelection(page);
});

test('H1: one Ctrl+Z undoes a whole typing burst (caret back at its start), one Ctrl+Y redoes it (caret at its end)', async ({
    page,
}) => {
    await openText(page, 'Intro', 0, 5);
    /* A new paragraph, then one continuous burst of typing. */
    await page.keyboard.press('Enter');
    await expect.poll(() => paragraphs(page)).toEqual(['Intro', '']);
    const afterEnter = (await sel(page)).undo_depth;
    await page.keyboard.type('one two three');
    await expect.poll(() => paragraphs(page)).toEqual(['Intro', 'one two three']);
    expect((await sel(page)).undo_depth, 'the burst is ONE undo step').toBe(afterEnter + 1);

    await page.keyboard.press('Control+z');
    await expect.poll(() => paragraphs(page)).toEqual(['Intro', '']);
    expect(await caret(page)).toEqual([1, 0]);

    await page.keyboard.press('Control+y');
    await expect.poll(() => paragraphs(page)).toEqual(['Intro', 'one two three']);
    expect(await caret(page)).toEqual([1, 13]);

    /* Two more: the burst again, then the Enter (a step of its own). */
    await page.keyboard.press('Control+z');
    await page.keyboard.press('Control+z');
    await expect.poll(() => paragraphs(page)).toEqual(['Intro']);
    expect(await caret(page)).toEqual([0, 5]);
});

test('two words typed with a click between them are two undo steps', async ({ page }) => {
    await openText(page, '', 0, 0);
    await page.keyboard.type('alpha');
    await expect.poll(() => paragraphs(page)).toEqual(['alpha']);
    /* The click lands the caret where it already was: only the click ends
       the first burst. */
    await clickRightOfCaret(page);
    expect(await caret(page)).toEqual([0, 5]);
    await page.locator(INPUT).focus();
    await page.keyboard.type(' beta');
    await expect.poll(() => paragraphs(page)).toEqual(['alpha beta']);

    await page.keyboard.press('Control+z');
    await expect.poll(() => paragraphs(page)).toEqual(['alpha']);
    expect(await caret(page)).toEqual([0, 5]);
    await page.keyboard.press('Control+z');
    await expect.poll(() => paragraphs(page)).toEqual(['']);
    expect(await caret(page)).toEqual([0, 0]);
});

test('a Backspace burst is one undo step, separate from the typing before it', async ({ page }) => {
    await openText(page, 'Hello', 0, 5);
    await page.keyboard.type(' world');
    for (let i = 0; i < 3; i++) await page.keyboard.press('Backspace');
    await expect.poll(() => paragraphs(page)).toEqual(['Hello wo']);

    await page.keyboard.press('Control+z');
    await expect.poll(() => paragraphs(page)).toEqual(['Hello world']);
    expect(await caret(page)).toEqual([0, 11]);
    await page.keyboard.press('Control+z');
    await expect.poll(() => paragraphs(page)).toEqual(['Hello']);
    expect(await caret(page)).toEqual([0, 5]);
});
