import { crc32, deflateSync } from 'node:zlib';
import type { Page } from '@playwright/test';
import { boot } from './editor';
import { beforeWorker, engineWorker } from './event-log';
import { docxPackage, pictureRun, REL, sectPr, type Rel } from './picture-docx';

/* A report full of photos from a telephone (issue #1179), made when the spec
 * runs. Each has the twelve million pixels of a real one, so its bitmap takes 48
 * MB; the file is a small one, because it shows one colour. */

export const PHOTO = { width: 4032, height: 3024 };
/** How large each stands in the report: 6 in x 4.5 in, two to a page. */
const SHOWN = { cx: 5_486_400, cy: 4_114_800 };
const LOGO = { width: 1200, height: 300, cx: 1_828_800, cy: 457_200 };

/** Colours that the eye and a test tell apart. */
export const photoColour = (n: number): [number, number, number] => [
    40 + ((n * 67) % 180),
    40 + ((n * 101) % 180),
    40 + ((n * 37) % 180),
];

/** A PNG of one colour, one bit to a pixel: made in a millisecond. */
export function flatPng(width: number, height: number, rgb: readonly number[]): Uint8Array {
    const chunk = (type: string, data: Buffer): Buffer => {
        const typed = Buffer.concat([Buffer.from(type, 'ascii'), data]);
        const [length, crc] = [Buffer.alloc(4), Buffer.alloc(4)];
        length.writeUInt32BE(data.length);
        crc.writeUInt32BE(crc32(typed) >>> 0);
        return Buffer.concat([length, typed, crc]);
    };
    const head = Buffer.alloc(13);
    head.writeUInt32BE(width, 0);
    head.writeUInt32BE(height, 4);
    /* One bit, a palette. */
    head.set([1, 3], 8);
    const rows = Buffer.alloc(height * (1 + Math.ceil(width / 8)));
    return new Uint8Array(
        Buffer.concat([
            Buffer.from([0x89, 0x50, 0x4e, 0x47, 0x0d, 0x0a, 0x1a, 0x0a]),
            chunk('IHDR', head),
            chunk('PLTE', Buffer.from(rgb)),
            chunk('IDAT', deflateSync(rows)),
            chunk('IEND', Buffer.alloc(0)),
        ]),
    );
}

/** `count` photos behind a line of text, a logo in the header of every page. */
export function photoReport(count: number): Buffer {
    const photos = Array.from({ length: count }, (_, i) => i + 1);
    const body = photos
        .map((n) => `<w:p>${pictureRun(`rId${100 + n}`, SHOWN.cx, SHOWN.cy)}</w:p>`)
        .join('');
    const docRels = photos.map((n): Rel => [`rId${100 + n}`, `${REL}image`, `media/photo${n}.png`]);
    return Buffer.from(
        docxPackage({
            body:
                `<w:p><w:r><w:t>Report</w:t></w:r></w:p>${body}` +
                sectPr(1440, '<w:headerReference w:type="default" r:id="rId7"/>'),
            docRels: [['rId7', `${REL}header`, 'header1.xml'], ...docRels],
            header: {
                xml: `<w:p>${pictureRun('rId1', LOGO.cx, LOGO.cy)}</w:p>`,
                rels: [['rId1', `${REL}image`, 'media/logo.png']],
            },
            media: [
                ['word/media/logo.png', flatPng(LOGO.width, LOGO.height, [20, 60, 160])],
                ...photos.map((n): [string, Uint8Array] => [
                    `word/media/photo${n}.png`,
                    flatPng(PHOTO.width, PHOTO.height, photoColour(n)),
                ]),
            ],
        }),
    );
}

/** What the browser decoded for the pages, in order: the size of each bitmap. */
export interface Decoder {
    sizes(): Promise<Array<{ width: number; height: number }>>;
    /** From here on nothing comes back until {@link letGo}. */
    hold(): Promise<void>;
    letGo(): Promise<void>;
}

const WATCH = `{
    const decode = self.createImageBitmap.bind(self);
    let gate = Promise.resolve();
    self.__decoder = {
        sizes: [],
        hold: () => { gate = new Promise((open) => { self.__decoder.letGo = open; }); },
        letGo: () => undefined,
    };
    self.createImageBitmap = async (...asked) => {
        await gate;
        const bitmap = await decode(...asked);
        self.__decoder.sizes.push({ width: bitmap.width, height: bitmap.height });
        return bitmap;
    };
}`;

/** The editor, and the browser's decoder in its worker under watch. */
export async function bootWatched(page: Page): Promise<Decoder> {
    await beforeWorker(page, WATCH);
    await boot(page);
    const worker = await engineWorker(page);
    return {
        sizes: () => worker.evaluate(() => (self as any).__decoder.sizes),
        hold: () => worker.evaluate(() => (self as any).__decoder.hold()),
        letGo: () => worker.evaluate(() => (self as any).__decoder.letGo()),
    };
}

/** Every page with a canvas shows its pictures. */
export async function picturesPainted(page: Page): Promise<void> {
    await page.evaluate(() => (window as any).__engineClient.picturesPainted());
}
