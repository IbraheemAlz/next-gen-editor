/**
 * Issue #1196 — the faces of the font list that a document names while they are
 * not loaded (`MISSING_GLYPHS.families`): the list offers more than the start
 * loads, and text in such a font is drawn in another one. Pure:
 * `createFontRegistry` does the fetching.
 */

/** One spelling per family, as the engine compares names. */
export const spelled = (family: string): string =>
    family
        .toLowerCase()
        .split(/[\s_'"-]+/)
        .filter((word) => word !== '')
        .join('-');

/** The ids of the `fonts` that are one of `families`, by id or by name; the
 *  name of a weight in the file counts too (issue #1479: "Cairo SemiBold"). */
export function namedFaces(
    families: readonly string[],
    fonts: readonly { id: string; label: string; weights?: readonly string[] }[],
): string[] {
    const named = new Set(families.map(spelled));
    return fonts
        .filter(({ id, label, weights = [] }) =>
            [id, label, ...weights.map((weight) => `${label} ${weight}`)].some((name) =>
                named.has(spelled(name)),
            ),
        )
        .map(({ id }) => id);
}
