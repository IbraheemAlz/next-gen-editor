/**
 * Issue #1298 — what "Create a style" (`NewStyleDialog`) begins with, without
 * the DOM (`newStyleModel.test.ts`).
 */

/** The name Word proposes: the first "Style1", "Style2", … no style has yet.
 *  Names that differ in case only are one name. */
export function proposedName(names: Iterable<string>): string {
    const taken = new Set(Array.from(names, (name) => name.trim().toLowerCase()));
    let n = 1;
    while (taken.has(`style${n}`)) n += 1;
    return `Style${n}`;
}
