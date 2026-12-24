/* Issues #657 / #824 - the rules of the border dialogs. */
import { createRoot, createSignal } from 'solid-js';
import { describe, expect, it } from 'vitest';
import type { BorderEdges, BridgeBorderStroke, BridgeCellBorders } from '@nge/core';
import {
    bordersChange,
    borderSetting,
    clicked,
    createBorderDraft,
    LINE_STYLES,
    lineLabel,
    lineStyles,
    openingPen,
    PARAGRAPH_EDGES,
    paragraphLine,
    shadowOn,
    SIDES,
    withEdges,
} from './borderDraft';

const RED = { r: 255, g: 0, b: 0, a: 255 };
const line = (over: Partial<BridgeBorderStroke> = {}): BridgeBorderStroke => ({
    style: 'Single',
    size_eighth_pt: 4,
    color: undefined,
    ...over,
});
const borders = (over: Partial<BridgeCellBorders> = {}): BridgeCellBorders => ({
    top: undefined,
    left: undefined,
    bottom: undefined,
    right: undefined,
    ...over,
});
const only = (...edges: (keyof BorderEdges)[]): BorderEdges => ({
    top: edges.includes('top'),
    left: edges.includes('left'),
    bottom: edges.includes('bottom'),
    right: edges.includes('right'),
    between: edges.includes('between'),
});

describe('the pen', () => {
    it('opens with the line the borders have, else with Word\'s', () => {
        expect(openingPen(borders())).toEqual(line());
        const left = line({ style: 'Wave', size_eighth_pt: 6, color: RED, space_pt: 9 });
        expect(openingPen(borders({ left }))).toEqual({
            style: 'Wave',
            size_eighth_pt: 6,
            color: RED,
        });
        /* A picture border cannot be drawn. */
        const top = line({ style: 'Art', size_eighth_pt: 12 });
        expect(openingPen(borders({ top }))).toEqual(line());
        expect(openingPen(borders({ top, between: line({ size_eighth_pt: 8 }) }))).toEqual(
            line({ size_eighth_pt: 8 }),
        );
    });

    it('offers the 24 styles of Word once, and a thick line only where there is one', () => {
        expect(new Set(LINE_STYLES.map(([id]) => id)).size).toBe(24);
        expect(new Set(LINE_STYLES.map(([, label]) => label)).size).toBe(24);
        expect(lineStyles('Double')).toBe(LINE_STYLES);
        expect(lineStyles('Thick').at(-1)).toEqual(['Thick', 'Thick']);
        expect(lineLabel(line({ style: 'Thick', size_eighth_pt: 24 }))).toBe('thick, 3 pt');
        expect(lineLabel(line({ style: 'DashSmallGap' }))).toBe('dashed, small gaps, 0.5 pt');
        expect(lineLabel(line({ style: 'Art' }))).toBe('picture border');
    });
});

describe('a click on an edge', () => {
    it('draws the pen\'s line, and takes it away where it is', () => {
        const pen = line({ style: 'Double', color: RED });
        expect(clicked(undefined, pen, false)).toBe(pen);
        expect(clicked(line(), pen, false)).toBe(pen);
        expect(clicked(line({ style: 'Double', color: { ...RED }, space_pt: 3 }), pen, false)).toBe(
            undefined,
        );
        /* Not every paragraph has it: they all get it. */
        expect(clicked(line({ style: 'Double', color: RED }), pen, true)).toBe(pen);
    });

    it('keeps the distance of the line it replaces', () => {
        const pen = line({ style: 'Double' });
        expect(paragraphLine(pen, 'top', undefined, false).space_pt).toBe(1);
        expect(paragraphLine(pen, 'left', undefined, false).space_pt).toBe(4);
        expect(paragraphLine(pen, 'left', line({ space_pt: 0 }), false).space_pt).toBe(0);
        /* The paragraphs differ: each keeps its own. */
        expect(paragraphLine(pen, 'top', line({ space_pt: 7 }), true)).toEqual(pen);
        expect(paragraphLine(pen, 'top', line(), false)).toEqual(pen);
    });

    it('leaves the other edges as they are', () => {
        const top = line({ style: 'Art' });
        const before = borders({ top, between: line() });
        const after = withEdges(before, ['bottom'], () => line({ color: RED }));
        expect(after).toEqual({ ...before, bottom: line({ color: RED }) });
        expect(after.top).toBe(top);
        expect('between' in withEdges(before, PARAGRAPH_EDGES, () => undefined)).toBe(false);
        expect(withEdges(borders(), SIDES, () => top)).toEqual(
            borders({ top, left: top, bottom: top, right: top }),
        );
    });
});

