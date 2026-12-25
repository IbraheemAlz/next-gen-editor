import { test, expect, type Page } from '@playwright/test';
import { bandBox, box, pageCard } from './helpers/bands';
import { boot, scrollViewportTo, settle, viewportScroll } from './helpers/editor';

/* Issue #715 — Undo / Redo of what was written in a header stay in the header
 * of the SAME section, whatever went on in front of it.
 *
 * The open header remembered its section as a raw body block index (the
 * first block of the double-clicked page). The undo stack is shared with
 * the body, so a Ctrl+Z that reaches a body edit made before the header was
 * entered (here: Delete at the end of a section-1 paragraph, which merges
 * the next one into it) puts a block back IN FRONT of that index. The index
 * then named section 1's last paragraph, and the next keystroke landed in
 * section 1's header while the user was editing section 2's. Such a step now
 * leads out of the header, to where it was made, as in Word for the web
 * (issue #1354, `undo-place.spec.ts`).
 *
 * Every action under test is a real input: a click + End + Delete in the
 * body, a double-click in page 2's top margin, typing and Ctrl+Z / Ctrl+Y
 * through the hidden textarea. `__dispatch` only builds the fixture (two
 * sections with their own headers). The header texts are read from the
 * accessibility mirror (`[role="banner"][data-rid]`, one landmark per
 * referenced part), the DOM view of the engine's header parts. */

/** Two `NextPage` sections; each header is its own part. Returns the rids
 *  of section 1's and section 2's header (setup, not under test). */
async function twoSectionsWithOwnHeaders(page: Page): Promise<{ first: string; second: string }> {
    const rids = await page.evaluate(async () => {
        const dispatch = (cmd: unknown): Promise<any> => (window as any).__dispatch(cmd);
        const opened = await dispatch({
            type: 'OPEN_DOCUMENT',
            bytes: new TextEncoder().encode('alpha\nbeta\nend onegamma'),
            format: 'plain_text',
            name: 'hf-undo.txt',
        });
        if (opened.type !== 'DOCUMENT_LOADED') throw new Error(`open: ${opened.type}`);
        const broke = await dispatch({
            type: 'INSERT_SECTION_BREAK',
            at: { path: { steps: [{ kind: 'BLOCK', idx: 2 }] }, offset: 7 },
            kind: 'NextPage',
        });
        if (broke.type !== 'SELECTION_CHANGED') throw new Error(`break: ${broke.type}`);
        /* Section 1's header (materialised by the entry). */
        const one = await dispatch({ type: 'ENTER_HEADER_FOOTER', page: 0, area: 'Header' });
        await dispatch({ type: 'INSERT_TEXT', at: undefined, text: 'Head one' });
        await dispatch({ type: 'EXIT_HEADER_FOOTER' });
        /* Section 2 is born linked: unlink it into its own part. */
        await dispatch({ type: 'ENTER_HEADER_FOOTER', page: 1, area: 'Header' });
        const forked = await dispatch({ type: 'SET_HEADER_FOOTER_LINK', linked: false });
        await dispatch({ type: 'SELECT_ALL' });
        await dispatch({ type: 'INSERT_TEXT', at: undefined, text: 'Head two' });
        await dispatch({ type: 'EXIT_HEADER_FOOTER' });
        return {
            first: one.editing_story?.rid as string,
            second: forked.editing_story?.rid as string,
        };
    });
    expect(rids.first).toBeTruthy();
    expect(rids.second).toBeTruthy();
    expect(rids.second).not.toBe(rids.first);
    await settle(page);
    return rids;
}

const header = (page: Page, rid: string) =>
    page.locator(`.a11y-mirror [role="banner"][data-rid="${rid}"]`);

/** The caret overlay lies inside page `idx`'s header band. */
async function expectCaretInHeaderBand(page: Page, idx: number): Promise<void> {
    const band = await bandBox(page, idx, false);
    const caret = await box(page, '.caret');
    expect(caret, 'a caret overlay is shown').not.toBeNull();
    expect(caret!.top).toBeGreaterThanOrEqual(band.top - 2.5);
    expect(caret!.bottom).toBeLessThanOrEqual(band.bottom + 2.5);
}

/** Double-click section 2's header (page 2's top margin). */
async function enterSecondHeader(page: Page): Promise<void> {
    await expect(page.locator('.editor-page[data-page-index="1"]')).toHaveCount(1);
    const p1 = await pageCard(page, 1);
    const v = (await box(page, '.editor-viewport'))!;
    const scroll = await viewportScroll(page);
    await scrollViewportTo(page, scroll.scrollTop + p1.top - v.top - 200);
    const card1 = await pageCard(page, 1);
    await page.mouse.dblclick((card1.left + card1.right) / 2, card1.top + 30);
    await expectCaretInHeaderBand(page, 1);
}

test('Ctrl+Z / Ctrl+Y in section 2\'s header keep editing section 2\'s header (#715)', async ({
    page,
}) => {
    await boot(page);
    const { first, second } = await twoSectionsWithOwnHeaders(page);
    await expect(header(page, first)).toHaveText('Head one');
    await expect(header(page, second)).toHaveText('Head two');

    /* A body edit BEFORE the header is entered: click on section 1's first
       line, End, Delete — "beta" merges into "alpha" (one block fewer in
       front of section 2). */
    await scrollViewportTo(page, 0);
    const card0 = await pageCard(page, 0);
    await page.mouse.click(card0.left + 96 + 10, card0.top + 96 + 8);
    await page.keyboard.press('End');
    await page.keyboard.press('Delete');
    await settle(page);
    await expect(page.locator('.a11y-mirror > p').first()).toHaveText('alphabeta');

    await enterSecondHeader(page);
    await page.keyboard.type('X');
    await settle(page);
    await expect(header(page, second)).toHaveText('XHead two');

    /* The typing goes, and the caret stays in the header. */
    await page.keyboard.press('Control+z');
    await settle(page);
    await expect(header(page, second)).toHaveText('Head two');
    await expectCaretInHeaderBand(page, 1);

    /* The body merge made before the entry: the header is left for the line
       it was made in, and that is in view. */
    await page.keyboard.press('Control+z');
    await settle(page);
    const line = page.locator('.a11y-mirror > p').first();
    await expect(line).toHaveText('alpha');
    await expect(page.locator('.story-band')).toHaveCount(0);
    await expect(page.locator('.editor-page[data-page-index="0"] .caret')).toBeInViewport();
    await page.keyboard.type('!');
    await settle(page);
    await expect(line).toHaveText('alpha!');
    await expect(header(page, second)).toHaveText('Head two');
    await page.keyboard.press('Control+z');
    await settle(page);

    /* Section 2's header again, a block further down now. */
    await enterSecondHeader(page);
    await page.keyboard.type('Y');
    await settle(page);
    await expect(header(page, second)).toHaveText('YHead two');
    await expect(header(page, first), 'section 1\'s header is untouched').toHaveText('Head one');

    /* Ctrl+Z, Ctrl+Y, type again: still section 2's header. */
    await page.keyboard.press('Control+z');
    await settle(page);
    await expect(header(page, second)).toHaveText('Head two');
    await page.keyboard.press('Control+y');
    await settle(page);
    await expect(header(page, second)).toHaveText('YHead two');
    await page.keyboard.type('Z');
    await settle(page);
    await expect(header(page, second)).toHaveText('YZHead two');
    await expect(header(page, first), 'section 1\'s header is untouched').toHaveText('Head one');
    await expectCaretInHeaderBand(page, 1);
});
