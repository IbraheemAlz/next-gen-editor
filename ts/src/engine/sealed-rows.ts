/* Issue #446 - what the browser stores of a document with a password is
 * encrypted.
 *
 * The event log is a copy of the document: its text stands in the commands, in
 * the snapshots, in the source package and in its first words. While the
 * document has a password, `event-log.ts` writes these as boxes that only this
 * tab opens (AES-GCM, 256 bits). The key is random and stands in
 * `sessionStorage`: a reload keeps it, and it goes with the tab. Where the page
 * may store nothing it lives in the page's memory, and a reload loses it.
 *
 * What everybody can still see: that there is a log, when it was written, how
 * long its rows are, and the content keys of the source package and of the
 * pictures (whoever has the same picture knows it again). And a browser
 * that can bring a closed tab back keeps the tab's `sessionStorage` on the disk
 * as long as it can.
 *
 * Without the key nothing is stored either: a page that has no WebCrypto (it
 * needs a secure context, as the engine does) fails to write its rows, and the
 * recovery banner says so (issue #390). */
import type { Command } from '../../../crates/engine-wasm/pkg/engine_wasm.js';

/** The key of a tab. A `CryptoKey` goes to the worker, but nobody can read it. */
export interface RowKey {
    id: string;
    key: CryptoKey;
}

/** Bytes that only the tab with the key `sealedBy` can read. */
export interface Sealed {
    sealedBy: string;
    iv: Uint8Array<ArrayBuffer>;
    box: ArrayBuffer;
}

const CIPHER = 'AES-GCM';
const KEY_BYTES = 32;
const STORED_AS = 'nge.row-key';

let own: RowKey | undefined;

/** Which key is this context's. The page and its worker each say so before they
 *  touch the log. */
export function setRowKey(key: RowKey | undefined): void {
    own = key;
    strip = undefined;
}

/** The tab's key: the one its page had before a reload, or a new one. */
export async function tabRowKey(): Promise<RowKey> {
    const { id, raw } = storedKey() ?? newKey();
    const key = await crypto.subtle.importKey('raw', raw, CIPHER, false, ['encrypt', 'decrypt']);
    return { id, key };
}

interface RawKey {
    id: string;
    raw: Uint8Array<ArrayBuffer>;
}

function storedKey(): RawKey | undefined {
    try {
        const { id, key } = JSON.parse(sessionStorage.getItem(STORED_AS) ?? '{}');
        const raw = Uint8Array.from(atob(key), (c) => c.charCodeAt(0));
        return typeof id === 'string' && raw.length === KEY_BYTES ? { id, raw } : undefined;
    } catch {
        return undefined;
    }
}

function newKey(): RawKey {
    const id = crypto.randomUUID();
    const raw = crypto.getRandomValues(new Uint8Array(KEY_BYTES));
    try {
        const key = btoa(String.fromCharCode(...raw));
        sessionStorage.setItem(STORED_AS, JSON.stringify({ id, key }));
    } catch {
        /* storage blocked: the key lives as long as the page */
    }
    return { id, raw };
}

export function isSealed(content: object): content is Sealed {
    return 'sealedBy' in content;
}

/** Whether this tab can read what a row holds. */
export function opensHere(content: object): boolean {
    return !isSealed(content) || content.sealedBy === own?.id;
}

export async function seal(bytes: Uint8Array): Promise<Sealed> {
    if (own === undefined) throw new Error('no key to encrypt the stored document with');
    const iv = crypto.getRandomValues(new Uint8Array(12));
    const box = await crypto.subtle.encrypt({ name: CIPHER, iv }, own.key, bytes as BufferSource);
    return { sealedBy: own.id, iv, box };
}

/** The bytes in `content`; `undefined` when another tab sealed them, or they
 *  are damaged. */
export async function unseal(content: Uint8Array | Sealed): Promise<Uint8Array | undefined> {
    if (!isSealed(content)) return content;
    if (own === undefined || !opensHere(content)) return undefined;
    const { iv, box } = content;
    return crypto.subtle.decrypt({ name: CIPHER, iv }, own.key, box).then(
        (bytes) => new Uint8Array(bytes),
        () => undefined,
    );
}

export async function sealCommand(cmd: Command): Promise<Sealed> {
    return seal(pack(cmd));
}

export async function unsealCommand(content: Command | Sealed): Promise<Command | undefined> {
    if (!isSealed(content)) return content;
    const bytes = await unseal(content);
    return bytes && unpack<Command>(bytes);
}

