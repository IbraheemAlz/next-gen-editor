/**
 * Issue #658 — what the style menu (`StylesDropdown`) shows, as a pure
 * function of the engine's gallery (`Event::StyleGallery`, already filtered,
 * ordered and named by `engine::DocumentTree::style_gallery` /
 * `character_gallery`) and the styles at the caret (`SelectionChanged`'s
 * `paragraph_style_id` and, issue #801, `character_style_id`).
 * No ordering or filtering happens here — only the split into the
 * sections, which rows are the active ones and how a row previews.
 *
 * DOM-free so it is unit-tested (`styleMenuModel.test.ts`).
 */
import type { StyleGalleryEntry } from '@nge/core';

export interface StyleMenuModel {
    /** The Quick Styles section, in the engine's order. */
    readonly quick: readonly StyleGalleryEntry[];
    /** Everything else ("More styles"), in the engine's order. */
    readonly more: readonly StyleGalleryEntry[];
    /** Issue #801 — the character styles, in the engine's order: the
     *  default one, which takes the text out of the others, first. */
    readonly character: readonly StyleGalleryEntry[];
    /** The id the menu marks checked: the caret paragraph's style, else
     *  (a paragraph naming none) the default paragraph style. Text in the
     *  character half of a linked style (Heading 1 on a few words) is in
     *  that style. */
    readonly activeId: string | undefined;
    /** The character style marked checked: the text's, if it is in one. */
    readonly activeCharacterId: string | undefined;
    /** Which kind of style `activeLabel` names: a character style shows in
     *  front of the paragraph's, as in Word's style box. */
    readonly activeKind: 'paragraph' | 'character';
    /** The trigger's label: the active style's display name; an id the
     *  gallery does not list (a hidden style, a dangling id) as written. */
    readonly activeLabel: string;
    /** The names of both styles the text is in (issue #1298): what a style
     *  made from it is based on. */
    readonly paragraphLabel: string;
    readonly characterLabel: string;
    /** A style at the caret is in neither list: they are older than it. */
    readonly outdated: boolean;
}

/** The labels shown before the first gallery reply arrives. */
const FALLBACK_LABEL = 'Normal';
const FALLBACK_CHARACTER_LABEL = 'Default Paragraph Font';

export function styleMenuModel(
    gallery: readonly StyleGalleryEntry[] | undefined,
    paragraphStyleId: string | undefined,
    characterGallery?: readonly StyleGalleryEntry[],
    characterStyleId?: string,
): StyleMenuModel {
    const rows = gallery ?? [];
    const character = characterGallery ?? [];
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
    const linked = characterStyleId !== undefined
        ? rows.find((e) => e.character_half === characterStyleId)
        : undefined;
    const inCharacter = characterStyleId !== undefined && linked === undefined
        ? { id: characterStyleId, row: character.find((e) => e.id === characterStyleId) }
        : undefined;
    const its = named ?? (paragraphStyleId === undefined ? fallback : undefined);
    const paragraph = linked ?? its;
    const characterLabel = inCharacter !== undefined
        ? inCharacter.row?.name ?? inCharacter.id
        : undefined;
    return {
        quick,
        more,
        character,
        activeId: paragraph?.id,
        activeCharacterId: inCharacter?.row?.id,
        activeKind: inCharacter !== undefined ? 'character' : 'paragraph',
        activeLabel: characterLabel ?? paragraph?.name ?? paragraphStyleId ?? FALLBACK_LABEL,
        paragraphLabel: its?.name ?? paragraphStyleId ?? FALLBACK_LABEL,
        characterLabel: characterLabel
            ?? linked?.name
            ?? character.find((e) => e.is_default)?.name
            ?? FALLBACK_CHARACTER_LABEL,
        outdated: gallery !== undefined
            && ((paragraphStyleId !== undefined && named === undefined)
                || (inCharacter !== undefined && inCharacter.row === undefined)),
    };
}

/** Word's gallery shows each style in its own look, the size kept to what
 *  a menu row can hold. CSS px bounds of a preview's font size. */
export const PREVIEW_MIN_PX = 11;
export const PREVIEW_MAX_PX = 20;

/** The inline CSS of a row's label: the style's size (points at 96 / 72
 *  CSS px, clamped to the row), weight, slant, lines, capitals and colour;
 *  empty for an entry without a preview. */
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
    const lines = [p.underline && 'underline', p.strike && 'line-through'].filter(Boolean);
    if (lines.length > 0) parts.push(`text-decoration: ${lines.join(' ')}`);
    if (p.caps) parts.push('text-transform: uppercase');
    else if (p.small_caps) parts.push('font-variant-caps: small-caps');
    if (p.color && p.color.a > 0) {
        const hex = [p.color.r, p.color.g, p.color.b]
            .map((c) => c.toString(16).padStart(2, '0'))
            .join('');
        parts.push(`--nge-styles-color: #${hex}`);
    }
    return parts.join('; ');
}
