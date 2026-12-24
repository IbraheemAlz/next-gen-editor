/* Issue #705 - the Columns dialog's arithmetic against what Word for the
 * web's dialog showed on 2026-12-24 (a Letter page, 1 in margins: 6.5 in =
 * 468 pt of text). Word shows inches to two decimals; the expectations are
 * the exact points behind them. Each sequence was typed into one open dialog,
 * so every step starts from the one above it. */
import { describe, expect, it } from 'vitest';
import {
    applyPreset,
    columnsCommand,
    maxColumns,
    presetFits,
    presetOf,
    sectionColumns,
    setCount,
    setEqual,
    setSeparator,
    setSpace,
    setWidth,
    spaceLimits,
    widthLimits,
    type ColumnsDraft,
} from './columnsModel';

const TEXT = 468;

const one: ColumnsDraft = {
    textWidth: TEXT,
    equal: true,
    widths: [TEXT],
    spaces: [],
    gutter: 36,
    separator: false,
};

const round = (list: readonly number[]) => list.map((v) => Math.round(v * 100) / 100);
const shown = (d: ColumnsDraft) => [round(d.widths), round(d.spaces)];
const total = (d: ColumnsDraft) => [...d.widths, ...d.spaces].reduce((a, b) => a + b, 0);

/** Every step keeps the text width filled and every column at 0.5 in. */
function expectFilled(d: ColumnsDraft) {
    expect(total(d)).toBeCloseTo(d.textWidth, 6);
    for (const w of d.widths) expect(w).toBeGreaterThanOrEqual(36 - 1e-9);
    for (const s of d.spaces) expect(s).toBeGreaterThanOrEqual(-1e-9);
}

describe('presets', () => {
    it('are the ones of the dialog: Two 3 + 0.5 + 3 in, Left 1.83 + 0.5 + 4.17 in, Right its mirror', () => {
        expect(shown(applyPreset(one, 'one'))).toEqual([[468], []]);
        expect(shown(applyPreset(one, 'two'))).toEqual([[216, 216], [36]]);
        expect(shown(applyPreset(one, 'three'))).toEqual([[132, 132, 132], [36, 36]]);
        expect(shown(applyPreset(one, 'left'))).toEqual([[132, 300], [36]]);
        expect(shown(applyPreset(one, 'right'))).toEqual([[300, 132], [36]]);
        expect(applyPreset(one, 'two').equal).toBe(true);
        expect(applyPreset(one, 'left').equal).toBe(false);
    });

    it('put the space back to 0.5 in and leave the line between alone', () => {
        const wide = setSeparator(setSpace(applyPreset(one, 'two'), 0, 72), true);
        expect(shown(applyPreset(wide, 'three'))).toEqual([[132, 132, 132], [36, 36]]);
        expect(applyPreset(wide, 'three').separator).toBe(true);
    });

    it('name the side of the PAGE: in a right-to-left section the first column is the rightmost', () => {
        expect(shown(applyPreset(one, 'left', { rtl: true }))).toEqual([[300, 132], [36]]);
        expect(shown(applyPreset(one, 'right', { rtl: true }))).toEqual([[132, 300], [36]]);
        for (const rtl of [false, true]) {
            for (const side of ['left', 'right'] as const) {
                expect(presetOf(applyPreset(one, side, { rtl }), rtl)).toBe(side);
            }
        }
    });

    it('are recognised: One / Two / Three whatever the space, Left / Right by their widths', () => {
        expect(presetOf(one, false)).toBe('one');
        expect(presetOf(setSpace(applyPreset(one, 'two'), 0, 90), false)).toBe('two');
        expect(presetOf(applyPreset(one, 'three'), false)).toBe('three');
        expect(presetOf(setCount(applyPreset(one, 'three'), 4), false)).toBeUndefined();
        expect(presetOf(setWidth(applyPreset(one, 'left'), 0, 180), false)).toBeUndefined();
        /* What a saved file gives back: twentieths of a point. */
        const stored = { ...applyPreset(one, 'left'), widths: [131.95, 300.05] };
        expect(presetOf(stored, false)).toBe('left');
    });

    it('stay at 0.5 in per column in a narrow text area', () => {
        for (const textWidth of [72, 90, 120, 180]) {
            for (const preset of ['two', 'left', 'right'] as const) {
                expectFilled(applyPreset({ ...one, textWidth }, preset));
            }
        }
        expect(presetFits(71, 2)).toBe(false);
        expect(presetFits(72, 2)).toBe(true);
        expect(presetFits(107, 3)).toBe(false);
    });
});

