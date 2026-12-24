/* Issue #1175 — where the pointer is over a table, or beside one: at a line
 * that can be dragged, or where a row, a column or all of it is picked.
 *
 * Pure: the engine says once per page and layout where the lines are
 * (`table-frames.ts`), every move of the pointer is answered here. All places
 * are device px from the page's upper left corner; `ratio` is device px per
 * CSS px. */
import type { TableAxis, TableFrame, TableFrameCell, TableFrameRow, TableLine } from '@nge/core';
import type { Point } from '../engine/types';

/** How near (CSS px) counts as on a line between columns, and on one under a
 *  row: text is closer to that, and a drag down from it marks cells. Word asks
 *  for one pixel. */
const COLUMN_REACH_PX = 3;
const ROW_REACH_PX = 2;
/** The least a column is dragged to (`MIN_SHARED_COLUMN_TWIPS`), in points. */
const LEAST_COLUMN_PT = 10.8;
/** Beside a table (CSS px): the strip above it picks columns, the one in front
 *  of it rows, the square at their corner all of it. In a cell there is only
 *  the cell's margin. */
const COLUMN_STRIP_PX = 5;
const ROW_STRIP_PX = 16;
const INNER_STRIP_PX = 6;
const HANDLE_PX = 16;
/** How thick the bar over what a press would pick is, and its gap. */
const BAR_PX = 4;
const BAR_GAP_PX = 1;

type Frames = readonly TableFrame[];

export interface Box {
    left: number;
    top: number;
    width: number;
    height: number;
}

/** A line of a table that can be dragged. */
export interface LineHit {
    frame: TableFrame;
    line: TableLine;
    /** Its place: x of a line between columns, y of the one under a row. */
    at: number;
}

const near = (a: number, b: number, reach: number): boolean => Math.abs(a - b) <= reach;

const holds = (box: Box, { x, y }: Point): boolean =>
    x >= box.left && x < box.left + box.width && y >= box.top && y < box.top + box.height;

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

/** The line under a row at `(x, y)`: not inside merged cells, and not where a
 *  page cuts the row, which ends with its last part. */
function rowLine(frame: TableFrame, { x, y }: Point, reach: number): LineHit | undefined {
    const row = frame.rows.find(
        (r) =>
            !r.cut &&
            near(y, r.bottom, reach) &&
            r.cells.some((c) => !c.joined && x >= c.left && x <= c.right),
    );
    return row && { frame, line: { kind: 'UNDER_ROW', row: row.row }, at: row.bottom };
}

/** The first of the tables that has an answer, one in a cell before its host. */
function innermost<T>(frames: Frames, ask: (frame: TableFrame) => T | undefined): T | undefined {
    for (let i = frames.length - 1; i >= 0; i -= 1) {
        const answer = ask(frames[i]!);
        if (answer !== undefined) return answer;
    }
    return undefined;
}

/** The line at `at`. */
export function tableLineAt(frames: Frames, at: Point, ratio: number): LineHit | undefined {
    return innermost(
        frames,
        (f) => columnLine(f, at, COLUMN_REACH_PX * ratio) ?? rowLine(f, at, ROW_REACH_PX * ratio),
    );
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
        const own = (r: TableFrameRow): boolean => r.row === line.row && r.bottom === at;
        const top = frame.rows.find(own)?.top ?? at;
        return [Math.min(top + scale, at), Infinity];
    }
    const least = LEAST_COLUMN_PT * scale;
    const own = line.col + 1;
    let [back, on] = [-Infinity, Infinity];
    for (const [n, x] of columnLines(frame)) {
        /* How far the line can go towards that one, counted along the row. */
        const room = Math.max(Math.abs(x - at) - least * Math.abs(n - own), 0);
        if (n < own) back = Math.max(back, -room);
        if (n > own) on = Math.min(on, room);
    }
    return frame.rtl ? [at - on, at - back] : [at + back, at + on];
}

/** The drag of a line from `hit.at` to `to`, as the engine counts it: twips in
 *  reading direction, or down. */
export function dragTwips(hit: LineHit, to: number, scale: number): number {
    const way = hit.line.kind === 'BEHIND_COLUMN' && hit.frame.rtl ? -1 : 1;
    return Math.round(((to - hit.at) * way * 20) / scale);
}

/** Rows or columns of a table, the first and the last of them. */
export interface Pick {
    frame: TableFrame;
    axis: TableAxis;
    from: number;
    to: number;
}

/** All rows: the engine stops at the last. */
const EVERY_ROW = 0xffff_ffff;

const inCell = (frame: TableFrame): boolean => frame.table_path.steps.length > 1;

