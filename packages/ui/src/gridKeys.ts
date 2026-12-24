/**
 * gridKeys — the arrows in a grid of items that stands inside a menu
 * (`createMenu`): by row and column, and past its first and last row on to the
 * item in front of it or behind it.
 */
import { gridStep } from './pagePalette';

/** The cell an arrow goes to from cell `at` of `count` in rows of `columns`:
 *  `'before'` / `'behind'` out of the grid, `undefined` for a key that is no
 *  move. Down above a shorter last row goes to the end of that row. */
export function gridMove(
    key: string,
    at: number,
    count: number,
    columns: number,
    rtl: boolean,
): number | 'before' | 'behind' | undefined {
    const to = gridStep(key, at, count, columns, rtl);
    if (to !== undefined) return to;
    const row = (cell: number) => Math.floor(cell / columns);
    if (key === 'ArrowDown') return row(at) < row(count - 1) ? count - 1 : 'behind';
    return key === 'ArrowUp' ? 'before' : undefined;
}

/** The key handler of a grid whose cells are the buttons in it. */
export const gridKeys =
    (columns: () => number) =>
    (e: KeyboardEvent & { currentTarget: HTMLElement }): void => {
        const grid = e.currentTarget;
        const cells = Array.from(grid.querySelectorAll<HTMLElement>('button'));
        const at = cells.indexOf(e.target as HTMLElement);
        if (at < 0 || e.ctrlKey || e.altKey || e.metaKey) return;
        const rtl = getComputedStyle(grid).direction === 'rtl';
        const move = gridMove(e.key, at, cells.length, columns(), rtl);
        if (move === undefined) return;
        let to: HTMLElement | undefined;
        if (typeof move === 'number') {
            to = cells[move];
        } else {
            const all = grid
                .closest('[role="menu"]')
                ?.querySelectorAll<HTMLElement>('[role^="menuitem"]:not(:disabled)');
            const items = Array.from(all ?? []);
            const edge = items.indexOf(cells[move === 'before' ? 0 : cells.length - 1]!);
            const step = move === 'before' ? items.length - 1 : 1;
            to = items[(edge + step) % items.length];
        }
        e.preventDefault();
        e.stopPropagation();
        to?.focus();
    };
