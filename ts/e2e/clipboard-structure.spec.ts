import { test, expect, type Page } from '@playwright/test';
import { boot, settle } from './helpers/editor';

/* Issues #714 / #716 — a copy → paste inside the editor keeps what the
 * copied paragraphs and tables ARE, through the REAL UI: Ctrl+A, Ctrl+C on
 * the hidden textarea (the shell's copy handler → GET_SELECTION_AS_CLIPBOARD
 * → the system clipboard), a new paragraph at the end (Ctrl+End, Enter),
 * Ctrl+V (the paste handler → PASTE_HTML).
 *
 * The clipboard HTML used to write every paragraph as a bare `<p>` and a
 * table without `rowspan` / `colspan`; the paste read neither back:
 *  - the explicitly RTL list paragraph — whose first strong letter is
 *    Latin — pasted with no direction, so first-strong made it LTR, and
 *    out of its list;
 *  - the merged table pasted with no merges: the vertically merged cell
 *    spanned one row and the row below it was a cell short (every later
 *    cell shifted a column), the horizontal merge was one narrow cell.
 *
 * Evidence is the accessibility mirror (the DOM the screen reader reads:
 * `<p dir>` per paragraph, `<td aria-rowspan aria-colspan>`), valid under
 * headless Chrome, plus the paragraph state the engine reports for the
 * pasted paragraph. `__dispatch` only builds the document (setup) and reads
 * the pasted paragraph's state back. */

test.use({ viewport: { width: 1280, height: 1400 } });

const MIXED = 'Hello مرحبا';

type Step = { kind: 'BLOCK'; idx: number } | { kind: 'CELL'; row: number; col: number };
const at = (steps: Step[], offset: number) => ({ path: { steps }, offset });
const top = (idx: number, offset = 0) => at([{ kind: 'BLOCK', idx }], offset);

/** Paragraph 0: `MIXED`, explicitly RTL, a bullet item. Block 1: a 3x3
 *  table, column 0 merged over rows 0-1, row 2 merged over columns 1-2.
 *  Block 2: `after`. */
async function seed(page: Page): Promise<void> {
    await page.evaluate(
        async ({ mixed }) => {
            const d = async (c: any): Promise<any> => {
                const e = await (window as any).__dispatch(c);
                if (e.type === 'ERROR') throw new Error(`${c.type}: ${e.message}`);
                return e;
            };
            const topPos = (idx: number, offset = 0) => ({
                path: { steps: [{ kind: 'BLOCK', idx }] },
                offset,
            });
            await d({ type: 'SELECT_ALL' });
            await d({ type: 'INSERT_TEXT', at: undefined, text: mixed });
            await d({ type: 'SPLIT_PARAGRAPH', at: undefined });
            await d({ type: 'INSERT_TEXT', at: undefined, text: 'after' });
            const first = { start: topPos(0), end: topPos(0, 1) };
            await d({ type: 'SET_PARAGRAPH_DIRECTION', range: first, direction: 'Rtl' });
            await d({ type: 'TOGGLE_LIST', range: first, kind: 'Bullet' });
            await d({
                type: 'INSERT_TABLE',
                at: { steps: [{ kind: 'BLOCK', idx: 1 }] },
                rows: 3,
                cols: 3,
            });
            for (let r = 0; r < 3; r++) {
                for (let c = 0; c < 3; c++) {
                    const p = {
                        path: {
                            steps: [
                                { kind: 'BLOCK', idx: 1 },
                                { kind: 'CELL', row: r, col: c },
                                { kind: 'BLOCK', idx: 0 },
                            ],
                        },
                        offset: 0,
                    };
                    await d({ type: 'SET_SELECTION', range: { start: p, end: p }, caret: p });
                    await d({ type: 'INSERT_TEXT', at: undefined, text: `r${r}c${c}` });
                }
            }
            const table = { steps: [{ kind: 'BLOCK', idx: 1 }] };
            await d({
                type: 'MERGE_CELLS',
                table_path: table,
                from_row: 0,
                from_col: 0,
                to_row: 1,
                to_col: 0,
            });
            await d({
                type: 'MERGE_CELLS',
                table_path: table,
                from_row: 2,
                from_col: 1,
                to_row: 2,
                to_col: 2,
            });
            /* Park the caret in the first paragraph. */
            await d({ type: 'SET_SELECTION', range: { start: topPos(0), end: topPos(0) }, caret: topPos(0) });
        },
        { mixed: MIXED },
    );
    await settle(page);
}

