/**
 * listNumbers — whether "Restart at 1" and "Continue numbering" would change
 * anything at a numbered item (issue #1185). The engine lists the numbered
 * items as they are shown (`GetReferenceTargets`); a list begins where the
 * count starts again without an item above to start it.
 */
import type { BlockPath, ReferenceTarget } from '@nge/core';

export interface NumberingHere {
    readonly restart: boolean;
    readonly resume: boolean;
}

/** The numbers a count starts with, in every way of writing them. */
const FIRST = new Set(['1', '01', '١', '۱', 'a', 'A', 'i', 'I', 'أ', 'ا', 'א']);

/** The last part of the number in front of an item's text: `2.a)` → `a`. */
const lastPart = (item: ReferenceTarget): string =>
    (item.text.split(' ', 1)[0] ?? '').match(/[\p{L}\p{N}]+(?=[^\p{L}\p{N}]*$)/u)?.[0] ?? '';

const pathKey = (path: BlockPath): string => JSON.stringify(path.steps);

/** `undefined`: the item is not among `targets` (a header, a note). */
export function numberingHere(
    targets: readonly ReferenceTarget[],
    path: BlockPath,
): NumberingHere | undefined {
    const key = pathKey(path);
    const headings = new Set(
        targets.filter((t) => t.kind === 'Heading').map((t) => pathKey(t.at.path)),
    );
    /* The numbers of the headings are a list of their own. */
    const items = targets.filter(
        (t) =>
            t.kind === 'NumberedItem' && headings.has(pathKey(t.at.path)) === headings.has(key),
    );
    const here = items.findIndex((t) => pathKey(t.at.path) === key);
    if (here < 0) return undefined;

    /** The item in front on the same level, under the same item. */
    const before = (i: number): ReferenceTarget | undefined => {
        const level = items[i]!.level;
        for (let k = i - 1; k >= 0; k--) {
            if (items[k]!.level < level) return undefined;
            if (items[k]!.level === level) return items[k];
        }
        return undefined;
    };
    const starts = (i: number): boolean => {
        const part = lastPart(items[i]!);
        if (!FIRST.has(part)) return false;
        /* The ninth letter looks like the Roman one. */
        const previous = before(i);
        return !(part.toLowerCase() === 'i' && previous && lastPart(previous).toLowerCase() === 'h');
    };
    /* An item that starts a count behind one of its level, or behind the whole
       list in front of it. */
    const newList = (i: number): boolean =>
        i > 0 && starts(i) && (items[i]!.level === 1 || before(i) !== undefined);
    return {
        restart: !starts(here),
        resume: items.some((_, i) => i <= here && newList(i)),
    };
}