/* Issue #1370 - a page that goes away has no time for a promise, and the browser
   encrypts in no other way. So a strip of the key stream is made beforehand: what
   AES-GCM makes of zeros. Bytes combined with it are what AES-GCM would have made
   of them, but for the proof that nobody changed them. No byte of a strip is ever
   used twice, and the strip never leaves the memory of the page. */
const STRIP_BYTES = 3 * 1024 * 1024;
let strip: { iv: Uint8Array<ArrayBuffer>; stream: Uint8Array; used: number } | undefined;

/** Bytes sealed with a part of a strip: `from` says which. */
export interface SealedNow {
    sealedBy: string;
    iv: Uint8Array;
    from: number;
    box: Uint8Array;
}

async function streamOf(iv: Uint8Array<ArrayBuffer>, length: number): Promise<Uint8Array> {
    const zeros = new Uint8Array(length);
    const stream = await crypto.subtle.encrypt({ name: CIPHER, iv }, own!.key, zeros);
    return new Uint8Array(stream, 0, length);
}

/** Makes sure that {@link sealNow} has something to work with. */
export async function readyToSealNow(): Promise<void> {
    if (own === undefined) return;
    if (strip !== undefined && strip.used < STRIP_BYTES / 2) return;
    const iv = crypto.getRandomValues(new Uint8Array(12));
    strip = { iv, stream: await streamOf(iv, STRIP_BYTES), used: 0 };
}

/** `seal`, before this call returns. `undefined`: too much, or not ready. */
export function sealNow(bytes: Uint8Array): SealedNow | undefined {
    if (own === undefined || strip === undefined) return undefined;
    const { iv, stream, used: from } = strip;
    if (from + bytes.length > stream.length) return undefined;
    strip.used += bytes.length;
    return { sealedBy: own.id, iv, from, box: bytes.map((byte, i) => byte ^ stream[from + i]!) };
}

/** The bytes; `undefined` when another tab sealed them. */
export async function unsealNow({ iv, from, box, ...by }: SealedNow): Promise<Uint8Array | undefined> {
    if (own === undefined || !opensHere(by)) return undefined;
    const stream = await streamOf(Uint8Array.from(iv), from + box.length);
    return box.map((byte, i) => byte ^ stream[from + i]!);
}

export const sealText = (text: string): Promise<Sealed> => seal(new TextEncoder().encode(text));

export async function unsealText(content: string | Sealed): Promise<string | undefined> {
    if (typeof content === 'string') return content;
    const bytes = await unseal(content);
    return bytes && new TextDecoder().decode(bytes);
}

/** What stands in the JSON of a command for a value JSON has no form for: a
 *  part of the bytes behind it (a file, a picture), or a number that is none
 *  (the engine refuses it, and a replay has to meet the same refusal). */
interface Stand {
    $bytes?: [from: number, to: number];
    $number?: string;
}

/** A command, or commands in some order, as bytes. */
export function pack(content: object): Uint8Array {
    const parts: Uint8Array[] = [];
    let end = 0;
    const json = JSON.stringify(content, (_key, value: unknown): unknown => {
        if (ArrayBuffer.isView(value)) {
            parts.push(new Uint8Array(value.buffer, value.byteOffset, value.byteLength));
            const from = end;
            end += value.byteLength;
            return { $bytes: [from, end] } satisfies Stand;
        }
        return typeof value === 'number' && !Number.isFinite(value)
            ? ({ $number: String(value) } satisfies Stand)
            : value;
    });
    const head = new TextEncoder().encode(json);
    const packed = new Uint8Array(4 + head.length + end);
    new DataView(packed.buffer).setUint32(0, head.length);
    let at = 4;
    for (const part of [head, ...parts]) {
        packed.set(part, at);
        at += part.length;
    }
    return packed;
}

export function unpack<T>(packed: Uint8Array): T {
    const start = 4 + new DataView(packed.buffer, packed.byteOffset).getUint32(0);
    const json = new TextDecoder().decode(packed.subarray(4, start));
    return JSON.parse(json, (_key, value: unknown): unknown => {
        const { $bytes, $number } = (value ?? {}) as Stand;
        if ($bytes !== undefined) return packed.slice(start + $bytes[0], start + $bytes[1]);
        return $number === undefined ? value : Number($number);
    });
}
