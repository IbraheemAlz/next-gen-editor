/* Pictures too large for the clipboard (issue #837): a small PNG of one
 * colour, made heavy by a private chunk of noise that every decoder skips. */
import { randomBytes } from 'node:crypto';
import { crc32 } from 'node:zlib';
import type { Page } from '@playwright/test';
import { settle } from './editor';
import { png } from './picture-docx';

export const MIB = 1024 * 1024;

/** A `w` x `h` PNG of one colour that weighs `bytes` and a little more. */
export function heavyPng(w: number, h: number, rgb: [number, number, number], bytes: number): Buffer {
    const small = Buffer.from(png(w, h, rgb));
    const typed = Buffer.concat([Buffer.from('noIs', 'ascii'), randomBytes(bytes)]);
    const length = Buffer.alloc(4);
    length.writeUInt32BE(bytes);
    const crc = Buffer.alloc(4);
    crc.writeUInt32BE(crc32(typed) >>> 0);
    /* In front of IEND, the last twelve bytes. */
    const end = small.length - 12;
    return Buffer.concat([small.subarray(0, end), length, typed, crc, small.subarray(end)]);
}

/** Insert > Image with `picture`, through the ribbon's own file input. */
export async function insertPicture(page: Page, picture: Buffer): Promise<void> {
    await settle(page);
    await page
        .locator('input[type=file][accept*="image/png"]')
        .first()
        .setInputFiles({ name: 'picture.png', mimeType: 'image/png', buffer: picture });
}

/** Where the browser keeps what the clipboard has no room for. */
const KEPT = 'nge-clipboard';

/** The weight of each picture the browser keeps of the last copy. */
export async function keptPictures(page: Page): Promise<number[]> {
    return page.evaluate(async (name) => {
        if (!(await indexedDB.databases()).some((db) => db.name === name)) return [];
        const done = <T>(request: IDBRequest<T>): Promise<T> =>
            new Promise((resolve, reject) => {
                request.onsuccess = () => resolve(request.result);
                request.onerror = () => reject(request.error);
            });
        const db = await done(indexedDB.open(name));
        const copies = await done(db.transaction('copies').objectStore('copies').getAll());
        db.close();
        return copies.flat().map((picture) => picture.bytes.length);
    }, KEPT);
}

/** As if the browser had cleared it, or the day were over. */
export async function forgetKept(page: Page): Promise<void> {
    await page.evaluate(
        (name) =>
            new Promise<void>((resolve, reject) => {
                const request = indexedDB.deleteDatabase(name);
                request.onsuccess = () => resolve();
                request.onerror = () => reject(request.error);
            }),
        KEPT,
    );
}
