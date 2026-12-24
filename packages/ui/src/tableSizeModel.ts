/**
 * tableSizeModel — the sizes Insert > Table offers (issue #1049): a grid of
 * squares like Word's and, for a larger table, two numbers. No DOM.
 */

export interface TableSize {
    readonly cols: number;
    readonly rows: number;
}

/** The squares there are. */
export const GRID: TableSize = { cols: 10, rows: 8 };

/** What a table can have (`engine::MAX_TABLE_COLS`, `MAX_TABLE_ROWS`,
 *  `MAX_TABLE_CELLS`). */
export const LIMITS = { cols: 63, rows: 32_767, cells: 65_535 } as const;

/** Columns first, as Word says it. */
export const sizeName = ({ cols, rows }: TableSize): string => `${cols} × ${rows} table`;

/** Where an arrow key goes from the square `from`: another square, or
 *  `leave` past the first or last row. Any other key: `undefined`. */
export function moveInGrid(
    from: TableSize,
    key: string,
    rtl: boolean,
): TableSize | 'leave' | undefined {
    const { cols, rows } = from;
    const column = (to: number) => ({ rows, cols: Math.min(Math.max(to, 1), GRID.cols) });
    switch (key) {
        case 'ArrowRight':
            return column(cols + (rtl ? -1 : 1));
        case 'ArrowLeft':
            return column(cols - (rtl ? -1 : 1));
        case 'ArrowDown':
            return rows < GRID.rows ? { cols, rows: rows + 1 } : 'leave';
        case 'ArrowUp':
            return rows > 1 ? { cols, rows: rows - 1 } : 'leave';
        default:
            return undefined;
    }
}

/** The two numbers as typed, or what is wrong with them. */
export function typedSize(cols: string, rows: string): TableSize | { readonly refusal: string } {
    const number = (typed: string, max: number) => {
        const n = /^\d+$/.test(typed.trim()) ? Number(typed) : 0;
        return n >= 1 && n <= max ? n : undefined;
    };
    const [c, r] = [number(cols, LIMITS.cols), number(rows, LIMITS.rows)];
    if (c === undefined) return { refusal: `Enter a number of columns from 1 to ${LIMITS.cols}.` };
    if (r === undefined) return { refusal: `Enter a number of rows from 1 to ${LIMITS.rows}.` };
    if (c * r > LIMITS.cells) {
        const most = Math.floor(LIMITS.cells / c);
        return { refusal: `A table with ${c} columns can have up to ${most} rows.` };
    }
    return { cols: c, rows: r };
}
