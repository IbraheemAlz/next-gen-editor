import { describe, expect, it } from 'vitest';
import {
    fitGroups,
    fitStrip,
    fitTabs,
    openTab,
    tabKeyTarget,
    type GroupFit,
    type GroupWidths,
} from './ribbonModel';

/** A group whose words take `words`, with `more` behind a "…" of 30. */
const group = (icons: number, words: number, more: number, keep: number): GroupWidths => ({
    all: 10 + icons + words + more,
    more: 10 + icons + words + (more > 0 ? 30 : 0),
    tight: 10 + icons + (more > 0 ? 30 : 0),
    fold: 54,
    keep,
});

/** What the row takes in `fits`. */
const width = (groups: readonly GroupWidths[], fits: readonly GroupFit[]): number =>
    groups.reduce((sum, g, i) => sum + g[fits[i]!], 0);

describe('fitGroups (issue #863)', () => {
    const row = [
        group(70, 0, 0, 5),
        group(250, 0, 0, 3),
        group(230, 0, 200, 6),
        group(150, 90, 60, 2),
        group(190, 60, 160, 1),
        group(150, 0, 0, 4),
        group(32, 0, 0, 7),
    ];
    const all = row.map((): GroupFit => 'all');
    const but = (changes: Record<number, GroupFit>): GroupFit[] =>
        all.map((fit, i) => changes[i] ?? fit);

    it('shows everything when there is room', () => {
        expect(fitGroups(width(row, all), row)).toEqual(all);
    });

    it('the "…" parts go first, then the words, then whole groups', () => {
        const at = (fits: GroupFit[]) => width(row, fits);
        expect(fitGroups(at(all) - 1, row)).toEqual(but({ 4: 'more' }));
        const dots = but({ 4: 'more', 3: 'more', 2: 'more' });
        expect(fitGroups(at(dots), row)).toEqual(dots);
        expect(fitGroups(at(dots) - 1, row)).toEqual(but({ 4: 'tight', 3: 'more', 2: 'more' }));
        const tight = but({ 4: 'tight', 3: 'tight', 2: 'more' });
        expect(fitGroups(at(tight), row)).toEqual(tight);
        expect(fitGroups(at(tight) - 1, row)).toEqual(but({ 4: 'fold', 3: 'tight', 2: 'more' }));
    });

    it('never takes more than there is, down to every group folded', () => {
        const least = row.reduce((sum, g) => sum + Math.min(g.tight, g.fold), 0);
        for (let room = least; room < 1700; room += 7) {
            expect(width(row, fitGroups(room, row)), `at ${room}`).toBeLessThanOrEqual(room);
        }
    });

    it('a wider row never shows less', () => {
        const rank = { fold: 0, tight: 1, more: 2, all: 3 } as const;
        let before = fitGroups(300, row);
        for (let room = 301; room < 1700; room += 1) {
            const now = fitGroups(room, row);
            now.forEach((fit, i) => {
                expect(rank[fit], `group ${i} at ${room}`).toBeGreaterThanOrEqual(rank[before[i]!]);
            });
            before = now;
        }
    });

    it('takes no step that saves nothing', () => {
        /* One icon button is not folded into another button. */
        expect(fitGroups(0, [group(32, 0, 0, 1)])).toEqual(['all']);
        /* A "…" as wide as what it hides hides nothing. */
        expect(fitGroups(60, [group(60, 0, 28, 1)])).toEqual(['fold']);
    });

    it('of two equals the one further back goes first', () => {
        const pair = [group(100, 0, 50, 1), group(100, 0, 50, 1)];
        expect(fitGroups(310, pair)).toEqual(['all', 'more']);
    });

    it('an empty row is fine', () => {
        expect(fitGroups(100, [])).toEqual([]);
    });
});

describe('fitTabs (issue #863)', () => {
    const widths = [50, 50, 60, 90, 60, 50];

    it('shows all while they fit', () => {
        expect(fitTabs(360, widths, 0, 30)).toEqual([0, 1, 2, 3, 4, 5]);
    });

    it('moves the last ones behind "…", never the open one', () => {
        expect(fitTabs(300, widths, 0, 30)).toEqual([0, 1, 2, 3]);
        expect(fitTabs(300, widths, 5, 30)).toEqual([0, 1, 2, 5]);
        expect(fitTabs(100, widths, 3, 30)).toEqual([3]);
    });

    it('leaves no gap: a tab that fits does not jump over one that does not', () => {
        /* 60 and 90 do not fit, the 50 at the end would. */
        expect(fitTabs(190, [50, 50, 90, 50], 0, 30)).toEqual([0, 1]);
    });
});

describe('fitStrip (issue #863)', () => {
    const w = { start: 130, tabs: 340, end: 220, endTight: 80 };

    it('one line, one line without the words, two lines', () => {
        expect(fitStrip(700, w)).toEqual({ tight: false, stacked: false });
        expect(fitStrip(600, w)).toEqual({ tight: true, stacked: false });
        expect(fitStrip(500, w)).toEqual({ tight: false, stacked: true });
        expect(fitStrip(340, w)).toEqual({ tight: true, stacked: true });
    });
});

describe('tabKeyTarget (issue #863)', () => {
    it('arrows go round, Home and End to the ends', () => {
        expect(tabKeyTarget('ArrowRight', 0, 4, false)).toBe(1);
        expect(tabKeyTarget('ArrowRight', 3, 4, false)).toBe(0);
        expect(tabKeyTarget('ArrowLeft', 0, 4, false)).toBe(3);
        expect(tabKeyTarget('Home', 2, 4, false)).toBe(0);
        expect(tabKeyTarget('End', 1, 4, false)).toBe(3);
    });

    it('the arrows point where the next tab is, from right to left too', () => {
        expect(tabKeyTarget('ArrowLeft', 0, 4, true)).toBe(1);
        expect(tabKeyTarget('ArrowRight', 0, 4, true)).toBe(3);
    });

    it('other keys are not the strip’s', () => {
        for (const key of ['ArrowDown', 'ArrowUp', 'Tab', 'Enter', ' ', 'a']) {
            expect(tabKeyTarget(key, 0, 4, false), key).toBeUndefined();
        }
        expect(tabKeyTarget('Home', 0, 0, false)).toBeUndefined();
    });
});

describe('openTab (issue #863)', () => {
    it('the chosen tab while it is there, else the first', () => {
        expect(openTab(['home', 'insert', 'table'], 'table')).toBe('table');
        expect(openTab(['home', 'insert'], 'table')).toBe('home');
        expect(openTab(['home', 'insert'], undefined)).toBe('home');
        expect(openTab<string>([], 'table')).toBeUndefined();
    });
});
