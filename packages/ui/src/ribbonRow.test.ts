import { describe, expect, it } from 'vitest';
import { keptRow, rowAfter, rowShows, rowToKeep, type RowEvent, type RowView } from './ribbonRow';

const THERE: RowView = { folded: false, over: false };
const TABS: RowView = { folded: true, over: false };
const OVER: RowView = { folded: true, over: true };

const after = (view: RowView, ...events: RowEvent[]) => events.reduce(rowAfter, view);

describe('the row under the tabs (issue #1065)', () => {
    it('stays as long as it is not folded, whatever happens', () => {
        for (const event of ['tab', 'same', 'done'] as const) {
            expect(after(THERE, event)).toEqual(THERE);
        }
    });

    it('comes over the page for a tab, and goes when it is done with', () => {
        expect(after(TABS, 'tab')).toEqual(OVER);
        expect(after(OVER, 'tab')).toEqual(OVER);
        expect(after(OVER, 'done')).toEqual(TABS);
        expect(after(OVER, 'same')).toEqual(TABS);
        expect(after(TABS, 'done')).toEqual(TABS);
    });

    it('is switched from either state, and never left over the page by it', () => {
        expect(after(THERE, 'switch')).toEqual(TABS);
        expect(after(TABS, 'switch')).toEqual(THERE);
        expect(after(OVER, 'switch')).toEqual(THERE);
    });

    it('is switched by a double click on a tab, which is two clicks first', () => {
        expect(after(THERE, 'same', 'same', 'switch')).toEqual(TABS);
        expect(after(THERE, 'tab', 'same', 'switch')).toEqual(TABS);
        expect(after(TABS, 'tab', 'same', 'switch')).toEqual(THERE);
        expect(after(OVER, 'same', 'tab', 'switch')).toEqual(THERE);
    });

    it('shows when it is there or over the page', () => {
        expect([THERE, TABS, OVER].map(rowShows)).toEqual([true, false, true]);
    });

    it('is kept without the moment it lay over the page', () => {
        expect(keptRow(rowToKeep(OVER) ?? null)).toEqual(TABS);
        expect(keptRow(rowToKeep(TABS) ?? null)).toEqual(TABS);
        expect(keptRow(rowToKeep(THERE) ?? null)).toEqual(THERE);
        expect(keptRow('something else')).toEqual(THERE);
    });
});