/** The mirror's top-level nodes: a paragraph's `dir` + text, a list item's
 *  (issue #758) `dir`, marker and text, a table's cells as `rowspan x
 *  colspan text`. */
async function mirror(page: Page): Promise<string[]> {
    return page.evaluate(() => {
        const root = document.querySelector('.a11y-mirror')!;
        const nodes = root.querySelectorAll(
            ':scope > :not([role="list"]), :scope > [role="list"] > [role="listitem"]',
        );
        return Array.from(nodes).map((el) => {
            if (el.tagName === 'TABLE') {
                const rows = Array.from(el.querySelectorAll(':scope > tbody > tr'));
                return (
                    'table ' +
                    rows
                        .map((tr) =>
                            Array.from(tr.children)
                                .map(
                                    (td) =>
                                        `${td.getAttribute('aria-rowspan') ?? 1}x${td.getAttribute('aria-colspan') ?? 1} ${td.textContent}`,
                                )
                                .join(' | '),
                        )
                        .join(' / ')
                );
            }
            return `${el.tagName.toLowerCase()} ${el.getAttribute('dir')} ${el.textContent}`;
        });
    });
}

/** The engine's paragraph state at `pos` (a read-back after the paste). */
async function paragraphState(page: Page, pos: unknown): Promise<{ dir: unknown; ilvl: unknown }> {
    return page.evaluate(async (p) => {
        const e = await (window as any).__dispatch({
            type: 'SET_SELECTION',
            range: { start: p, end: p },
            caret: p,
        });
        return { dir: e.paragraph_direction, ilvl: e.list_ilvl };
    }, pos);
}

test('an RTL list paragraph and a merged table keep their structure through copy and paste (#714, #716)', async ({
    page,
    context,
}) => {
    test.setTimeout(90_000);
    await context.grantPermissions(['clipboard-read', 'clipboard-write']);
    await boot(page);
    await seed(page);

    const before = await mirror(page);
    expect(before).toHaveLength(3);
    expect(before[0]).toBe(`li rtl \u2022 ${MIXED}`);
    expect(before[2]).toBe('p ltr after');
    /* The source table's merges: a 2-row cell in row 0, a 2-column cell in
       row 2, so row 1 mirrors two cells. */
    const TABLE = before[1]!;
    expect(TABLE).toMatch(/^table 2x1 r0c0.* \/ 1x1 r1c1 \| 1x1 r1c2 \/ 1x1 r2c0 \| 1x2 r2c1/);

    /* Copy everything with the real keyboard. */
    const input = page.locator('textarea[data-nge-hidden-input]');
    await input.focus();
    await page.keyboard.press('Control+a');
    await page.keyboard.press('Control+c');
    await expect
        .poll(
            () =>
                page.evaluate(async () => {
                    for (const item of await navigator.clipboard.read()) {
                        if (item.types.includes('text/html')) {
                            return (await item.getType('text/html')).text();
                        }
                    }
                    return '';
                }),
            { timeout: 10_000 },
        )
        .toContain('rowspan="2"');

    /* A new, empty paragraph at the end, then paste. */
    await page.keyboard.press('Control+End');
    await page.keyboard.press('Enter');
    await page.keyboard.press('Control+v');

    /* The paste lands asynchronously (the shell re-reads the clipboard,
       #675): wait on the mirror, which no read-back can disturb. */
    await expect.poll(() => mirror(page), { timeout: 10_000 }).toEqual([
        `li rtl \u2022 ${MIXED}`,
        TABLE,
        'p ltr after',
        `li rtl \u2022 ${MIXED}`,
        TABLE,
        'p ltr after',
    ]);

    /* The pasted paragraph is still an RTL bullet item, like the source. */
    const source = await paragraphState(page, top(0));
    const pasted = await paragraphState(page, top(3));
    expect(source).toEqual({ dir: 'Rtl', ilvl: 0 });
    expect(pasted).toEqual(source);
});
