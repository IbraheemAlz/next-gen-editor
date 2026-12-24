/**
 * ribbonRow — issue #1065: what is under the tabs. Either the row of controls
 * is there for good, or only the tabs are, and the row lies over the page for
 * as long as it is needed. The decisions, without a DOM; `Ribbon.tsx` draws.
 */

export interface RowView {
    /** Only the tabs are there for good. */
    readonly folded: boolean;
    /** Then: the row lies over the page at the moment. */
    readonly over: boolean;
}

/** What happens to it:
 *  - `switch`: the button at its end, Ctrl+F1, a double click on a tab;
 *  - `tab`: a tab was chosen; `same`: the one whose row shows already;
 *  - `done`: a command was given, or the user went on somewhere else. */
export type RowEvent = 'switch' | 'tab' | 'same' | 'done';

export function rowAfter(view: RowView, event: RowEvent): RowView {
    if (event === 'switch') return { folded: !view.folded, over: false };
    if (!view.folded) return view;
    return { folded: true, over: event === 'tab' };
}

export const rowShows = (view: RowView): boolean => !view.folded || view.over;

/** What the browser keeps under `nge.ribbon`; nothing: the row is there. */
const TABS_ONLY = 'tabs';

export const keptRow = (value: string | null): RowView => ({
    folded: value === TABS_ONLY,
    over: false,
});

export const rowToKeep = (view: RowView): string | undefined =>
    view.folded ? TABS_ONLY : undefined;
