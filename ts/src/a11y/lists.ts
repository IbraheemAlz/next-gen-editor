/* Issue #758 — which list every paragraph of the accessibility mirror sits
 * in, worked out from the flat node list the engine sends.
 *
 * Pure (no DOM), so the rules are unit-tested here (`lists.test.ts`); the
 * reconciler (`tree.ts`) turns a plan into elements.
 *
 * Structure: REAL NESTED LISTS — `role="list"` holding `role="listitem"`s,
 * a deeper level as a list inside the item above it. That is the shape
 * every screen reader announces (entering and leaving a list, how many
 * items it has, the nesting), and the browser derives the item counts from
 * it. `aria-level` alone on a flat list is read by almost none.
 *
 *  - Neighbouring items of one level and one `numId` share a list; another
 *    `numId` at the same level is another list (a restart, bullets right
 *    after numbers).
 *  - A deeper item opens a list inside the item before it, whatever its
 *    `numId` (bullets under a numbered item).
 *  - Anything that is no list item ends the open lists: `role="list"` may
 *    own list items only. The exception is a region that belongs to the
 *    item before it (its text box, its footnote): it goes inside the item,
 *    so it never cuts a list in two.
 *
 * A numbered list that an ordinary paragraph interrupts (1., 2., text, 3.)
 * is still one list to its reader, but two in the DOM: the browser would
 * count "1 of 1" for the third item. Those items — and only those — carry
 * an explicit `aria-posinset` / `aria-setsize`. Bullets are not continued
 * across a paragraph: Word binds every bullet of a document to one `numId`,
 * and "item 40 of 57" would join lists the page shows apart. */

/** A list binding: `A11yListItem` in the shell's spelling. */
export interface ListShape {
    numId: number;
    /** 1-based. */
    level: number;
    marker: string;
    /** Issue #1226 — an item of a checklist, and whether it is ticked. */
    checked?: boolean | undefined;
}

/** What a node is to the list structure.
 *  - `item`: a list item.
 *  - `region`: a text box or footnote of the paragraph before it.
 *  - `other`: everything else. A numbered HEADING is `other` with its
 *    `list` binding: it is no list item, but it starts a new count of the
 *    deeper levels of its list. */
export type NodeShape =
    | { kind: 'item'; list: ListShape }
    | { kind: 'region' }
    | { kind: 'other'; list?: ListShape };

/** Where one node goes. */
export interface Place {
    /** `item`: the index (into `ListPlan.lists`) of its list; else -1. */
    list: number;
    /** `region`: the index of the item it goes into; -1 for the container. */
    host: number;
    /** The explicit position / size; 0 when the browser's own count is
     *  right. */
    pos: number;
    size: number;
}

export interface ListPlan {
    places: Place[];
    /** Every list in document order: the index of the item it is nested
     *  in, or -1 for one directly in the container. */
    lists: Array<{ host: number }>;
}

/** The items of one level of one list, over every DOM list they fall into. */
interface CountedSet {
    items: number[];
    /** How many DOM lists hold them. */
    lists: number;
    level: number;
    numId: number;
}

export function planLists(shapes: readonly NodeShape[]): ListPlan {
    const places: Place[] = [];
    const lists: Array<{ host: number }> = [];
    /* The lists open at this point, outermost first. */
    const open: Array<{ list: number; set: CountedSet; last: number }> = [];
    /* The sets that a later item may still continue. */
    let live: CountedSet[] = [];
    const counted: CountedSet[] = [];
    /* The item a following region belongs to. */
    let owner = -1;

    shapes.forEach((shape, i) => {
        const place: Place = { list: -1, host: -1, pos: 0, size: 0 };
        places.push(place);
        if (shape.kind === 'region') {
            place.host = owner;
            return;
        }
        const { list } = shape;
        if (shape.kind === 'other') {
            open.length = 0;
            owner = -1;
            if (list) live = live.filter((s) => s.numId !== list.numId || s.level <= list.level);
            return;
        }
        const { numId, level, marker } = shape.list;
        for (;;) {
            const top = open[open.length - 1];
            if (!top || top.set.level < level) break;
            if (top.set.level === level && top.set.numId === numId) break;
            open.pop();
        }
        /* A shallower item ends the deeper counts, whatever their list. */
        live = live.filter((s) => s.level <= level);
        let top = open[open.length - 1];
        if (!top || top.set.level < level) {
            let set = live.find((s) => s.level === level && s.numId === numId);
            const before = set?.items[set.items.length - 1];
            if (!set || before === undefined || markerAt(shapes, before) === marker) {
                live = live.filter((s) => s !== set);
                set = { items: [], lists: 0, level, numId };
                live.push(set);
                counted.push(set);
            }
            set.lists += 1;
            lists.push({ host: top?.last ?? -1 });
            top = { list: lists.length - 1, set, last: i };
            open.push(top);
        }
        top.last = i;
        top.set.items.push(i);
        place.list = top.list;
        owner = i;
    });

    for (const set of counted) {
        if (set.lists < 2) continue;
        set.items.forEach((item, k) => {
            const place = places[item];
            if (place) {
                place.pos = k + 1;
                place.size = set.items.length;
            }
        });
    }
    return { places, lists };
}

function markerAt(shapes: readonly NodeShape[], i: number): string | undefined {
    const shape = shapes[i];
    return shape?.kind === 'item' ? shape.list.marker : undefined;
}
