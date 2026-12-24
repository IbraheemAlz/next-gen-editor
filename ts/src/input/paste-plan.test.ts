/* Issues #613 / #616 — the paste plan: which flavour of the clipboard a
 * paste inserts, and when a clipboard picture is refused instead. */
import { describe, expect, it } from 'vitest';
import { MAX_PICTURE_BYTES } from '@nge/core/picture-files';
import {
    htmlCarriesPictureData,
    htmlVisibleText,
    isPasteImageType,
    MAX_PASTE_CHARS,
    MAX_PASTE_PIECES,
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

    it('takes every file copied in the file manager, one of a picture in two formats (#1179)', () => {
        const named = (...names: string[]) =>
            planPaste(flavours({ images: names.map((name) => ({ ...png(), name })) }));
        expect(named('IMG_1.jpg', 'IMG_2.jpg')).toEqual({ kind: 'image-files' });
        expect(named('IMG_1.jpg', 'IMG_1.png')).toEqual({ kind: 'image-files' });
        expect(named('image.png', 'image.jpeg')).toEqual({ kind: 'image', index: 0 });
        expect(named('IMG_1.jpg')).toEqual({ kind: 'image', index: 0 });
    });

    it('refuses a picture larger than the engine takes or in another format (#616)', () => {
        expect(planPaste(flavours({ images: [png(MAX_PICTURE_BYTES + 1)] }))).toEqual({
            kind: 'refuse-image',
            reason: 'TOO_LARGE',
        });
        expect(planPaste(flavours({ images: [png(MAX_PICTURE_BYTES)] })).kind).toBe('image');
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
        expect(htmlVisibleText('<STYLE>a</style >b<script>c</script><p>d')).toBe('bd');
        /* What has no end stays, as far as it is no tag. */
        expect(htmlVisibleText('<!--x--><p>1</p><!--y')).toBe('1<!--y');
        expect(htmlVisibleText('<style>a<style>b')).toBe('ab');
    });

    it('reads it once, not once for each beginning without an end (#653)', () => {
        const start = process.threadCpuUsage();
        for (const begun of ['<', '<!--', '<![', '<head>', '<xml></xml ', '<img ', '<img src=']) {
            const html = begun.repeat(100_000);
            htmlVisibleText(html);
            expect(htmlCarriesPictureData(html)).toBe(false);
        }
        /* Linear: some milliseconds. Read to the end from each: 10 s and more. Its own
           work, not the clock: that also shows what else the machine is doing. */
        expect(process.threadCpuUsage(start).user / 1000).toBeLessThan(1000);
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

describe('one paste holds so much and no more (#653)', () => {
    const paragraphs = (n: number) => '<P>a'.repeat(n);
    const lines = (n: number) => 'a\r\n'.repeat(n);

    it('counts what can become a paragraph: opening tags, lines', () => {
        const html = `${paragraphs(MAX_PASTE_PIECES)}</p></b> 1 < 2`;
        expect(planPaste(flavours({ html }))).toEqual({ kind: 'html', html });
        const plain = lines(MAX_PASTE_PIECES);
        expect(planPaste(flavours({ plain }))).toEqual({ kind: 'plain', text: plain });
        expect(planPaste(flavours({ plain: lines(MAX_PASTE_PIECES + 1) })).kind).toBe('too-much');
    });

    it('brings the text alone when only the HTML is too much', () => {
        const html = paragraphs(MAX_PASTE_PIECES + 1);
        expect(planPaste(flavours({ html, plain: 'a' }))).toEqual({
            kind: 'plain',
            text: 'a',
            unformatted: true,
        });
        expect(planPaste(flavours({ html }))).toEqual({ kind: 'too-much' });
        expect(planPaste(flavours({ html, plain: lines(MAX_PASTE_PIECES + 1) })).kind).toBe('too-much');
    });

    it('and the length, whatever it is made of', () => {
        const long = 'x'.repeat(MAX_PASTE_CHARS + 1);
        expect(planPaste(flavours({ html: `<p>${long}` })).kind).toBe('too-much');
        expect(planPaste(flavours({ plain: long }), true).kind).toBe('too-much');
        expect(planPaste(flavours({ plain: long.slice(1) }), true).kind).toBe('plain');
    });
});
