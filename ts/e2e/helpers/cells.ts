/* Helpers of the specs that select cells with the mouse and use the Table
 * tab (#1064 and what followed it). */
import type { Locator, Page } from '@playwright/test';
import { openTab, settle } from './editor';
import { documentXml, storedDocx } from './docx';
import { block, caretRectsAt, drag, inCell, openDocx, p, tbl, type Step } from './tables';

export const INPUT = 'textarea[data-nge-hidden-input]';

/** `before`, a table whose cells read `cells`, `after`. */
export function tableDocx(cells: string[][], more = ''): Uint8Array {
    const grid = cells[0]!.map(() => 1800);
    return storedDocx(
        documentXml(`${p('before')}${tbl(grid, cells.map((r) => r.map((c) => p(c))))}${p('after')}${more}`),
    );
}

/** `rows` x `cols` cells, (r, c) reading `r{r}c{c}`. */
export const labels = (rows: number, cols: number): string[][] =>
    Array.from({ length: rows }, (_, r) => Array.from({ length: cols }, (_, c) => `r${r}c${c}`));

export async function openTable(page: Page, cells: string[][], more = ''): Promise<void> {
    await openDocx(page, 'cells.docx', tableDocx(cells, more));
    await settle(page);
}

/** Drag from cell to cell of the table at `table` (grid = cell indices). */
export async function dragCells(
    page: Page,
    from: [number, number],
    to: [number, number],
    table: Step[] = block(1),
): Promise<void> {
    const at = (c: [number, number]) => ({ steps: inCell(table, c[0], c[1]), offset: 1 });
    const [a, b] = await caretRectsAt(page, [at(from), at(to)]);
    const middle = (r: { x: number; y: number; h: number }) => ({ x: r.x, y: r.y + r.h / 2 });
    await drag(page, middle(a!), middle(b!));
}

/** The caret into a cell, by a click behind its first letter. */
export async function clickCell(
    page: Page,
    [row, col]: [number, number],
    table: Step[] = block(1),
): Promise<void> {
    await dragCells(page, [row, col], [row, col], table);
}

/** An entry of one of the Table tab's menus. */
export async function tableMenu(
    page: Page,
    menu: 'Table layout' | 'Delete',
    name: string,
): Promise<Locator> {
    await openTab(page, 'Table');
    await page.getByRole('button', { name: menu, exact: true }).click();
    return page.getByRole('menuitem', { name, exact: true });
}

/** Delete row, column or table, on the Table tab. */
export async function deleteOnTab(page: Page, what: 'row' | 'column' | 'table'): Promise<void> {
    await (await tableMenu(page, 'Delete', `Delete ${what}`)).click();
    await settle(page);
}

/** Every row's cell texts of the first table, as the screen reader's mirror
 *  has them (paragraphs with `|`, a nested table as `[...]`); empty when
 *  there is no table. */
export async function mirrorRows(page: Page): Promise<string[][]> {
    await settle(page);
    return page.evaluate(() => {
        const table = document.querySelector('.a11y-mirror > table');
        if (!table) return [];
        const read = (cell: Element): string =>
            [...cell.children]
                .flatMap((el) => {
                    if (el.tagName === 'TABLE') return ['[...]'];
                    if (el.tagName === 'P') return [el.textContent ?? ''];
                    /* What somebody said about the text is not the text. */
                    if (el.getAttribute('role') === 'comment') return [];
                    return [...el.querySelectorAll('p')].map((q) => q.textContent ?? '');
                })
                .join('|');
        return [...table.querySelectorAll(':scope > tbody > tr')].map((tr) =>
            [...tr.querySelectorAll(':scope > td, :scope > th')].map(read),
        );
    });
}

export async function press(page: Page, key: string): Promise<void> {
    await page.locator(INPUT).focus();
    await page.keyboard.press(key);
    await settle(page);
}
