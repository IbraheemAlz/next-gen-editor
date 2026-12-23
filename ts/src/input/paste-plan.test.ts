/* Issues #613 / #616 — the paste plan: which flavour of the clipboard a
 * paste inserts, and when a clipboard picture is refused instead. */
import { describe, expect, it } from 'vitest';
import { MAX_CLIPBOARD_MEDIA_BYTES } from '@nge/core/paste-notes';
import {
    htmlCarriesPictureData,
    htmlVisibleText,
    isPasteImageType,
    planPaste,
    type PasteFlavours,
} from './paste-plan';

const png = (size = 1000) => ({ type: 'image/png', size });
const flavours = (f: Partial<PasteFlavours>): PasteFlavours => ({
    html: '',
    plain: '',
    images: [],
    ...f,
});

describe('planPaste (#613)', () => {
    it('an image-only clipboard (a screenshot) pastes its picture', () => {
        expect(planPaste(flavours({ images: [png()] }))).toEqual({ kind: 'image', index: 0 });
    });

    it("a browser's Copy image (an https <img> + the bytes) pastes the bytes", () => {
        const html = '<meta charset="utf-8"><img src="https://example.com/cat.png" alt="cat">';
        expect(planPaste(flavours({ html, images: [png()] }))).toEqual({
            kind: 'image',
            index: 0,
        });
    });

    it("a lone picture copied from Word (file:// <img> + the bytes) pastes the bytes", () => {
        const html =
            '<html><head><style>p.MsoNormal{margin:0}</style></head><body><!--StartFragment-->' +
            '<p class=MsoNormal><![if !vml]><img width=20 height=20 src="file:///C:/x/clip_image001.png"><![endif]>' +
            '<o:p>&nbsp;</o:p></p><!--EndFragment--></body></html>';
        expect(planPaste(flavours({ html, images: [png()] })).kind).toBe('image');
    });

    it('our own picture copy (a data: <img>) pastes as HTML, keeping size and media', () => {
        const html = '<p><img src="data:image/png;base64,iVBORw0KGgo=" data-width-emu="9525"></p>';
        expect(planPaste(flavours({ html, images: [png()] }))).toEqual({ kind: 'html', html });
    });

    it('text next to a picture wins: the picture is not the content', () => {
        expect(planPaste(flavours({ plain: 'a table', images: [png()] }))).toEqual({
            kind: 'plain',
            text: 'a table',
        });
        const html = '<table><tr><td>cell</td></tr></table>';
        expect(planPaste(flavours({ html, images: [png()] }))).toEqual({ kind: 'html', html });
    });

    it('takes the first picture the editor can insert', () => {
        const images = [{ type: 'image/bmp', size: 10 }, { type: 'image/jpeg', size: 10 }];
        expect(planPaste(flavours({ images }))).toEqual({ kind: 'image', index: 1 });
    });

    it('refuses a picture over the clipboard budget or in another format (#616)', () => {
        expect(planPaste(flavours({ images: [png(MAX_CLIPBOARD_MEDIA_BYTES + 1)] }))).toEqual({
            kind: 'refuse-image',
            reason: 'TOO_LARGE',
        });
        expect(planPaste(flavours({ images: [png(MAX_CLIPBOARD_MEDIA_BYTES)] })).kind).toBe(
            'image',
        );
        expect(planPaste(flavours({ images: [{ type: 'image/tiff', size: 10 }] }))).toEqual({
            kind: 'refuse-image',
            reason: 'UNSUPPORTED_FORMAT',
        });
    });

    it('HTML before plain text; nothing at all is nothing', () => {
        expect(planPaste(flavours({ html: '<b>x</b>', plain: 'x' }))).toEqual({
            kind: 'html',
            html: '<b>x</b>',
        });
        expect(planPaste(flavours({ plain: 'x' }))).toEqual({ kind: 'plain', text: 'x' });
        expect(planPaste(flavours({}))).toEqual({ kind: 'none' });
    });

    it('Paste Special: Unformatted Text takes the plain text only', () => {
        expect(planPaste(flavours({ html: '<b>x</b>', plain: 'x', images: [png()] }), true)).toEqual({
            kind: 'plain',
            text: 'x',
        });
        expect(planPaste(flavours({ images: [png()] }), true)).toEqual({ kind: 'none' });
    });
});

describe('paste-plan helpers', () => {
    it('reads the visible text of a fragment', () => {
        expect(htmlVisibleText('<html><head><title>t</title><style>p{}</style></head><body><p>&nbsp;</p></body></html>')).toBe('');
        expect(htmlVisibleText('<!--x--><p>hi</p>')).toBe('hi');
        expect(htmlVisibleText('<![if !supportLists]>1.<![endif]>')).toBe('1.');
    });

    it('tells a data: picture from a URL one', () => {
        expect(htmlCarriesPictureData('<img alt="" src = "data:image/png;base64,AA">')).toBe(true);
        expect(htmlCarriesPictureData("<IMG SRC='data:image/gif;base64,AA'>")).toBe(true);
        expect(htmlCarriesPictureData('<img src="https://x/a.png">')).toBe(false);
    });

    it('accepts the formats every browser decodes', () => {
        for (const t of ['image/png', 'IMAGE/JPEG', 'image/jpg', 'image/gif', 'image/webp']) {
            expect(isPasteImageType(t)).toBe(true);
        }
        for (const t of ['image/bmp', 'image/tiff', 'image/svg+xml', '', 'text/plain']) {
            expect(isPasteImageType(t)).toBe(false);
        }
    });
});
