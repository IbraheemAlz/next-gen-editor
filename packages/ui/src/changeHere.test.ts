/* Issue #1185 — where the page's menu offers Accept and Reject: the engine's
 * rule for the caret and for a selection, asked of the review pane's list. */
import { describe, expect, it } from 'vitest';
import type { BlockPath, LogicalPos, RevisionSnapshot, SelectionKind } from '@nge/core';
import { changeHere } from './changeHere';

const block = (idx: number): BlockPath => ({ steps: [{ kind: 'BLOCK', idx }] });
const inCell = (table: number, row: number, col: number, idx = 0): BlockPath => ({
    steps: [{ kind: 'BLOCK', idx: table }, { kind: 'CELL', row, col }, { kind: 'BLOCK', idx }],
});
const at = (path: BlockPath, offset: number): LogicalPos => ({ path, offset });
const LINEAR: SelectionKind = { kind: 'LINEAR' };

const change = (over: Partial<RevisionSnapshot>): RevisionSnapshot => ({
    kind: 'insert',
    author: 'Ada',
    date: '',
    revision_id: 1,
    block: 0,
    start: 4,
    end: 8,
    ...over,
});

const caret = (rows: RevisionSnapshot[], path: BlockPath, offset: number, story?: string) =>
    changeHere(rows, { range: { start: at(path, offset), end: at(path, offset) }, kind: LINEAR, story });
const select = (rows: RevisionSnapshot[], from: LogicalPos, to: LogicalPos) =>
    changeHere(rows, { range: { start: from, end: to }, kind: LINEAR });

describe('at a caret', () => {
    it('is the change it stands in or beside', () => {
        const rows = [change({ revision_id: 7 })];
        expect(caret(rows, block(0), 6)).toEqual({ ids: [7] });
        expect(caret(rows, block(0), 4)).toEqual({ ids: [7] });
        expect(caret(rows, block(0), 8)).toEqual({ ids: [7] });
        expect(caret(rows, block(0), 3)).toBeUndefined();
        expect(caret(rows, block(1), 6)).toBeUndefined();
    });

    it('prefers the one around it to the one that ends there', () => {
        const rows = [
            change({ revision_id: 1, start: 2, end: 9 }),
            change({ revision_id: 2, start: 5, end: 6 }),
        ];
        expect(caret(rows, block(0), 6)).toEqual({ ids: [1] });
    });

    it('takes every record of one change, wherever they are', () => {
        const rows = [
            change({ revision_id: 1, change: 3 }),
            change({ revision_id: 2, change: 3, block: 1, start: 0, end: 5 }),
            change({ revision_id: 9, change: 4, block: 2 }),
        ];
        expect(caret(rows, block(1), 2)).toEqual({ ids: [1, 2] });
    });

    it('is the look of its paragraph, and in a table its row, when nothing is nearer', () => {
        const look = change({ revision_id: 5, para_props: true, start: 0, end: 20 });
        expect(caret([look], block(0), 12)).toEqual({ ids: [5] });
        const row = change({ revision_id: 6, block: 2, row: 1, start: 0, end: 0 });
        expect(caret([row], inCell(2, 1, 3), 0)).toEqual({ ids: [6] });
        expect(caret([row], inCell(2, 0, 3), 0)).toBeUndefined();
    });

    it('is how its table is set, from every cell (#660)', () => {
        const table = change({ kind: 'format', formatted: 'table', block: 2, start: 0, end: 0 });
        expect(caret([table], inCell(2, 1, 3), 4)).toEqual({ ids: [1] });
        expect(caret([table], block(1), 0)).toBeUndefined();
        expect(caret([table], inCell(3, 1, 3), 4)).toBeUndefined();
        const typed = change({ revision_id: 9, path: inCell(2, 0, 0), block: 2 });
        expect(caret([typed, table], inCell(2, 0, 0), 6)).toEqual({ ids: [9] });
    });

    it('asks only the story the caret is in', () => {
        const header = change({ revision_id: 8, story: { area: 'Header', rid: 'rId7' } });
        expect(caret([header], block(0), 5)).toBeUndefined();
        expect(caret([header], block(0), 5, 'rId7')).toEqual({ ids: [8] });
        expect(caret([change({})], block(0), 5, 'rId7')).toBeUndefined();
    });
});

describe('with a selection', () => {
    it('is what the selection holds some of, from either end', () => {
        const rows = [change({})];
        const [from, to] = [at(block(0), 6), at(block(0), 12)];
        expect(select(rows, from, to)).toEqual({});
        expect(select(rows, to, from)).toEqual({});
        expect(select(rows, at(block(0), 8), to)).toBeUndefined();
        expect(select(rows, at(block(1), 0), at(block(1), 3))).toBeUndefined();
    });

    it('holds a paragraph mark only when it goes on behind it', () => {
        const rows = [change({ mark: true, start: 9, end: 9 })];
        expect(select(rows, at(block(0), 2), at(block(0), 9))).toBeUndefined();
        expect(select(rows, at(block(0), 2), at(block(1), 0))).toEqual({});
    });

    it('holds the rows of a table it goes over', () => {
        const rows = [change({ block: 1, row: 1, start: 0, end: 0 })];
        expect(select(rows, at(block(0), 0), at(block(2), 1))).toEqual({});
        expect(select(rows, at(inCell(1, 1, 0), 0), at(inCell(1, 1, 0), 2))).toBeUndefined();
    });

    it('of cells is what stands in their rows', () => {
        const cells: SelectionKind = {
            kind: 'TABLE_CELLS',
            table_path: block(1),
            from_row: 0,
            to_row: 1,
            from_col: 0,
            to_col: 0,
        };
        const range = { start: at(inCell(1, 0, 0), 0), end: at(inCell(1, 1, 0), 0) };
        const inRow = (row: number) => [change({ path: inCell(1, row, 0), block: 1 })];
        expect(changeHere(inRow(1), { range, kind: cells })).toEqual({});
        expect(changeHere(inRow(2), { range, kind: cells })).toBeUndefined();
        expect(changeHere([change({})], { range, kind: cells })).toBeUndefined();
    });
});
