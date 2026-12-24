/* Issue #1175 — where the pointer is over a table: near one of its lines.
 *
 * Pure: the engine says once per page and layout where the lines are
 * (`table-frames.ts`), every move of the pointer is answered here. All places
 * are device px from the page's upper left corner; `ratio` is device px per
 * CSS px. */
import type { TableFrame, TableFrameRow, TableLine } from '@nge/core';
import type { Point } from '../engine/types';

/** How near (CSS px) counts as on the line. Word asks for one pixel. */
const REACH_PX = 3;
/** The least a column is dragged to (`MIN_SHARED_COLUMN_TWIPS`), in points. */
const LEAST_COLUMN_PT = 10.8;

/** A line of a table that can be dragged. */
export interface LineHit {
    frame: TableFrame;
    line: TableLine;
    /** Its place: x of a line between columns, y of the one under a row. */
    at: number;
}

const near = (a: number, b: number, reach: number): boolean => Math.abs(a - b) <= reach;

/** The two sides of a cell in reading direction. */
const sides = (frame: TableFrame, cell: { left: number; right: number }): [number, number] =>
    frame.rtl ? [cell.right, cell.left] : [cell.left, cell.right];

/** The line behind a column at `(x, y)`: where the row under the pointer has
 *  one. Two cells of a row meet in one; a row that skips its first columns
 *  begins at one. */
function columnLine(frame: TableFrame, { x, y }: Point, reach: number): LineHit | undefined {
    const row = frame.rows.find((r) => y >= r.top && y <= r.bottom);
    let best: LineHit | undefined;
    const offer = (col: number, at: number): void => {
        if (col < 0 || !near(x, at, best ? Math.abs(x - best.at) : reach)) return;
        best = { frame, line: { kind: 'BEHIND_COLUMN', col }, at };
    };
    row?.cells.forEach((cell, i) => {
        const [start, end] = sides(frame, cell);
        if (i === 0) offer(cell.from - 1, start);
        offer(cell.to, end);
    });
    return best;
}

/** The line under a row at `(x, y)`: not inside merged cells, and not where
 *  the page ends and the row goes on. */
function rowLine(frame: TableFrame, { x, y }: Point, reach: number): LineHit | undefined {
    const row = frame.rows.find(
        (r) =>
            !r.continues &&
            near(y, r.bottom, reach) &&
            r.cells.some((c) => !c.joined && x >= c.left && x <= c.right),
    );
    return row && { frame, line: { kind: 'UNDER_ROW', row: row.row }, at: row.bottom };
}

/** The line at `at`, of a table in a cell before that of its host. */
export function tableLineAt(
    frames: readonly TableFrame[],
    at: Point,
    ratio: number,
): LineHit | undefined {
    const reach = REACH_PX * ratio;
    for (const frame of [...frames].reverse()) {
        const hit = columnLine(frame, at, reach) ?? rowLine(frame, at, reach);
        if (hit) return hit;
    }
    return undefined;
}

/** The lines between the columns as far as this page shows them, by the number
 *  of columns in front of each. */
function columnLines(frame: TableFrame): Map<number, number> {
    const lines = new Map<number, number>();
    for (const row of frame.rows) {
        for (const cell of row.cells) {
            const [start, end] = sides(frame, cell);
            lines.set(cell.from, start);
            lines.set(cell.to + 1, end);
        }
    }
    return lines;
}

/** Where a drag may take the line: no column beside it goes away, a row keeps
 *  something of its height. `scale`: device px per point. What the text needs
 *  the engine knows alone. */
export function lineRange(hit: LineHit, scale: number): [number, number] {
    const { frame, line, at } = hit;
    if (line.kind === 'UNDER_ROW') {
        const top = Math.max(...frame.rows.filter((r) => isRow(r, line.row, at)).map((r) => r.top));
        return [Math.min(top + scale, at), Infinity];
    }
    const least = LEAST_COLUMN_PT * scale;
    const own = line.col + 1;
    const way = frame.rtl ? -1 : 1;
    let [back, on] = [-Infinity, Infinity];
    for (const [n, x] of columnLines(frame)) {
        /* How far the line can go towards that one, counted along the row. */
        const room = Math.max(Math.abs(x - at) - least * Math.abs(n - own), 0);
        if (n < own) back = Math.max(back, -room);
        if (n > own) on = Math.min(on, room);
    }
    return way > 0 ? [at + back, at + on] : [at - on, at - back];
}

const isRow = (r: TableFrameRow, row: number, bottom: number): boolean =>
    r.row === row && r.bottom === bottom;

/** The drag of a line from `hit.at` to `to`, as the engine counts it: twips in
 *  reading direction, or down. */
export function dragTwips(hit: LineHit, to: number, scale: number): number {
    const way = hit.line.kind === 'BEHIND_COLUMN' && hit.frame.rtl ? -1 : 1;
    return Math.round(((to - hit.at) * way * 20) / scale);
}
