/* Issue #837 - the names of pictures in the HTML of a copy. */
import { describe, expect, it } from 'vitest';
import {
    changeNamed,
    mediaFingerprint,
    nameCopy,
    namedPictures,
    withBytes,
    withKey,
} from './large-copy';

const COPY = '0f8fad5b-d9cb-469f-a165-70867728950e';
/** As the engine writes a picture it had no room for. */
const LARGE =
    '<img src="" data-rel-id="nge_img_2" data-nge-media="too-large" ' +
    'data-nge-media-fp="a2363e9fc3ce9450" data-width-emu="1524000" width="160" height="100">';
const SMALL = '<img src="data:image/png;base64,AAAA" data-rel-id="nge_img_1" width="10" height="10">';

describe('the pictures a copy only names', () => {
    it('get the name of the copy; all else stays as it was', () => {
        const html = nameCopy(`<p>a${SMALL}b${LARGE}c</p>`, COPY);
        expect(html).toBe(
            `<p>a${SMALL}b<img data-nge-media-copy="${COPY}"${LARGE.slice('<img'.length)}c</p>`,
        );
        expect(namedPictures(html)).toEqual([
            { copy: COPY, key: 'nge_img_2', fingerprint: 'a2363e9fc3ce9450' },
        ]);
        expect(nameCopy(`<p>${SMALL}</p>`, COPY)).toBe(`<p>${SMALL}</p>`);
    });

    it('are read in their order, by the key of the file they stand for', () => {
        const moved = LARGE.replace('data-rel-id', 'data-media-key="word/media/a&amp;b.png" data-rel-id');
        expect(namedPictures(moved + LARGE).map((p) => p.key)).toEqual([
            'word/media/a&b.png',
            'nge_img_2',
        ]);
        expect(namedPictures(LARGE)[0]!.copy).toBe('');
    });

    it('are found behind a value with a > in it, and nowhere in the text', () => {
        const odd = LARGE.replace('width=', 'alt="a > b" data-nge-decorative=\'x>"\' width=');
        expect(namedPictures(`<p>${odd}</p>`)).toHaveLength(1);
        expect(changeNamed(`<p>${odd}!</p>`, () => '')).toBe('<p>!</p>');
        const said = '<p>data-nge-media="too-large" <b title="<img">x</b></p>';
        expect(namedPictures(said)).toEqual([]);
        expect(nameCopy(said, COPY)).toBe(said);
    });

    it('stop where the HTML is cut off', () => {
        const cut = `${LARGE}<img data-nge-media="too-large" alt="never closed>`;
        expect(namedPictures(cut)).toHaveLength(1);
        expect(changeNamed(cut, (tag) => tag)).toBe(cut);
    });

    it('take no name but one a copy gives', () => {
        const from = (name: string): string =>
            namedPictures(LARGE.replace('<img', `<img data-nge-media-copy="${name}"`))[0]!.copy;
        expect(from(COPY)).toBe(COPY);
        expect(from('x'.repeat(36))).toBe('');
        expect(from(`${COPY}0`)).toBe('');
    });
});

describe('the tag of a picture that comes along after all', () => {
    it('carries its bytes in place of the address the browser made of it', () => {
        const bytes = new Uint8Array(50_000).map((_, i) => i * 7);
        const tag = LARGE.replace('src=""', 'src="http://localhost:5397/"');
        const html = withBytes(tag, 'image/png', bytes);
        expect(html.match(/src=/g)).toHaveLength(1);
        const [, base64, rest] = /^<img src="data:image\/png;base64,([^"]*)"(.*)$/.exec(html)!;
        expect(Buffer.from(base64!, 'base64').equals(Buffer.from(bytes))).toBe(true);
        expect(rest).toBe(LARGE.slice('<img src=""'.length));
    });

    it('names the picture by its key in the document pasted into', () => {
        const tag = LARGE.replace('data-rel-id', 'data-media-key="word/media/a.png" data-rel-id');
        expect(withKey(tag, 'a"$&<b')).toBe(
            LARGE.replace('nge_img_2', () => 'a&#34;$&#38;&#60;b'),
        );
    });
});

describe('mediaFingerprint', () => {
    it('is the number the engine writes', () => {
        const ramp = (n: number): Uint8Array => new Uint8Array(n).map((_, i) => i % 251);
        expect(mediaFingerprint(new Uint8Array(0))).toBe('af63bd4c8601b7df');
        expect(mediaFingerprint(new Uint8Array([7]))).toBe('d0a0361867245662');
        expect(mediaFingerprint(ramp(300))).toBe('226f3617e131d3aa');
        expect(mediaFingerprint(ramp(100_000))).toBe('b0eeb8cbd8fb3f59');
    });
});
