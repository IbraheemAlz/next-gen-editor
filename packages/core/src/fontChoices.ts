/**
 * Issues #1306 / #1307 — the rows of a font list that the editor does not ship:
 * the fonts of the open document and the user's own. Pure:
 * `createFontRegistry` says which there are.
 */
import { spelled } from './namedFaces';

/** A row of a font list. */
export interface FontChoice {
    /** The engine's id of the family: what says which row the caret is in. */
    id: string;
    /** Its name: what is read, and what a command calls it. */
    label: string;
}

export interface FontGroup {
    label: string;
    fonts: FontChoice[];
}

/** The id the engine gives a family (`engine::FontFamily`). */
export const familyId = (name: string): string =>
    name
        .trim()
        .replace(/[A-Z]/g, (c) => c.toLowerCase())
        .split(/\s+/)
        .join('-');

/** `lists` under the `shipped` fonts, each by name; a family stands in the
 *  first list that has it. */
export function fontGroups(
    shipped: readonly FontChoice[],
    lists: readonly { label: string; families: readonly string[] }[],
): FontGroup[] {
    const taken = new Set(shipped.flatMap(({ id, label }) => [spelled(id), spelled(label)]));
    return lists
        .map(({ label, families }) => {
            const fonts: FontChoice[] = [];
            for (const family of families) {
                if (taken.has(spelled(family))) continue;
                taken.add(spelled(family));
                fonts.push({ id: familyId(family), label: family });
            }
            fonts.sort((a, b) => a.label.localeCompare(b.label));
            return { label, fonts };
        })
        .filter(({ fonts }) => fonts.length > 0);
}
