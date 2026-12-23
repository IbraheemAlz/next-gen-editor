import { describe, expect, it } from 'vitest';
import type { StyleGalleryEntry } from '@nge/core';
import { PREVIEW_MAX_PX, PREVIEW_MIN_PX, previewCss, styleMenuModel } from './styleMenuModel';

const entry = (
    id: string,
    name: string,
    over: Partial<StyleGalleryEntry> = {},
): StyleGalleryEntry => ({
    id,
    name,
    quick: true,
    latent: false,
    is_default: false,
    ...over,
});

/* The engine's order: quick first (default leading), then "More". */
const GALLERY: StyleGalleryEntry[] = [
    entry('a', 'Normal', { is_default: true }),
    entry('Heading1', 'Heading 1'),
    entry('Title', 'Title', { latent: true }),
    entry('Quote', 'Quote', { quick: false }),
    entry('ListBullet', 'List Bullet', { quick: false }),
];

describe('styleMenuModel (issue #658)', () => {
    it('splits the engine order into the two sections without reordering', () => {
        const m = styleMenuModel(GALLERY, 'Heading1');
        expect(m.quick.map((e) => e.id)).toEqual(['a', 'Heading1', 'Title']);
        expect(m.more.map((e) => e.id)).toEqual(['Quote', 'ListBullet']);
    });

    it('marks and names the caret paragraph style by its display name', () => {
        const m = styleMenuModel(GALLERY, 'Quote');
        expect(m.activeId).toBe('Quote');
        expect(m.activeLabel).toBe('Quote');
        expect(styleMenuModel(GALLERY, 'Heading1').activeLabel).toBe('Heading 1');
    });

    it('a paragraph naming no style is in the default style (a localized id)', () => {
        const m = styleMenuModel(GALLERY, undefined);
        expect(m.activeId).toBe('a');
        expect(m.activeLabel).toBe('Normal');
    });

    it('an id the gallery does not list checks nothing and shows as written', () => {
        const m = styleMenuModel(GALLERY, 'SecretStyle');
        expect(m.activeId).toBeUndefined();
        expect(m.activeLabel).toBe('SecretStyle');
    });

    it('before the first reply the trigger reads Normal and lists nothing', () => {
        const m = styleMenuModel(undefined, undefined);
        expect(m.quick).toEqual([]);
        expect(m.more).toEqual([]);
        expect(m.activeId).toBeUndefined();
        expect(m.activeLabel).toBe('Normal');
        expect(styleMenuModel(undefined, 'Heading1').activeLabel).toBe('Heading1');
    });
});

describe('previewCss (issue #658)', () => {
    it('renders size (pt at 96/72, clamped), weight, slant, underline and colour', () => {
        const css = previewCss(
            entry('Heading1', 'Heading 1', {
                preview: {
                    font_size_pt: 12,
                    bold: true,
                    italic: true,
                    underline: true,
                    color: { r: 0x2f, g: 0x54, b: 0x96, a: 255 },
                },
            }),
        );
        expect(css).toBe(
            'font-size: 16px; font-weight: 700; font-style: italic; text-decoration: underline; color: #2f5496',
        );
    });

    it('clamps a big title and a tiny caption to the row', () => {
        const plain = { bold: false, italic: false, underline: false };
        const big = previewCss(entry('T', 'T', { preview: { ...plain, font_size_pt: 28 } }));
        expect(big).toBe(`font-size: ${PREVIEW_MAX_PX}px`);
        const tiny = previewCss(entry('C', 'C', { preview: { ...plain, font_size_pt: 6 } }));
        expect(tiny).toBe(`font-size: ${PREVIEW_MIN_PX}px`);
    });

    it('a latent built-in (no preview) and a transparent colour add nothing', () => {
        expect(previewCss(entry('Title', 'Title', { latent: true }))).toBe('');
        expect(
            previewCss(
                entry('X', 'X', {
                    preview: {
                        bold: false,
                        italic: false,
                        underline: false,
                        color: { r: 0, g: 0, b: 0, a: 0 },
                    },
                }),
            ),
        ).toBe('');
    });
});
