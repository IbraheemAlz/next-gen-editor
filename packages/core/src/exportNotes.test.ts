/* Issue #190 - wording of what a PDF export left out
 * (`lastExportNotes()`), and the reactive signal itself, fed by
 * `PDF_EXPORTED`. The signal half drives `createEditorState` against a
 * scripted engine handle (`useEngine` mocked: `EngineProvider.tsx` is JSX the
 * node-side vitest does not compile). */
import { createRoot } from 'solid-js';
import { describe, expect, it, vi } from 'vitest';
import type { Event, ExportNote, ExportNoteKind } from './types';
import { describeExportNote, exportNotices, isMissingFromExport } from './exportNotes';

const note = (kind: ExportNoteKind, count: number, formats?: string[]): ExportNote => ({
    kind,
    count,
    ...(formats ? { formats } : {}),
});

const ALL_KINDS: ExportNoteKind[] = [
    'PictureDataMissing',
    'PictureFormatUnsupported',
    'PictureEncodingUnsupported',
    'PictureDamaged',
    'PictureTooLarge',
    'PictureBudgetSpent',
    'TextFontMissing',
    'TextNotDrawable',
    'TextNotPlaceable',
    'FontNotEmbeddable',
    'TransparencyFlattened',
    'PictureWithoutAltText',
    'WrittenUnpacked',
];

describe('describeExportNote (#190)', () => {
    it('words a picture in singular and plural, with the formats it was in', () => {
        expect(describeExportNote(note('PictureFormatUnsupported', 1, ['EMF']))).toBe(
            '1 picture is in a format a PDF cannot carry (EMF).',
        );
        expect(describeExportNote(note('PictureFormatUnsupported', 3, ['EMF', 'SVG']))).toBe(
            '3 pictures are in a format a PDF cannot carry (EMF, SVG).',
        );
        expect(describeExportNote(note('PictureFormatUnsupported', 2))).toBe(
            '2 pictures are in a format a PDF cannot carry.',
        );
        expect(describeExportNote(note('PictureDamaged', 1))).toBe(
            '1 picture is damaged and could not be read.',
        );
    });

    it('words text by the number of characters', () => {
        expect(describeExportNote(note('TextNotDrawable', 1))).toBe(
            '1 character is in none of the fonts that are loaded.',
        );
        expect(describeExportNote(note('TextNotDrawable', 12))).toBe(
            '12 characters are in none of the fonts that are loaded.',
        );
        expect(
            describeExportNote({
                ...note('TextNotDrawable', 3),
                characters: ['\u{1F600}', '\u2714'],
            }),
        ).toBe('3 characters are in none of the fonts that are loaded: \u{1F600} \u2714');
    });

    it('has a sentence of its own for every kind', () => {
        const lines = ALL_KINDS.map((k) => describeExportNote(note(k, 2)));
        expect(new Set(lines).size).toBe(ALL_KINDS.length);
        for (const l of lines) expect(l.endsWith('.')).toBe(true);
    });
});

