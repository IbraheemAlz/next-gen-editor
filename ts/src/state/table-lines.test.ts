/* Issue #1175 — which line of a table the pointer is at, and how far it goes. */
import { describe, expect, it } from 'vitest';
import type { TableFrame, TableFrameCell, TableFrameRow } from '@nge/core';
import { dragTwips, lineRange, tableLineAt } from './table-lines';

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
    continues: false,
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
            row(2, three(), { continues: true }),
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
