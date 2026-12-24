/**
 * ribbonModel — issue #863: the decisions of the ribbon, without a DOM: which
 * tab is open, where a key on the tab strip goes, and how much of a row (or of
 * the strip) there is room for. `Ribbon.tsx` measures and draws.
 *
 * Nothing here knows a screen size. Everything follows from the widths the
 * controls really have, in whatever language, font or zoom.
 */

/** How a group of controls is shown, from the most to the least:
 *  - `all`: every control in the row, with its word;
 *  - `more`: the controls used less stand behind the group's "…";
 *  - `tight`: so do they, and what has an icon has no word;
 *  - `fold`: one button, the whole group behind it. */
export type GroupFit = 'all' | 'more' | 'tight' | 'fold';

/** What a group takes in the row in each state (CSS px), its separator and
 *  the space around it included. A state it does not have (no words, no "…"
 *  part) is as wide as the one before. */
export interface GroupWidths extends Readonly<Record<GroupFit, number>> {
    /** The higher, the longer it stays as it is. */
    readonly keep: number;
}

/** The most that fits into `room`: first the "…" parts go, then the words,
 *  then whole groups, each time from the group that matters least (of equals,
 *  the one further back). A step that would save nothing is not taken. A row
 *  wider than another never shows less. */
export function fitGroups(room: number, groups: readonly GroupWidths[]): GroupFit[] {
    const fits: GroupFit[] = groups.map(() => 'all');
    let total = groups.reduce((sum, g) => sum + g.all, 0);
    const order = groups
        .map((g, index) => ({ keep: g.keep, index }))
        .sort((a, b) => a.keep - b.keep || b.index - a.index);
    for (const to of ['more', 'tight', 'fold'] as const) {
        for (const { index } of order) {
            if (total <= room) return fits;
            const g = groups[index]!;
            const saved = g[fits[index]!] - g[to];
            if (saved <= 0) continue;
            fits[index] = to;
            total -= saved;
        }
    }
    return fits;
}

/** The tabs that fit into `room`, by index, in their order; the others go
 *  into the "…" menu (`dots` wide). The open tab always shows. */
export function fitTabs(
    room: number,
    widths: readonly number[],
    open: number,
    dots: number,
): number[] {
    const all = widths.map((_, index) => index);
    if (widths.reduce((sum, w) => sum + w, 0) <= room) return all;
    let left = room - dots - (widths[open] ?? 0);
    const shown = new Set(open >= 0 && open < widths.length ? [open] : []);
    for (const index of all) {
        if (index === open) continue;
        left -= widths[index]!;
        if (left < 0) break;
        shown.add(index);
    }
    return all.filter((index) => shown.has(index));
}

/** What the tab strip measures, CSS px. */
export interface StripWidths {
    /** File, undo, redo. */
    readonly start: number;
    readonly tabs: number;
    /** The buttons at the far end, with their words and without them. */
    readonly end: number;
    readonly endTight: number;
}

export interface StripFit {
    /** The far end shows its icons only. */
    readonly tight: boolean;
    /** The tabs have a line of their own. */
    readonly stacked: boolean;
}

/** One line for everything; else one line without the words at the far end;
 *  else the tabs move to a second line, and the words come back if they fit. */
export function fitStrip(room: number, w: StripWidths): StripFit {
    if (w.start + w.tabs + w.end <= room) return { tight: false, stacked: false };
    if (w.start + w.tabs + w.endTight <= room) return { tight: true, stacked: false };
    return { tight: w.start + w.end > room, stacked: true };
}

/** The tab a key on the strip moves to; `undefined`: not one of its keys. */
export function tabKeyTarget(
    key: string,
    at: number,
    count: number,
    rtl: boolean,
): number | undefined {
    if (count === 0) return undefined;
    switch (key) {
        case 'Home':
            return 0;
        case 'End':
            return count - 1;
        case 'ArrowRight':
        case 'ArrowLeft': {
            const step = (key === 'ArrowRight') === rtl ? -1 : 1;
            return (at + step + count) % count;
        }
        default:
            return undefined;
    }
}

/** The tab that is open: the one the user chose while it is there, else the
 *  first (Home). A contextual tab goes with its selection. */
export function openTab<Id>(shown: readonly Id[], chosen: Id | undefined): Id | undefined {
    return chosen !== undefined && shown.includes(chosen) ? chosen : shown[0];
}