describe('the settings None, Box and Shadow (#1170)', () => {
    const box = (shadow?: boolean): BridgeCellBorders =>
        withEdges(borders(), SIDES, () => (shadow === undefined ? line() : line({ shadow })));

    it('names what the borders are, and nothing where they are something else', () => {
        expect(borderSetting(borders(), only())).toBe('none');
        expect(borderSetting(box(false), only())).toBe('box');
        expect(borderSetting(box(true), only())).toBe('shadow');
        /* 3-D, a single side, a rule between paragraphs, paragraphs that differ. */
        expect(borderSetting(box(), only())).toBeUndefined();
        expect(borderSetting(borders({ top: line({ shadow: true }) }), only())).toBeUndefined();
        expect(borderSetting(borders({ between: line() }), only())).toBeUndefined();
        expect(borderSetting(box(true), only('left'))).toBeUndefined();
        expect(borderSetting({ ...box(true), top: line({ shadow: false }) }, only())).toBe(
            undefined,
        );
    });

    it('gives a new side what the others have, and leaves the rest alone', () => {
        const three = { ...box(true), left: undefined };
        expect(shadowOn(three, 'left', false)).toBe(true);
        expect(shadowOn({ ...three, top: line({ shadow: false }) }, 'left', false)).toBe(false);
        expect(shadowOn(borders(), 'left', false)).toBe(false);
        expect(shadowOn({ ...three, left: line({ shadow: false }) }, 'left', false)).toBe(false);
        expect(shadowOn(box(), 'left', false), '3-D stays').toBeUndefined();
        expect(shadowOn(three, 'left', true), 'each its own').toBeUndefined();
        expect(shadowOn(three, 'between', false)).toBeUndefined();
    });
});

describe('the paragraph dialog', () => {
    function opened(shown: BridgeCellBorders | undefined, apart?: BorderEdges) {
        const [open, setOpen] = createSignal(false);
        const [seen, setSeen] = createSignal(shown);
        const draft = createRoot(() => createBorderDraft(open, seen, () => apart));
        setOpen(true);
        return {
            draft,
            /** Any answer of the engine while the dialog is open. */
            reply: (now: BridgeCellBorders | undefined) => setSeen(now),
            reopen: () => {
                setOpen(false);
                setOpen(true);
            },
        };
    }

    it('sends the edges the user set, and nothing when there are none', () => {
        const { draft } = opened(borders({ top: line({ style: 'Art' }) }));
        expect(draft.edit()).toBeUndefined();
        const next = withEdges(draft.borders(), ['bottom'], () => line());
        draft.change(next, ['bottom']);
        expect(draft.edit()).toEqual({ borders: next, edges: only('bottom') });
        draft.change(withEdges(next, ['bottom'], () => undefined), ['bottom']);
        expect(draft.edit()?.edges, 'cleared is set too').toEqual(only('bottom'));
    });

    it('shows where the paragraphs differ until the edge is set', () => {
        const { draft } = opened(undefined, only('top', 'left'));
        expect(draft.mixed()).toEqual(only('top', 'left'));
        draft.change(borders(), ['top']);
        expect(draft.mixed()).toEqual(only('left'));
        /* "No line" for the caret's paragraph is news for the others. */
        expect(draft.edit()).toEqual({ borders: borders(), edges: only('top') });
    });

    it('keeps the edit while the engine answers, and starts afresh when it opens', () => {
        const { draft, reply, reopen } = opened(borders());
        const next = borders({ top: line() });
        draft.change(next, ['top']);
        reply(borders({ left: line() }));
        expect(draft.borders()).toEqual(next);
        reopen();
        expect(draft.borders()).toEqual(borders({ left: line() }));
        expect(draft.edit()).toBeUndefined();
    });
});

describe('the lines of a style (issue #1375)', () => {
    const top = line({ space_pt: 1, shadow: false });
    const bottom = line({ style: 'Double', color: RED, space_pt: 2, shadow: true });
    const was = borders({ top, bottom });

    it('say nothing when they look as they did', () => {
        expect(bordersChange(was, was)).toBeUndefined();
        const again = borders({ top: { ...top }, bottom: { ...bottom, color: { ...RED } } });
        expect(bordersChange(was, again)).toBeUndefined();
        expect(bordersChange(borders(), borders())).toBeUndefined();
    });

    it('name the edges that look otherwise, and speak of no other', () => {
        expect(bordersChange(was, borders({ bottom }))).toEqual({
            lines: borders(),
            edges: only('top'),
        });
        const moved = { ...bottom, space_pt: 5 };
        expect(bordersChange(was, borders({ top, bottom: moved, between: top }))).toEqual({
            lines: borders({ bottom: moved, between: top }),
            edges: only('bottom', 'between'),
        });
        expect(bordersChange(was, borders({ top: { ...top, shadow: true }, bottom }))).toEqual({
            lines: borders({ top: { ...top, shadow: true } }),
            edges: only('top'),
        });
    });
});
