/**
 * Issue #658 — what the paragraph-style menu (`StylesDropdown`) shows, as a
 * pure function of the engine's gallery (`Event::StyleGallery`, already
 * filtered, ordered and named by `engine::DocumentTree::style_gallery`) and
 * the caret paragraph's style id (`SelectionChanged.paragraph_style_id`).
 * No ordering or filtering happens here — only the split into the two
 * sections, which row is the active one and how a row previews.
 *
 * DOM-free so it is unit-tested (`styleMenuModel.test.ts`).
 */
import type { StyleGalleryEntry } from '@nge/core';

export interface StyleMenuModel {
    /** The Quick Styles section, in the engine's order. */
    readonly quick: readonly StyleGalleryEntry[];
    /** Everything else ("More styles"), in the engine's order. */
    readonly more: readonly StyleGalleryEntry[];
    /** The id the menu marks checked: the caret paragraph's style, else
     *  (a paragraph naming none) the default paragraph style. */
    readonly activeId: string | undefined;
    /** The trigger's label: the active style's display name; an id the
     *  gallery does not list (a hidden style, a dangling id) as written. */
    readonly activeLabel: string;
}

/** The label shown before the first gallery reply arrives. */
const FALLBACK_LABEL = 'Normal';

export function styleMenuModel(
    gallery: readonly StyleGalleryEntry[] | undefined,
    paragraphStyleId: string | undefined,
): StyleMenuModel {
    const rows = gallery ?? [];
    const quick = rows.filter((e) => e.quick);
    const more = rows.filter((e) => !e.quick);
    const fallback = rows.find((e) => e.is_default);
    /* A paragraph naming no style is in the default one: that row is
       checked and named. An id the gallery does not list (a `w:hidden`
       style, one the document does not define) checks no row and shows
       as written — the menu never claims a style the paragraph is not
       in. */
    const named = paragraphStyleId !== undefined
        ? rows.find((e) => e.id === paragraphStyleId)
        : undefined;
    const activeId = named?.id ?? (paragraphStyleId === undefined ? fallback?.id : undefined);
    const activeLabel = named?.name
        ?? (paragraphStyleId === undefined ? fallback?.name : paragraphStyleId)
        ?? FALLBACK_LABEL;
    return { quick, more, activeId, activeLabel };
}

/** Word's gallery shows each style in its own look, the size kept to what
 *  a menu row can hold. CSS px bounds of a preview's font size. */
export const PREVIEW_MIN_PX = 11;
export const PREVIEW_MAX_PX = 20;

/** The inline CSS of a row's label: the style's size (points at 96 / 72
 *  CSS px, clamped to the row), weight, slant, underline and colour;
 *  empty for a style without a preview (a latent built-in). */
export function previewCss(entry: StyleGalleryEntry): string {
    const p = entry.preview;
    if (!p) return '';
    const parts: string[] = [];
    if (p.font_size_pt !== undefined) {
        const px = Math.min(PREVIEW_MAX_PX, Math.max(PREVIEW_MIN_PX, (p.font_size_pt * 96) / 72));
        parts.push(`font-size: ${Math.round(px * 10) / 10}px`);
    }
    if (p.bold) parts.push('font-weight: 700');
    if (p.italic) parts.push('font-style: italic');
    if (p.underline) parts.push('text-decoration: underline');
    if (p.color && p.color.a > 0) {
        const hex = [p.color.r, p.color.g, p.color.b]
            .map((c) => c.toString(16).padStart(2, '0'))
            .join('');
        parts.push(`color: #${hex}`);
    }
    return parts.join('; ');
}
