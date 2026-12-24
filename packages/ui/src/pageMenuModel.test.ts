import { describe, expect, it } from 'vitest';
import { noteKind, pageMenu, type PagePlace } from './pageMenuModel';

const rows = (at: PagePlace) => pageMenu(at).map((group) => group.join(' '));
const CLIPBOARD = 'cut copy paste paste-text';

describe('pageMenu', () => {
    it('on plain text: the clipboard and the text', () => {
        expect(rows({})).toEqual([CLIPBOARD, 'font link comment']);
    });

    it('on a link: that link instead of a new one', () => {
        expect(rows({ link: 'link' })).toEqual([
            CLIPBOARD,
            'font comment',
            'open-link edit-link remove-link copy-address',
        ]);
        expect(rows({ link: 'reference', field: 'other' })).toEqual([
            CLIPBOARD,
            'font comment',
            'open-link',
            'update-fields field-codes',
        ]);
    });

    it('on an object: what can be done to it, and nothing about the text around it', () => {
        const around = { numbered: true, table: true, field: 'other' } as const;
        expect(rows({ object: 'picture', ...around })).toEqual([
            CLIPBOARD,
            'link comment',
            'wrap alt-text size crop',
        ]);
        expect(rows({ object: 'drawing' })[2]).toBe('wrap alt-text size');
        /* A picture, and the frame of one that is only linked (#1237). */
        expect(rows({ object: 'picture', replace: true })[2]).toBe(
            'change-picture wrap alt-text size crop',
        );
        expect(rows({ object: 'drawing', replace: true })[2]).toBe(
            'change-picture wrap alt-text size',
        );
        expect(rows({ object: 'line' })).toEqual([CLIPBOARD, 'comment', 'size']);
        expect(rows({ story: 'TextBox' })[2]).toBe('wrap alt-text size');
        expect(rows({ story: 'TextBox', object: 'picture' }).slice(2)).toEqual([
            'wrap alt-text size crop',
            'close-story',
        ]);
    });

    it('everything a place has, the table last', () => {
        const at = { change: true, numbered: true, field: 'contents', table: true } as const;
        expect(rows(at).slice(2)).toEqual([
            'accept reject',
            'restart-list continue-list',
            'update-contents',
            'table',
        ]);
    });

    it('goes into the note of a reference, the band under the pointer, and out of the part one is in', () => {
        expect(rows({ note: 'Endnote', table: true }).slice(2)).toEqual([
            'go-to-note convert-note',
            'table',
        ]);
        expect(rows({ band: 'Header' }).at(-1)).toBe('edit-band');
        expect(rows({ band: 'Header', story: 'Header' }).at(-1)).toBe('close-story');
        expect(rows({ band: 'Footer', story: 'Header' }).at(-1)).toBe('edit-band close-story');
        expect(rows({ story: 'Footnote', object: 'picture' }).at(-1)).toBe('close-story');
        expect(rows({ story: 'Footnote' }).at(-1)).toBe('convert-note close-story');
    });

    it('knows the kind of the note one is at or in', () => {
        expect(noteKind({ note: 'Endnote' })).toBe('Endnote');
        expect(noteKind({ story: 'Footnote' })).toBe('Footnote');
        expect(noteKind({ story: 'Header' })).toBeUndefined();
    });
});