describe('two columns of their own widths', () => {
    it('Left: the other column pays, the last column asks the space first', () => {
        let d = applyPreset(one, 'left');
        d = setWidth(d, 0, 180);
        expect(shown(d)).toEqual([[180, 252], [36]]);
        d = setSpace(d, 0, 72);
        expect(shown(d)).toEqual([[180, 216], [72]]);
        d = setWidth(d, 1, 288);
        expect(shown(d)).toEqual([[180, 288], [0]]);
        expectFilled(d);
    });
});

describe('three columns of their own widths', () => {
    it('replays the sequence typed into Word', () => {
        const step = (d: ColumnsDraft, widths: number[], spaces: number[]) => {
            expect(shown(d)).toEqual([widths, spaces]);
            expectFilled(d);
            return d;
        };
        let d = setEqual(applyPreset(one, 'three'), false);
        d = step(d, [132, 132, 132], [36, 36]);
        /* the columns after it pay in equal amounts */
        d = step(setWidth(d, 0, 180), [180, 108, 108], [36, 36]);
        d = step(setWidth(d, 1, 144), [180, 144, 72], [36, 36]);
        /* ... and take what is freed in proportion */
        d = step(setWidth(d, 0, 144), [144, 168, 84], [36, 36]);
        /* the last column: the spaces */
        d = step(setWidth(d, 2, 115.2), [144, 168, 115.2], [20.4, 20.4]);
        d = step(setWidth(d, 2, 72), [144, 168, 72], [42, 42]);
        d = step(setSpace(d, 0, 72), [144, 153, 57], [72, 42]);
        d = step(setSpace(d, 1, 14.4), [144, 153, 84.6], [72, 14.4]);
        d = step(setSpace(d, 0, 0), [144, 199.36, 110.24], [0, 14.4]);
        /* the spaces are not enough: the other columns, equally */
        d = step(setWidth(d, 2, 288), [62.32, 117.68, 288], [0, 0]);
        d = step(setSpace(d, 1, 72), [62.32, 117.68, 216], [0, 72]);
        /* a space of 0 takes no share of what is freed */
        d = step(setWidth(d, 2, 180), [62.32, 117.68, 180], [0, 108]);
        d = step(setSpace(d, 0, 43.2), [62.32, 96.08, 158.4], [43.2, 108]);
        d = step(setWidth(d, 2, 216), [62.32, 96.08, 216], [14.4, 79.2]);
        /* down to 0.5 in each, then the spaces */
        d = step(setWidth(d, 0, 360), [360, 36, 36], [0, 36]);
        d = step(setWidth(d, 0, 396), [396, 36, 36], [0, 0]);
        d = step(setWidth(d, 0, 216), [216, 126, 126], [0, 0]);
        /* spaces of nothing share equally */
        d = step(setWidth(d, 2, 72), [216, 126, 72], [27, 27]);
        /* after it, the spaces, then before it */
        step(setWidth(d, 1, 324), [108, 324, 36], [0, 0]);
    });

    it('a space pays from the other spaces and the columns before it when those after it cannot', () => {
        const d: ColumnsDraft = {
            ...one,
            equal: false,
            widths: [300, 36, 36],
            spaces: [60, 36],
        };
        const e = setSpace(d, 1, 120);
        expect(shown(e)).toEqual([[276, 36, 36], [0, 120]]);
        expectFilled(e);
    });
});

describe('equal columns', () => {
    it('a width gives the rest to the spaces, a space the rest to the widths', () => {
        const two = applyPreset(one, 'two');
        expect(shown(setWidth(two, 0, 180))).toEqual([[180, 180], [108]]);
        expect(shown(setSpace(two, 0, 50.4))).toEqual([[208.8, 208.8], [50.4]]);
    });

    it('a count keeps the space until the columns reach 0.5 in', () => {
        const two = applyPreset(one, 'two');
        expect(shown(setCount(two, 4))).toEqual([[90, 90, 90, 90], [36, 36, 36]]);
        const eight = setCount(two, 8);
        expect(eight.widths.every((w) => Math.abs(w - 36) < 1e-9)).toBe(true);
        expect(eight.spaces[0]).toBeCloseTo(25.714, 3);
        const thirteen = setCount(two, 13);
        expect(thirteen.widths[0]).toBeCloseTo(36, 6);
        expect(thirteen.spaces[0]).toBeCloseTo(0, 6);
        expectFilled(thirteen);
        /* Stepping back down gives the space back. */
        expect(shown(setCount(thirteen, 2))).toEqual([[216, 216], [36]]);
    });

    it('ticking it takes the first space; unticking changes no number', () => {
        const left = setSpace(applyPreset(one, 'left'), 0, 72);
        expect(shown(setEqual(left, true))).toEqual([[198, 198], [72]]);
        const two = applyPreset(one, 'two');
        expect(shown(setEqual(two, false))).toEqual(shown(two));
        expect(setEqual(two, false).equal).toBe(false);
        expect(setEqual(one, false).equal).toBe(true);
    });

    it('45 is the most, 0.5 in per column', () => {
        expect(maxColumns(468)).toBe(13);
        expect(maxColumns(1584)).toBe(44);
        expect(maxColumns(5000)).toBe(45);
        expect(maxColumns(20)).toBe(1);
        /* f32 read-backs: 36 * 13 may arrive a hair short. */
        expect(maxColumns(467.99999)).toBe(13);
    });
});

