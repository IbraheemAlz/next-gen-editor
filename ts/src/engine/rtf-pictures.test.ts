/* Issue #806 - the shell's half of the pictures in an RTF; what is read out of
 * it: `crates/engine/src/rtf_pictures_tests.rs`. */
import { expect, it } from 'vitest';
import { namesFiles, readPictures } from './rtf-pictures';

it('knows the pictures no page can read', () => {
    for (const src of [
        '"file:///C:/Users/x/AppData/Local/Temp/clip_image002.png"',
        "'FILE:////Users/x/Library/clip_image002.png'",
        'file:///C:/clip_image002.gif',
        '"cid:image001.png@01DB"',
    ]) {
        expect(namesFiles(`<p>a<IMG width=30\nsrc=${src} v:shapes="P_1"></p>`), src).toBe(true);
    }
    for (const html of [
        '',
        '<p>file:///C:/a.png</p>',
        '<a href="file:///C:/a.png">x</a>',
        '<img src="data:image/png;base64,AAAA" alt="file:">',
        '<img src="https://example.com/file:a.png">',
    ]) {
        expect(namesFiles(html), html).toBe(false);
    }
});

it('reads a text of a million characters once', () => {
    const begins = performance.now();
    for (const html of [
        '<img '.repeat(200_000),
        `<img src=${' '.repeat(1_000_000)}`,
        `<img${' src='.repeat(200_000)}`,
    ]) {
        expect(namesFiles(html)).toBe(false);
    }
    /* A few milliseconds; once for each beginning, that was minutes. */
    expect(performance.now() - begins).toBeLessThan(2_000);
});

it('hands the text over in pieces', () => {
    const fed: number[] = [];
    let text = '';
    const reader = {
        feed: (piece: Uint8Array) => {
            fed.push(piece.length);
            text += new TextDecoder().decode(piece.subarray(0, 4));
        },
        pictures: (html: string) => [{ name: html, bytes: new Uint8Array(1) }],
    };
    const MIB = 1024 * 1024;
    const rtf = `{\\rt${'x'.repeat(MIB - 4)}next${'x'.repeat(MIB)}`;
    expect(readPictures(reader, rtf, 'html')).toEqual([{ name: 'html', bytes: new Uint8Array(1) }]);
    expect(fed).toEqual([MIB, MIB, 4]);
    expect(text).toBe('{\\rtnextxxxx');
});
