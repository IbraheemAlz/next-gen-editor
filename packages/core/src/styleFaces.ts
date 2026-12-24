/**
 * Issue #474 — the bold and italic files of the manifest's families, and which
 * of them to fetch for a style the engine had to make up. Pure:
 * `createFontRegistry` does the fetching.
 *
 * The engine names a style no loaded face of a family has
 * (`MISSING_GLYPHS.styles`): the text is painted thickened or slanted
 * meanwhile, in letters of another width than the ones Word sets. Such a file
 * is loaded under an id of its own (`liberation:bold`) that no document can
 * name; the engine knows it by the family its `name` table says.
 */
import type { MissingStyle } from './types';

/** The files of a family beside its regular one, as URLs like
 *  {@link FontDescriptor.url}. What a family does not have is left out. */
export interface FontStyles {
    bold?: string;
    italic?: string;
    bold_italic?: string;
}

/** One such file. */
export interface StyleFace {
    /** `LOAD_FONT`'s id. */
    id: string;
    url: string;
    /** The manifest id of its family. */
    family: string;
    bold: boolean;
    italic: boolean;
}

/** The style files `fonts` declare: of each family the one with both styles
 *  first, then the weight before the slant, as the engine prefers them. */
export function styleFaces(fonts: readonly { id: string; styles?: FontStyles }[]): StyleFace[] {
    return fonts.flatMap(({ id: family, styles }) => {
        const face = (style: string, url: string | undefined, bold: boolean, italic: boolean) =>
            url ? [{ id: `${family}:${style}`, url, family, bold, italic }] : [];
        return [
            ...face('bold-italic', styles?.bold_italic, true, true),
            ...face('bold', styles?.bold, true, false),
            ...face('italic', styles?.italic, false, true),
        ];
    });
}

/** The ids of the files that come nearest to the `wanted` styles, without one
 *  the text does not ask for; `failed` ones cannot be had. */
export function planStyles(
    wanted: readonly MissingStyle[],
    faces: readonly StyleFace[],
    failed: (id: string) => boolean = () => false,
): string[] {
    const ids = wanted.flatMap(({ font_id, bold, italic }) => {
        const nearest = faces.find(
            (f) =>
                f.family === font_id &&
                (bold || !f.bold) &&
                (italic || !f.italic) &&
                !failed(f.id),
        );
        return nearest ? [nearest.id] : [];
    });
    return [...new Set(ids)];
}