describe('the number of uneven columns', () => {
    it('a new column copies the last one and its space, and all of it is scaled', () => {
        const three = setCount(applyPreset(one, 'right'), 3);
        expect(shown(three)).toEqual([[220.75, 97.13, 97.13], [26.49, 26.49]]);
        expectFilled(three);
    });

    it('Left, three columns, a 0.2 in space, equal again', () => {
        let d = setCount(applyPreset(one, 'left'), 3);
        d = setSpace(d, 0, 14.4);
        /* Word: 1.07, 0.2, 2.47, 0.29, 2.47 in */
        expect(round(d.widths.map((w) => w / 72))).toEqual([1.07, 2.47, 2.47]);
        expect(round(d.spaces.map((s) => s / 72))).toEqual([0.2, 0.29]);
        expect(shown(setEqual(d, true))).toEqual([[146.4, 146.4, 146.4], [14.4, 14.4]]);
    });

    it('fewer columns scale up; one column is the text area', () => {
        const d = setCount(setCount(applyPreset(one, 'left'), 3), 2);
        expect(round(d.widths.map((w) => w / 72))).toEqual([1.83, 4.17]);
        const single = setCount(d, 1);
        expect(shown(single)).toEqual([[468], []]);
        expect(single.equal).toBe(true);
        expect(shown(setCount(single, 2))).toEqual([[216, 216], [36]]);
    });

    it('never leaves a column under 0.5 in', () => {
        for (let n = 2; n <= 13; n++) {
            const d = setCount(applyPreset(one, 'right'), n);
            expect(d.widths).toHaveLength(n);
            expectFilled(d);
        }
    });
});

describe('limits', () => {
    it('are the ones of the tooltips: width 0.5 to 6 in, space 0 to 5.5 in', () => {
        const left = applyPreset(one, 'left');
        expect(widthLimits(left)).toEqual({ min: 36, max: 432 });
        expect(spaceLimits(left)).toEqual({ min: 0, max: 396 });
        const three = applyPreset(one, 'three');
        expect(widthLimits(three)).toEqual({ min: 36, max: 156 });
        expect(spaceLimits(three)).toEqual({ min: 0, max: 180 });
    });

    it('the extremes still fill the text area', () => {
        for (const start of [applyPreset(one, 'left'), setEqual(applyPreset(one, 'three'), false)]) {
            for (const i of start.widths.keys()) {
                expectFilled(setWidth(start, i, widthLimits(start).max));
                expectFilled(setWidth(start, i, 36));
            }
            for (const i of start.spaces.keys()) {
                expectFilled(setSpace(start, i, spaceLimits(start).max));
                expectFilled(setSpace(start, i, 0));
            }
        }
    });
});

describe('the section and the command', () => {
    const geometry = {
        text_width_pt: 468,
        column_gutter_pt: 36,
        cols: [
            { width_pt: 132.05, space_pt: 36 },
            { width_pt: 299.95, space_pt: 0 },
        ],
        equal_column_width: false,
        column_separator: true,
    };

    it('opening and closing sends back exactly what the section has', () => {
        const c = columnsCommand(sectionColumns(geometry));
        expect(c).toEqual({
            count: 2,
            gutterPt: 36,
            options: { cols: geometry.cols, separator: true },
        });
    });

    it('equal columns travel as a count and a space', () => {
        const d = setSpace(applyPreset(one, 'three'), 0, 50);
        expect(columnsCommand(d)).toEqual({
            count: 3,
            gutterPt: 50,
            options: { separator: false },
        });
        expect(columnsCommand(one)).toEqual({
            count: 1,
            gutterPt: 36,
            options: { separator: false },
        });
    });

    it('a section with columns of another program is taken as it is', () => {
        /* Twenty columns in 6.5 in: under Word's minimum, still valid. */
        const cols = Array.from({ length: 20 }, (_, i) => ({
            width_pt: 20,
            space_pt: i < 19 ? 3.5 : 0,
        }));
        const d = sectionColumns({
            ...geometry,
            cols,
            equal_column_width: true,
            column_gutter_pt: 3.5,
        });
        expect(d.widths).toHaveLength(20);
        expect(columnsCommand(d)).toEqual({
            count: 20,
            gutterPt: 3.5,
            options: { separator: true },
        });
        expect(presetOf(d, false)).toBeUndefined();
    });
});
