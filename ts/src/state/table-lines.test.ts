/* Issue #1175 — which line of a table the pointer is at and how far it goes,
 * and what is picked beside the table. */
import { describe, expect, it } from 'vitest';
import type { TableFrame, TableFrameCell, TableFrameRow } from '@nge/core';
import {
    dragTwips,
    handleBox,
    lineRange,
    pickBar,
    pickOnTo,
    tableLineAt,
    tableNear,
    tablePickAt,
} from './table-lines';

const cell = (from: number, left: number, right: number, more = {}): TableFrameCell => ({
    from,
    to: from,
    left,
    right,
    joined: false,
    ...more,
});
const row = (n: number, cells: TableFrameCell[], more = {}): TableFrameRow => ({
    row: n,
    top: 100 + n * 20,
    bottom: 120 + n * 20,
    repeated: false,
    cut: false,
    cells,
    ...more,
});
const frame = (rows: TableFrameRow[], more = {}): TableFrame => ({
    table_path: { steps: [{ kind: 'BLOCK', idx: 0 }] },
    rtl: false,
    left: 50,
    right: 350,
    rows,
    ...more,
});
/** Three columns of 100 px each, from x = 50 on, and three rows of 20 px. */
const three = () => [cell(0, 50, 150), cell(1, 150, 250), cell(2, 250, 350)];
const plain = frame([row(0, three()), row(1, three()), row(2, three())]);
const turned = frame(
    [row(0, [cell(0, 250, 350), cell(1, 150, 250), cell(2, 50, 150)])],
    { rtl: true },
);

const lineAt = (f: TableFrame, x: number, y: number, ratio = 1) =>
    tableLineAt([f], { x, y }, ratio)?.line;
const behind = (col: number) => ({ kind: 'BEHIND_COLUMN', col });
const under = (n: number) => ({ kind: 'UNDER_ROW', row: n });

describe('the line under the pointer', () => {
    it('is one between two columns, the end of the table, or one under a row', () => {
        expect(lineAt(plain, 152, 110)).toEqual(behind(0));
        expect(lineAt(plain, 247, 110)).toEqual(behind(1));
        expect(lineAt(plain, 352, 110)).toEqual(behind(2));
        expect(lineAt(plain, 100, 121)).toEqual(under(0));
        expect(lineAt(plain, 100, 158)).toEqual(under(2));
        expect(lineAt(plain, 100, 110)).toBeUndefined();
        expect(lineAt(plain, 154, 110)).toBeUndefined();
        /* Neither the first line of the table nor the one above it. */
        expect(lineAt(plain, 50, 110)).toBeUndefined();
        expect(lineAt(plain, 100, 100)).toBeUndefined();
        expect(lineAt(plain, 152, 300)).toBeUndefined();
    });

    it('is as easy to hit on every screen', () => {
        expect(lineAt(plain, 155, 110, 2)).toEqual(behind(0));
        expect(lineAt(plain, 155, 110, 1)).toBeUndefined();
    });

    it('counts from the right in a right-to-left table', () => {
        expect(lineAt(turned, 250, 110)).toEqual(behind(0));
        expect(lineAt(turned, 50, 110)).toEqual(behind(2));
        expect(lineAt(turned, 350, 110)).toBeUndefined();
    });

    it('is not inside merged cells, nor where the page cuts a row', () => {
        const wide = frame([
            row(0, [cell(0, 50, 250, { to: 1 }), cell(2, 250, 350)]),
            row(1, [cell(0, 50, 150, { joined: true }), cell(1, 150, 250), cell(2, 250, 350)]),
            row(2, three(), { cut: true }),
        ]);
        expect(lineAt(wide, 150, 110)).toBeUndefined();
        expect(lineAt(wide, 250, 110)).toEqual(behind(1));
        expect(lineAt(wide, 100, 140)).toBeUndefined();
        expect(lineAt(wide, 200, 140)).toEqual(under(1));
        expect(lineAt(wide, 200, 160)).toBeUndefined();
    });

    it('is the start of a row that skips its first columns', () => {
        const skips = frame([row(0, [cell(1, 150, 250), cell(2, 250, 350)])]);
        expect(lineAt(skips, 150, 110)).toEqual(behind(0));
    });

    it('is the one of the table in the cell first', () => {
        const inner = frame([row(0, [cell(0, 160, 200), cell(1, 200, 249)])], {
            table_path: { steps: [] },
        });
        const hit = tableLineAt([plain, inner], { x: 250, y: 110 }, 1);
        expect(hit?.frame).toBe(inner);
        expect(tableLineAt([plain, inner], { x: 150, y: 110 }, 1)?.frame).toBe(plain);
    });
});

describe('a drag', () => {
    const hit = (f: TableFrame, x: number, y: number) => tableLineAt([f], { x, y }, 1)!;

    it('leaves the columns beside the line their least width', () => {
        const [least, most] = lineRange(hit(plain, 150, 110), 1);
        expect([least, most]).toEqual([60.8, 239.2]);
        const [end, wide] = lineRange(hit(plain, 350, 110), 1);
        expect([end, wide]).toEqual([260.8, Infinity]);
        const [low, high] = lineRange(hit(turned, 250, 110), 1);
        expect([low, high]).toEqual([160.8, 339.2]);
        expect(lineRange(hit(turned, 50, 110), 1)).toEqual([-Infinity, 139.2]);
    });

    it('does not push back a line that already stands closer', () => {
        const narrow = frame([row(0, [cell(0, 50, 56), cell(1, 56, 350)])]);
        expect(lineRange(hit(narrow, 56, 110), 1)[0]).toBe(56);
    });

    it('keeps a row a little height, and has no other end', () => {
        expect(lineRange(hit(plain, 100, 140), 2)).toEqual([122, Infinity]);
    });

    it('is told in twips, in reading direction', () => {
        expect(dragTwips(hit(plain, 150, 110), 180, 1.5)).toBe(400);
        expect(dragTwips(hit(turned, 250, 110), 280, 1.5)).toBe(-400);
        expect(dragTwips(hit(plain, 100, 120), 135, 1.5)).toBe(200);
    });
});

