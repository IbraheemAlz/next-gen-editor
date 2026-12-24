import { describe, expect, it } from 'vitest';
import type { LogicalPos, LogicalRange } from '@nge/core';
import {
    activeCommentId,
    anchorPoint,
    caretInComment,
    commentBeside,
    connectorPath,
    elbowX,
    inBand,
} from './commentConnector';

const pos = (idx: number, offset: number): LogicalPos => ({
    path: { steps: [{ kind: 'BLOCK', idx }] },
    offset,
});
const range = (a: LogicalPos, b: LogicalPos): LogicalRange => ({ start: a, end: b });

describe('anchorPoint', () => {
    const rects = [
        { x: 100, y: 40, w: 50, h: 20 },
        { x: 20, y: 60, w: 80, h: 20 },
    ];
    it('is the first rect leading edge, LTR', () => {
        expect(anchorPoint(rects, false)).toEqual({ x: 100, y: 60 });
    });
    it('is the right edge of the first rect for RTL', () => {
        expect(anchorPoint(rects, true)).toEqual({ x: 150, y: 60 });
    });
    it('uses the marker of a point comment', () => {
        expect(anchorPoint([{ x: 10, y: 0, w: 3, h: 10 }], false)).toEqual({ x: 10, y: 10 });
    });
    it('is undefined without rects', () => {
        expect(anchorPoint([], false)).toBeUndefined();
    });
});

describe('connectorPath', () => {
    it('runs horizontally to the elbow then to the rail edge', () => {
        expect(connectorPath({ x: 10, y: 20 }, 100, 200, 80)).toBe('M 10 20 L 100 20 L 200 80');
    });
    it('never puts the elbow behind the anchor', () => {
        expect(connectorPath({ x: 150, y: 20 }, 100, 200, 80)).toBe('M 150 20 L 150 20 L 200 80');
    });
    it('mirrors toward a rail on the left', () => {
        expect(connectorPath({ x: 150, y: 20 }, 100, 0, 80)).toBe('M 150 20 L 100 20 L 0 80');
    });
});

describe('elbowX', () => {
    const rail = { left: 700, right: 1000 };
    it('is the edge of the page on the side of the rail', () => {
        expect(elbowX({ left: 50, right: 600 }, rail, true)).toBe(600);
        expect(elbowX({ left: 400, right: 900 }, { left: 0, right: 300 }, false)).toBe(400);
    });
    it('stays in front of the rail when the page goes on behind it', () => {
        expect(elbowX({ left: 50, right: 850 }, rail, true)).toBe(676);
        expect(elbowX({ left: 200, right: 900 }, { left: 0, right: 300 }, false)).toBe(324);
    });
});

describe('inBand', () => {
    it('is inclusive', () => {
        expect(inBand(5, 5, 10)).toBe(true);
        expect(inBand(11, 5, 10)).toBe(false);
    });
});

describe('caretInComment', () => {
    const r = range(pos(0, 4), pos(0, 9));
    it('owns [start, end)', () => {
        expect(caretInComment(pos(0, 3), r)).toBe(false);
        expect(caretInComment(pos(0, 4), r)).toBe(true);
        expect(caretInComment(pos(0, 8), r)).toBe(true);
        expect(caretInComment(pos(0, 9), r)).toBe(false);
    });
    it('a point comment owns only its anchor', () => {
        const p = range(pos(1, 2), pos(1, 2));
        expect(caretInComment(pos(1, 2), p)).toBe(true);
        expect(caretInComment(pos(1, 3), p)).toBe(false);
    });
    it('compares blocks first', () => {
        expect(caretInComment(pos(1, 0), range(pos(0, 4), pos(2, 1)))).toBe(true);
        expect(caretInComment(pos(2, 1), range(pos(0, 4), pos(2, 1)))).toBe(false);
    });
});

describe('activeCommentId', () => {
    const cs = [
        { id: 1, range: range(pos(0, 0), pos(0, 20)) },
        { id: 2, range: range(pos(0, 5), pos(0, 8)) },
    ];
    it('picks the innermost', () => {
        expect(activeCommentId(range(pos(0, 6), pos(0, 6)), cs)).toBe(2);
        expect(activeCommentId(range(pos(0, 10), pos(0, 10)), cs)).toBe(1);
    });
    it('is null outside every range or without a selection', () => {
        expect(activeCommentId(range(pos(0, 30), pos(0, 30)), cs)).toBeNull();
        expect(activeCommentId(undefined, cs)).toBeNull();
    });
    it('is the one that was clicked while the caret is at it, its end included', () => {
        const at = (offset: number) => range(pos(0, offset), pos(0, offset));
        expect(activeCommentId(at(8), cs, 2)).toBe(2);
        expect(activeCommentId(at(6), cs, 1)).toBe(1);
        expect(activeCommentId(at(20), cs)).toBeNull();
        expect(activeCommentId(at(20), cs, 1)).toBe(1);
        expect(activeCommentId(at(9), cs, 2)).toBe(1);
        expect(activeCommentId(at(21), cs, 1)).toBeNull();
    });
});

describe('commentBeside', () => {
    const at = (id: number, block: number, from: number, to: number) => ({
        id,
        range: range(pos(block, from), pos(block, to)),
    });
    const list = [at(7, 0, 2, 5), at(3, 1, 0, 4), at(9, 4, 1, 1)];

    it('steps from the comment the caret is in, around the ends', () => {
        expect(commentBeside(pos(1, 2), 3, list, true)).toBe(9);
        expect(commentBeside(pos(1, 2), 3, list, false)).toBe(7);
        expect(commentBeside(pos(4, 1), 9, list, true)).toBe(7);
        expect(commentBeside(pos(0, 3), 7, list, false)).toBe(9);
    });
    it('steps from the caret when it is in none', () => {
        expect(commentBeside(pos(0, 0), null, list, true)).toBe(7);
        expect(commentBeside(pos(0, 0), null, list, false)).toBe(9);
        expect(commentBeside(pos(2, 0), null, list, true)).toBe(9);
        expect(commentBeside(pos(2, 0), null, list, false)).toBe(3);
        expect(commentBeside(pos(8, 0), null, list, true)).toBe(7);
        expect(commentBeside(pos(8, 0), null, list, false)).toBe(9);
    });
    it('has none to offer without comments', () => {
        expect(commentBeside(pos(0, 0), null, [], true)).toBeUndefined();
        expect(commentBeside(undefined, null, list, true)).toBe(7);
    });
});