describe('exportNotices (#190)', () => {
    it('a complete PDF warrants no notice', () => {
        expect(exportNotices([])).toEqual([]);
        expect(exportNotices([note('PictureDamaged', 0)])).toEqual([]);
        /* The file is only larger: every page is complete. */
        expect(exportNotices([note('WrittenUnpacked', 1)])).toEqual([]);
        expect(isMissingFromExport(note('WrittenUnpacked', 1))).toBe(false);
    });

    it('is ONE export-notes notice with one line per kind', () => {
        const notes = [
            note('PictureFormatUnsupported', 2, ['EMF']),
            note('TextNotDrawable', 4),
            note('WrittenUnpacked', 1),
        ];
        const [n, ...rest] = exportNotices(notes);
        expect(rest).toEqual([]);
        expect(n?.kind).toBe('export-notes');
        expect(n?.title).toBe('Some of the document is missing from the PDF');
        expect(n?.lines).toEqual([
            '2 pictures are in a format a PDF cannot carry (EMF).',
            '4 characters are in none of the fonts that are loaded.',
        ]);
        expect(n?.action).toContain('PNG or JPEG');
    });

    it('advises on the text when only text is missing', () => {
        const [n] = exportNotices([note('TextFontMissing', 1)]);
        expect(n?.action).toContain('another font');
        expect(n?.action).not.toContain('PNG');
    });

    it('names a kind of PDF that is in the Export menu (#1021)', () => {
        const [n] = exportNotices([note('TransparencyFlattened', 2)]);
        expect(n?.action).toContain('Export as PDF/A-2u to keep it.');
    });

    it('says which text is in another font, and that nothing is missing (#1307)', () => {
        const fonts = { ...note('FontNotEmbeddable', 2), fonts: ['House', 'Yard'] };
        const [n] = exportNotices([fonts, note('PictureWithoutAltText', 1)]);
        expect(n?.title).toBe('The PDF shows some text in another font');
        expect(n?.lines?.[0]).toContain('Text in “House” and “Yard” is in other fonts');
        expect(n?.lines).toHaveLength(2);
        const [both] = exportNotices([fonts, note('PictureDamaged', 1)]);
        expect(both?.title).toContain('missing');
    });

    it('does not say that something is missing when the pictures only lack a description', () => {
        const [n] = exportNotices([note('PictureWithoutAltText', 3)]);
        expect(n?.title).toBe('The PDF has pictures without a description');
        expect(n?.title).not.toContain('missing');
        expect(n?.lines).toHaveLength(1);
        /* With something really missing the first title wins; both lines stay. */
        const [both] = exportNotices([
            note('PictureWithoutAltText', 1),
            note('PictureDamaged', 1),
        ]);
        expect(both?.title).toContain('missing');
        expect(both?.lines).toHaveLength(2);
    });
});

/* ---- createEditorState().lastExportNotes() ----------------------------- */

const listeners: Array<(e: Event) => void> = [];
const recoveryListeners: Array<(r: { cause?: string }) => void> = [];
const fakeEngine = {
    renderer: 'canvas2d',
    subscribe(fn: (e: Event) => void): () => void {
        listeners.push(fn);
        return () => {};
    },
    onRecovery(fn: (r: { cause?: string }) => void): () => void {
        recoveryListeners.push(fn);
        return () => {};
    },
};
vi.mock('./EngineProvider', () => ({ useEngine: () => fakeEngine }));

function send(evt: unknown): void {
    for (const l of [...listeners]) l(evt as Event);
}

const exported = (notes?: ExportNote[]): unknown => ({
    type: 'PDF_EXPORTED',
    bytes: new Uint8Array(),
    pages: 1,
    ...(notes ? { notes } : {}),
});

describe('createEditorState().lastExportNotes() (#190)', () => {
    it('mirrors the last export and forgets it with the document', async () => {
        const { createEditorState, clearOpenWarnings } = await import('./createEditorState');
        createRoot((dispose) => {
            const state = createEditorState();
            expect(state.lastExportNotes()).toEqual([]);
            const damaged = [note('PictureDamaged', 1)];
            send(exported(damaged));
            const first = state.lastExportNotes();
            expect(first).toEqual(damaged);
            /* The same report again is a NEW array: a dismissed notice comes
               back for the next incomplete export. */
            send(exported(damaged));
            expect(state.lastExportNotes()).not.toBe(first);
            /* A complete export clears it; the wire skips an empty list. */
            send(exported());
            expect(state.lastExportNotes()).toEqual([]);

            send(exported(damaged));
            send({ type: 'DOCUMENT_LOADED', paragraph_count: 1 });
            expect(state.lastExportNotes()).toEqual([]);

            send(exported(damaged));
            clearOpenWarnings(fakeEngine as never);
            expect(state.lastExportNotes()).toEqual([]);

            send(exported(damaged));
            for (const l of recoveryListeners) l({ cause: 'trap' });
            expect(state.lastExportNotes()).toEqual(damaged);
            for (const l of recoveryListeners) l({ cause: 'session-restore' });
            expect(state.lastExportNotes()).toEqual([]);
            dispose();
        });
    });
});
