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

    it('says which two styles the text is in, whichever of them it names', () => {
        const character = [
            entry('df', 'Default Paragraph Font', { is_default: true }),
            entry('Emphasis', 'Emphasis'),
        ];
        const labels = (paragraph?: string, own?: string) => {
            const m = styleMenuModel(GALLERY, paragraph, character, own);
            return [m.paragraphLabel, m.characterLabel];
        };
        expect(labels()).toEqual(['Normal', 'Default Paragraph Font']);
        expect(labels('Heading1', 'Emphasis')).toEqual(['Heading 1', 'Emphasis']);
        expect(labels('Secret', 'Unknown')).toEqual(['Secret', 'Unknown']);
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

describe('styleMenuModel: character styles (issue #801)', () => {
    const CHARACTER: StyleGalleryEntry[] = [
        entry('DefaultParagraphFont', 'Default Paragraph Font', { is_default: true, quick: false }),
        entry('Emphasis', 'Emphasis', { latent: true }),
        entry('Code', 'Code', { quick: false }),
    ];
    const LINKED = [
        ...GALLERY.filter((e) => e.id !== 'Heading1'),
        entry('Heading1', 'Heading 1', { character_half: 'Heading1Char' }),
    ];

    it('lists them apart, in the engine order', () => {
        const m = styleMenuModel(GALLERY, undefined, CHARACTER, undefined);
        expect(m.character.map((e) => e.id)).toEqual(['DefaultParagraphFont', 'Emphasis', 'Code']);
        expect(m.quick.map((e) => e.id)).toEqual(['a', 'Heading1', 'Title']);
        /* Text in none: the paragraph's style is what the trigger names. */
        expect(m.activeCharacterId).toBeUndefined();
        expect([m.activeKind, m.activeLabel]).toEqual(['paragraph', 'Normal']);
    });

    it('text in one shows it in front of its paragraph style', () => {
        const m = styleMenuModel(GALLERY, 'Quote', CHARACTER, 'Emphasis');
        expect([m.activeKind, m.activeLabel]).toEqual(['character', 'Emphasis']);
        expect([m.activeId, m.activeCharacterId]).toEqual(['Quote', 'Emphasis']);
        expect(m.outdated).toBe(false);
    });

    it('text in the character half of a linked style is in that style', () => {
        const m = styleMenuModel(LINKED, 'Quote', CHARACTER, 'Heading1Char');
        expect([m.activeKind, m.activeLabel]).toEqual(['paragraph', 'Heading 1']);
        expect([m.activeId, m.activeCharacterId]).toEqual(['Heading1', undefined]);
        expect(m.outdated).toBe(false);
    });

    it('a style neither list names shows as written and asks for a newer list', () => {
        const m = styleMenuModel(GALLERY, 'Quote', CHARACTER, 'Heading1Char');
        expect([m.activeKind, m.activeLabel]).toEqual(['character', 'Heading1Char']);
        expect([m.activeCharacterId, m.outdated]).toEqual([undefined, true]);
        expect(styleMenuModel(GALLERY, 'New', CHARACTER, undefined).outdated).toBe(true);
        expect(styleMenuModel(undefined, 'New', undefined, 'Emphasis').outdated).toBe(false);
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
            'font-size: 16px; font-weight: 700; font-style: italic; text-decoration: underline; --nge-styles-color: #2f5496',
        );
    });

    it('renders lines through the text and capitals (issue #801)', () => {
        const plain = { bold: false, italic: false };
        const css = (over: object) =>
            previewCss(entry('X', 'X', { preview: { ...plain, ...over } }));
        expect(css({ strike: true })).toBe('text-decoration: line-through');
        expect(css({ underline: true, strike: true })).toBe(
            'text-decoration: underline line-through',
        );
        expect(css({ small_caps: true })).toBe('font-variant-caps: small-caps');
        expect(css({ caps: true, small_caps: true })).toBe('text-transform: uppercase');
    });

    it('clamps a big title and a tiny caption to the row', () => {
        const plain = { bold: false, italic: false, underline: false };
        const big = previewCss(entry('T', 'T', { preview: { ...plain, font_size_pt: 28 } }));
        expect(big).toBe(`font-size: ${PREVIEW_MAX_PX}px`);
        const tiny = previewCss(entry('C', 'C', { preview: { ...plain, font_size_pt: 6 } }));
        expect(tiny).toBe(`font-size: ${PREVIEW_MIN_PX}px`);
    });

    it('an entry without a preview and a transparent colour add nothing', () => {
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
