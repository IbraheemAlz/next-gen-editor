/* A password to open for the test's `.doc` files (issue #582): RC4 with a
 * 40-bit key, as Word 97 wrote it ([MS-OFFCRYPTO] 2.3.6). Written from the
 * specification and not from `format-doc`, so that the two check each other. */
import { createHash } from 'node:crypto';

const BLOCK = 512;
/** The part of the WordDocument stream that is never encrypted. */
const READABLE = 68;
const SALT = Buffer.from('salt of the test');
const VERIFIER = Buffer.from('0123456789abcdef');

const md5 = (...parts: Uint8Array[]): Buffer =>
    createHash('md5').update(Buffer.concat(parts)).digest();

function rc4(key: Uint8Array, data: Uint8Array): Uint8Array {
    const s = Array.from({ length: 256 }, (_, i) => i);
    for (let i = 0, j = 0; i < 256; i++) {
        j = (j + s[i]! + key[i % key.length]!) & 255;
        [s[i], s[j]] = [s[j]!, s[i]!];
    }
    let i = 0;
    let j = 0;
    return data.map((byte) => {
        i = (i + 1) & 255;
        j = (j + s[i]!) & 255;
        [s[i], s[j]] = [s[j]!, s[i]!];
        return byte ^ s[(s[i]! + s[j]!) & 255]!;
    });
}

export class DocCipher {
    readonly #key: Buffer;

    constructor(password: string) {
        const typed = md5(Buffer.from(password, 'utf16le')).subarray(0, 5);
        this.#key = md5(...Array.from({ length: 16 }, () => [typed, SALT]).flat()).subarray(0, 5);
    }

    #block(n: number): Buffer {
        const number = Buffer.alloc(4);
        number.writeUInt32LE(n);
        return md5(this.#key, number);
    }

    /** What the table stream starts with: version 1.1, the salt, and what
     *  tells the right password. */
    header(): number[] {
        const check = rc4(this.#block(0), Buffer.concat([VERIFIER, md5(VERIFIER)]));
        return [1, 0, 1, 0, ...SALT, ...check];
    }

    #turn(stream: Uint8Array, readable: number): void {
        for (let at = 0; at < stream.length; at += BLOCK) {
            const block = stream.subarray(at, at + BLOCK);
            const turned = rc4(this.#block(at / BLOCK), block);
            const from = Math.max(0, readable - at);
            if (from < block.length) block.set(turned.subarray(from), from);
        }
    }

    encrypt(word: Uint8Array, table: Uint8Array): void {
        this.#turn(word, READABLE);
        this.#turn(table, this.header().length);
    }
}
