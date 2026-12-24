/* Issue #837 - the pictures a copy has no room for on the clipboard.
 *
 * A copy carries at most 16 MiB of pictures (`MAX_CLIPBOARD_MEDIA_BYTES`). Of
 * the others its HTML has only the names: `<img data-rel-id="<key>"
 * data-nge-media="too-large" data-nge-media-fp="<fingerprint>">`. This browser
 * keeps them beside the clipboard (`copy-store.ts`), and here every such tag
 * gets the name of the copy, by which the paste in another tab finds them
 * (`large-paste.ts`).
 *
 * Nothing but strings: the page names the pictures, the worker keeps them and
 * puts them back. */
import type { Command } from './types';

const TOO_LARGE = 'data-nge-media="too-large"';
const COPY = 'data-nge-media-copy';

/** A picture the HTML only names. */
export interface NamedPicture {
    /** The copy it came with; `''`: nobody kept it. */
    copy: string;
    /** Its key in the document it was copied from. */
    key: string;
    /** What its bytes are like (`mediaFingerprint`). */
    fingerprint: string;
}

/** `html` with every picture it only names as `change` writes it. */
export function changeNamed(
    html: string,
    change: (tag: string, picture: NamedPicture) => string,
): string {
    if (!html.includes(TOO_LARGE)) return html;
    const out: string[] = [];
    let done = 0;
    for (let at = html.indexOf('<img'); at >= 0; at = html.indexOf('<img', at + 4)) {
        const end = tagEnd(html, at);
        if (end < 0) break;
        const tag = html.slice(at, end);
        if (tag.includes(TOO_LARGE)) {
            out.push(html.slice(done, at), change(tag, pictureOf(tag)));
            done = end;
        }
        at = end - 4;
    }
    out.push(html.slice(done));
    return out.join('');
}

/** The pictures `html` only names, in its order. */
export function namedPictures(html: string): NamedPicture[] {
    const found: NamedPicture[] = [];
    changeNamed(html, (tag, picture) => {
        found.push(picture);
        return tag;
    });
    return found;
}

/** A paste the worker carries out in steps of its own (`large-paste.ts`), with
 *  pictures that `cmd` only names: the event log gets those steps. */
export function namesPictures(cmd: Command): cmd is Extract<Command, { type: 'PASTE_HTML' }> {
    return cmd.type === 'PASTE_HTML' && namedPictures(cmd.html).length > 0;
}

/** `html` on its way to the clipboard as the copy `copy`. */
export function nameCopy(html: string, copy: string): string {
    return changeNamed(html, (tag) => tag.replace('<img', `<img ${COPY}="${copy}"`));
}

/** The tag of a picture that travels in it after all. */
export function withBytes(tag: string, type: string, bytes: Uint8Array): string {
    const rest = tag.replace(/\ssrc="[^"]*"/, '').slice('<img'.length);
    return `<img src="data:${type};base64,${base64(bytes)}"${rest}`;
}

/** The tag of a picture the document pasted into has as `key`. */
export function withKey(tag: string, key: string): string {
    const escaped = key.replace(/[&"<>]/g, (c) => `&#${c.charCodeAt(0)};`);
    return tag
        .replace(/\sdata-media-key="[^"]*"/, '')
        .replace(/\sdata-rel-id="[^"]*"/, () => ` data-rel-id="${escaped}"`);
}

/** Where the tag that starts at `from` ends: a `>` may stand in a value. */
function tagEnd(html: string, from: number): number {
    const sign = /["'>]/g;
    sign.lastIndex = from;
    for (let m = sign.exec(html); m; m = sign.exec(html)) {
        if (m[0] === '>') return m.index + 1;
        const close = html.indexOf(m[0], m.index + 1);
        if (close < 0) return -1;
        sign.lastIndex = close + 1;
    }
    return -1;
}

/** Any page can put HTML on the clipboard: only what looks like a name is one. */
const NAME = /^[0-9a-f-]{36}$/;

const pictureOf = (tag: string): NamedPicture => ({
    copy: NAME.exec(attribute(tag, COPY))?.[0] ?? '',
    key: attribute(tag, 'data-media-key') || attribute(tag, 'data-rel-id'),
    fingerprint: attribute(tag, 'data-nge-media-fp'),
});

const SIGNS: Record<string, string> = { amp: '&', lt: '<', gt: '>', quot: '"', '#39': "'" };

function attribute(tag: string, name: string): string {
    const value = new RegExp(`\\s${name}="([^"]*)"`).exec(tag)?.[1] ?? '';
    return value.replace(/&(amp|lt|gt|quot|#39);/g, (_, sign: string) => SIGNS[sign] ?? '');
}

/** `engine::media::media_fingerprint`: the length and 256 bytes spread evenly
 *  over the picture, FNV-1a, as the engine writes it. */
export function mediaFingerprint(bytes: Uint8Array): string {
    const PRIME = 0x100000001b3n;
    let hash = 0xcbf29ce484222325n;
    const add = (value: number): void => {
        hash = BigInt.asUintN(64, (hash ^ BigInt(value)) * PRIME);
    };
    add(bytes.length);
    if (bytes.length > 0) {
        const step = Math.max(1, Math.floor(bytes.length / 256));
        const end = Math.min(bytes.length, step * 256);
        for (let i = 0; i < end; i += step) add(bytes[i]!);
        add(bytes[bytes.length - 1]!);
    }
    return hash.toString(16).padStart(16, '0');
}

/** A multiple of three, or there would be padding in the middle. */
const CHUNK = 3 * 8192;

function base64(bytes: Uint8Array): string {
    const parts: string[] = [];
    for (let i = 0; i < bytes.length; i += CHUNK) {
        parts.push(btoa(String.fromCharCode(...bytes.subarray(i, i + CHUNK))));
    }
    return parts.join('');
}