/** The square at the corner a table starts in, outside of it. */
export function handleBox(frame: TableFrame, ratio: number): Box {
    const size = HANDLE_PX * ratio;
    const top = (frame.rows[0]?.top ?? 0) - size;
    return { left: frame.rtl ? frame.right : frame.left - size, top, width: size, height: size };
}

/** How far `x` is in front of the table, where its rows are picked. */
const inFront = (frame: TableFrame, x: number): number =>
    frame.rtl ? x - frame.right : frame.left - x;

function pickIn(frame: TableFrame, at: Point, ratio: number): Pick | undefined {
    const first = frame.rows[0];
    if (!first) return undefined;
    if (holds(handleBox(frame, ratio), at)) {
        return { frame, axis: 'Rows', from: 0, to: EVERY_ROW };
    }
    const above = first.top - at.y;
    if (above > 0 && above <= COLUMN_STRIP_PX * ratio) {
        const cell = first.cells.find((c) => at.x >= c.left && at.x < c.right);
        return cell && { frame, axis: 'Columns', from: cell.from, to: cell.to };
    }
    const front = inFront(frame, at.x);
    if (front <= 0 || front > (inCell(frame) ? INNER_STRIP_PX : ROW_STRIP_PX) * ratio) {
        return undefined;
    }
    /* The copy of a heading row is no row to select. */
    const row = frame.rows.find((r) => !r.repeated && at.y >= r.top && at.y < r.bottom);
    return row && { frame, axis: 'Rows', from: row.row, to: row.row };
}

/** What a press beside a table picks at `at`. */
export function tablePickAt(frames: Frames, at: Point, ratio: number): Pick | undefined {
    return innermost(frames, (f) => pickIn(f, at, ratio));
}

/** The table whose handle shows while the pointer is at `at`: the one it is
 *  over, or right beside. */
export function tableNear(frames: Frames, at: Point, ratio: number): TableFrame | undefined {
    const room = HANDLE_PX * ratio;
    return innermost(frames, (f) => {
        const [top, bottom] = [f.rows[0]?.top ?? 0, f.rows.at(-1)?.bottom ?? 0];
        const box = {
            left: f.left - (f.rtl ? 0 : room),
            top: top - room,
            width: f.right - f.left + room,
            height: bottom - top + room,
        };
        return holds(box, at) ? f : undefined;
    });
}

const sameTable = (a: TableFrame, b: TableFrame): boolean =>
    JSON.stringify(a.table_path) === JSON.stringify(b.table_path);

/** `pick`, drawn on to the pointer at `at` on the page with the tables
 *  `frames`, the end the pointer is at last; nothing where the table has no
 *  part there. */
export function pickOnTo(pick: Pick, frames: Frames, at: Point): Pick | undefined {
    const frame = frames.find((f) => sameTable(f, pick.frame));
    if (!frame || pick.to === EVERY_ROW) return undefined;
    let line: [number, number] | undefined;
    if (pick.axis === 'Rows') {
        /* A heading shown again is behind the pointer's way, not on it. */
        const rows = frame.rows.filter((r) => !r.repeated);
        const row = rows.find((r) => at.y < r.bottom) ?? rows.at(-1);
        line = row && [row.row, row.row];
    } else {
        const away = (c: TableFrameCell): number => Math.max(c.left - at.x, at.x - c.right, 0);
        const cells = [...(frame.rows[0]?.cells ?? [])].sort((a, b) => away(a) - away(b));
        line = cells[0] && [cells[0].from, cells[0].to];
    }
    if (!line) return undefined;
    const [first, last] = [Math.min(pick.from, pick.to), Math.max(pick.from, pick.to)];
    if (line[0] < first) return { ...pick, from: last, to: line[0] };
    return { ...pick, from: first, to: Math.max(line[1], last) };
}

/** The bar beside the rows or columns of `pick`, as far as its page has them. */
export function pickBar({ frame, axis, from, to }: Pick, ratio: number): Box | undefined {
    const [first, last] = [Math.min(from, to), Math.max(from, to)];
    const [thick, gap] = [BAR_PX * ratio, BAR_GAP_PX * ratio];
    if (axis === 'Rows') {
        const rows = frame.rows.filter((r) => r.row >= first && r.row <= last);
        if (rows.length === 0) return undefined;
        const [top, bottom] = [rows[0]!.top, rows.at(-1)!.bottom];
        const left = frame.rtl ? frame.right + gap : frame.left - gap - thick;
        return { left, top, width: thick, height: bottom - top };
    }
    const row = frame.rows[0];
    const cells = row?.cells.filter((c) => c.to >= first && c.from <= last) ?? [];
    if (!row || cells.length === 0) return undefined;
    const left = Math.min(...cells.map((c) => c.left));
    const right = Math.max(...cells.map((c) => c.right));
    return { left, top: row.top - gap - thick, width: right - left, height: thick };
}
