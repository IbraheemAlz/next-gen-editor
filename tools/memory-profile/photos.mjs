/**
 * Issue #1179 - a report of fifty photos from a telephone, made when the harness
 * runs: each has twelve million pixels (48 MB decoded) and weighs 2 MB. And what
 * the browser's decoder holds of them, which no heap of the page counts.
 */
import { crc32, deflateSync } from 'node:zlib';
import { randomFillSync } from 'node:crypto';

export const PHOTOS = 50;
const WIDTH = 4032;
const HEIGHT = 3024;
const WEIGHT = 2 * 1024 * 1024;

function pngChunk(type, data) {
    const typed = Buffer.concat([Buffer.from(type, 'ascii'), data]);
    const [length, crc] = [Buffer.alloc(4), Buffer.alloc(4)];
    length.writeUInt32BE(data.length);
    crc.writeUInt32BE(crc32(typed) >>> 0);
    return Buffer.concat([length, typed, crc]);
}

/** A greyscale PNG, noise in as many of its rows as the weight takes. */
function photo() {
    const head = Buffer.alloc(13);
    head.writeUInt32BE(WIDTH, 0);
    head.writeUInt32BE(HEIGHT, 4);
    head.set([8, 0], 8);
    const rows = Buffer.alloc(HEIGHT * (1 + WIDTH), 0x90);
    for (let y = 0; y < HEIGHT; y++) rows[y * (1 + WIDTH)] = 0;
    for (let y = 0; y < WEIGHT / WIDTH; y++) {
        randomFillSync(rows, y * (1 + WIDTH) + 1, WIDTH);
    }
    return Buffer.concat([
        Buffer.from([0x89, 0x50, 0x4e, 0x47, 0x0d, 0x0a, 0x1a, 0x0a]),
        pngChunk('IHDR', head),
        pngChunk('IDAT', deflateSync(rows, { level: 1 })),
        pngChunk('IEND', Buffer.alloc(0)),
    ]);
}

/** A ZIP whose entries are stored as they are. */
function zip(entries) {
    const files = [];
    const directory = [];
    let offset = 0;
    for (const [name, content] of entries) {
        const data = Buffer.from(content);
        const path = Buffer.from(name);
        const common = Buffer.alloc(26);
        common.writeUInt16LE(20, 0);
        common.writeUInt32LE(crc32(data) >>> 0, 10);
        common.writeUInt32LE(data.length, 14);
        common.writeUInt32LE(data.length, 18);
        common.writeUInt16LE(path.length, 22);
        const local = Buffer.concat([Buffer.from('PK\x03\x04', 'latin1'), common, path, data]);
        const where = Buffer.alloc(14);
        where.writeUInt32LE(offset, 10);
        directory.push(
            Buffer.concat([Buffer.from('PK\x01\x02\x14\x00', 'latin1'), common, where, path]),
        );
        files.push(local);
        offset += local.length;
    }
    const central = Buffer.concat(directory);
    const end = Buffer.alloc(22);
    end.write('PK\x05\x06', 0, 'latin1');
    end.writeUInt16LE(entries.length, 8);
    end.writeUInt16LE(entries.length, 10);
    end.writeUInt32LE(central.length, 12);
    end.writeUInt32LE(offset, 16);
    return Buffer.concat([...files, central, end]);
}

const XML = '<?xml version="1.0" encoding="UTF-8" standalone="yes"?>';
const OOXML = 'http://schemas.openxmlformats.org';
const OFFICE = `${OOXML}/officeDocument/2006/relationships`;

/** A photo to a page, 6 in x 4.5 in: two and their lines are higher than the 9 in
 *  between the margins. */
export function photoReport() {
    const numbers = Array.from({ length: PHOTOS }, (_, i) => i + 1);
    const picture = (n) =>
        '<w:p><w:r><w:drawing><wp:inline distT="0" distB="0" distL="0" distR="0">' +
        `<wp:extent cx="5486400" cy="4114800"/><wp:docPr id="${n}" name="Photo ${n}"/>` +
        `<a:graphic><a:graphicData uri="${OOXML}/drawingml/2006/picture"><pic:pic>` +
        `<pic:nvPicPr><pic:cNvPr id="${n}" name="Photo ${n}"/><pic:cNvPicPr/></pic:nvPicPr>` +
        `<pic:blipFill><a:blip r:embed="rId${n}"/><a:stretch><a:fillRect/></a:stretch>` +
        '</pic:blipFill><pic:spPr><a:xfrm><a:off x="0" y="0"/><a:ext cx="5486400" cy="4114800"/>' +
        '</a:xfrm><a:prstGeom prst="rect"><a:avLst/></a:prstGeom></pic:spPr></pic:pic>' +
        '</a:graphicData></a:graphic></wp:inline></w:drawing></w:r></w:p>';
    const document =
        `${XML}<w:document xmlns:w="${OOXML}/wordprocessingml/2006/main" xmlns:r="${OFFICE}" ` +
        `xmlns:wp="${OOXML}/drawingml/2006/wordprocessingDrawing" ` +
        `xmlns:a="${OOXML}/drawingml/2006/main" xmlns:pic="${OOXML}/drawingml/2006/picture">` +
        `<w:body>${numbers.map(picture).join('')}<w:sectPr><w:pgSz w:w="12240" w:h="15840"/>` +
        '<w:pgMar w:top="1440" w:right="1440" w:bottom="1440" w:left="1440" w:header="720" ' +
        'w:footer="720" w:gutter="0"/></w:sectPr></w:body></w:document>';
    const rels = (list) =>
        `${XML}<Relationships xmlns="${OOXML}/package/2006/relationships">${list
            .map(([id, type, target]) => `<Relationship Id="${id}" Type="${type}" Target="${target}"/>`)
            .join('')}</Relationships>`;
    return zip([
        [
            '[Content_Types].xml',
            `${XML}<Types xmlns="${OOXML}/package/2006/content-types">` +
                '<Default Extension="rels" ContentType="application/vnd.openxmlformats-package.relationships+xml"/>' +
                '<Default Extension="png" ContentType="image/png"/>' +
                '<Override PartName="/word/document.xml" ContentType="application/vnd.openxmlformats-officedocument.wordprocessingml.document.main+xml"/></Types>',
        ],
        ['_rels/.rels', rels([['rId1', `${OFFICE}/officeDocument`, 'word/document.xml']])],
        ['word/document.xml', document],
        [
            'word/_rels/document.xml.rels',
            rels(numbers.map((n) => [`rId${n}`, `${OFFICE}/image`, `media/photo${n}.png`])),
        ],
        ...numbers.map((n) => [`word/media/photo${n}.png`, photo()]),
    ]);
}

/** Counts what the engine's worker has decoded and not let go of yet. */
export async function watchBitmaps(page) {
    const watch = `{
        const decode = self.createImageBitmap.bind(self);
        const held = (self.__bitmaps = { now: 0, most: 0 });
        self.createImageBitmap = async (...asked) => {
            const bitmap = await decode(...asked);
            const bytes = 4 * bitmap.width * bitmap.height;
            const close = bitmap.close.bind(bitmap);
            held.now += bytes;
            held.most = Math.max(held.most, held.now);
            bitmap.close = () => { held.now -= bytes; close(); };
            return bitmap;
        };
    }`;
    await page.route('**/*engine.worker*', async (route) => {
        const response = await route.fetch();
        await route.fulfill({ response, body: `${watch}\n${await response.text()}` });
    });
    return () => {
        const worker = page.workers().find((w) => w.url().includes('engine.worker'));
        return worker.evaluate(() => self.__bitmaps);
    };
}