describe('beside a table', () => {
    const at = (f: TableFrame | TableFrame[], x: number, y: number, ratio = 1) => {
        const pick = tablePickAt([f].flat(), { x, y }, ratio);
        return pick && [pick.axis, pick.from, pick.to];
    };
    const all = 0xffff_ffff;

    it('a press picks the column under it, the row beside it, or all', () => {
        expect(at(plain, 100, 97)).toEqual(['Columns', 0, 0]);
        expect(at(plain, 349, 96)).toEqual(['Columns', 2, 2]);
        expect(at(plain, 40, 130)).toEqual(['Rows', 1, 1]);
        expect(at(plain, 42, 92)).toEqual(['Rows', 0, all]);
        /* In the text above, in the table, behind it, below it. */
        for (const [x, y] of [[100, 94], [100, 101], [352, 130], [40, 161], [30, 130]] as const) {
            expect(at(plain, x, y)).toBeUndefined();
        }
        expect(at(plain, 100, 92, 2)).toEqual(['Columns', 0, 0]);
    });

    it('its start is on the right in a right-to-left table', () => {
        expect(at(turned, 360, 110)).toEqual(['Rows', 0, 0]);
        expect(at(turned, 360, 90)).toEqual(['Rows', 0, all]);
        expect(at(turned, 300, 97)).toEqual(['Columns', 0, 0]);
        expect(at(turned, 40, 110)).toBeUndefined();
    });

    it('in a cell there is less room for it', () => {
        const steps = [1, 2, 3].map((idx) => ({ kind: 'BLOCK' as const, idx }));
        const inner = frame([row(0, [cell(0, 160, 200)])], { table_path: { steps }, left: 160 });
        expect(at([plain, inner], 156, 110)).toEqual(['Rows', 0, 0]);
        expect(tablePickAt([plain, inner], { x: 156, y: 110 }, 1)?.frame).toBe(inner);
        expect(at([plain, inner], 150, 110)).toBeUndefined();
        expect(tableNear([plain, inner], { x: 170, y: 110 }, 1)).toBe(inner);
        expect(tableNear([plain, inner], { x: 120, y: 110 }, 1)).toBe(plain);
        expect(tableNear([plain, inner], { x: 120, y: 190 }, 1)).toBeUndefined();
    });

    it('a drag goes on over more, back and forth', () => {
        const on = (from: [number, number], ...to: Array<[number, number]>) => {
            const start = tablePickAt([plain], { x: from[0], y: from[1] }, 1)!;
            return to.map(([x, y]) => {
                const pick = pickOnTo(start, [plain], { x, y });
                return pick && [pick.from, pick.to];
            });
        };
        const columns = on([200, 97], [340, 200], [900, 97], [160, 97], [60, 97], [0, 97]);
        expect(columns).toEqual([[1, 2], [1, 2], [1, 1], [1, 0], [1, 0]]);
        expect(on([40, 130], [40, 150], [40, 900], [40, 105], [40, 0])).toEqual([
            [1, 2],
            [1, 2],
            [1, 0],
            [1, 0],
        ]);
        /* All of it is all of it. */
        expect(on([42, 92], [340, 150])).toEqual([undefined]);
    });

    it('a drag goes on over the next page, past the heading shown again', () => {
        const next = frame([
            row(0, three(), { repeated: true }),
            row(1, three(), { row: 5 }),
            row(2, three(), { row: 6 }),
        ]);
        const start = tablePickAt([plain], { x: 40, y: 150 }, 1)!;
        expect(pickOnTo(start, [next], { x: 40, y: 105 })).toMatchObject({ from: 2, to: 5 });
        expect(pickOnTo(start, [next], { x: 40, y: 150 })).toMatchObject({ from: 2, to: 6 });
        expect(at(next, 40, 105)).toBeUndefined();
        expect(pickOnTo(start, [], { x: 40, y: 150 })).toBeUndefined();
        const other = frame(next.rows, { table_path: { steps: [] } });
        expect(pickOnTo(start, [other], { x: 40, y: 150 })).toBeUndefined();
    });

    it('a bar shows what a press picks, as far as the page has it', () => {
        const bar = (axis: 'Rows' | 'Columns', from: number, to: number, f = plain) =>
            pickBar({ frame: f, axis, from, to }, 1);
        expect(bar('Columns', 1, 1)).toEqual({ left: 150, top: 95, width: 100, height: 4 });
        expect(bar('Columns', 2, 1)).toEqual({ left: 150, top: 95, width: 200, height: 4 });
        expect(bar('Rows', 1, all)).toEqual({ left: 45, top: 120, width: 4, height: 40 });
        expect(bar('Rows', 0, 0, turned)).toEqual({ left: 351, top: 100, width: 4, height: 20 });
        expect(bar('Rows', 7, 9)).toBeUndefined();
        expect(handleBox(turned, 1)).toEqual({ left: 350, top: 84, width: 16, height: 16 });
    });
});
