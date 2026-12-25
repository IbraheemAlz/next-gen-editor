/**
 * Issue #897 — picture files on their way into the document: chosen in the
 * toolbar, dropped on the page, pasted. The one place that says which files are
 * pictures, reads them, and makes the command of them.
 *
 * What a file is, its bytes say. Its type is only the ending of its name in
 * other words, wrong for a renamed file and empty where the system does not
 * know the ending; and a picture kept under the wrong type is refused when it
 * is copied.
 */
import type { LeftOutReason, PictureLeftOut } from './pasteNotes';
import { pictureSizeOf, type PixelSize } from './pictureSize';
import type { Command, ImageBlob, ImageFit } from './types';

/** What the engine takes (`engine-wasm` `picture_insert.rs`, pinned by its
 *  test `the_shell_knows_the_bounds`): pictures at once, bytes of one, bytes
 *  of all pictures of a document. */
export const MAX_PICTURES_AT_ONCE = 200;
export const MAX_PICTURE_BYTES = 64 * 1024 * 1024;
export const MAX_DOCUMENT_PICTURE_BYTES = 112 * 1024 * 1024;

/** How large a picture comes in when nobody says how: its own size, shrunk to
 *  the room between the margins. To their width alone, a phone's screenshot
 *  ends below the edge of the paper, and what is there is not printed either
 *  (issue #1198). */
export const PICTURE_FIT: ImageFit = 'FitPage';

/** The picture format the bytes are in, if it is one the editor inserts
 *  (`engine::media::EMBEDDABLE_IMAGE_TYPES`). */
export function pictureTypeOf(bytes: Uint8Array): string | undefined {
    const head = String.fromCharCode(...bytes.subarray(0, 12));
    if (head.startsWith('\x89PNG\r\n\x1a\n')) return 'image/png';
    if (head.startsWith('\xff\xd8\xff')) return 'image/jpeg';
    if (/^GIF8[79]a/.test(head)) return 'image/gif';
    if (head.startsWith('RIFF') && head.startsWith('WEBP', 8)) return 'image/webp';
    return undefined;
}

/** Whether a file is meant as a picture, before it is read. */
export function looksLikePicture(file: Pick<File, 'name' | 'type'>): boolean {
    return file.type.startsWith('image/') || /\.(png|jpe?g|jfif|gif|webp)$/i.test(file.name);
}

/** Pictures ready for `insertPictures`, and the files that are none. */
export interface PictureFiles {
    pictures: ImageBlob[];
    leftOut: PictureLeftOut[];
}

/** Read the files, in their order. More of them than go in at once is refused
 *  as a whole, before anything is read: half of what was dropped would be a
 *  surprise. */
export async function readPictures(files: readonly File[]): Promise<PictureFiles> {
    const fits = (f: File): boolean => f.size <= MAX_PICTURE_BYTES;
    const bytes = files.filter(fits).reduce((sum, f) => sum + f.size, 0);
    if (files.length > MAX_PICTURES_AT_ONCE || bytes > MAX_DOCUMENT_PICTURE_BYTES) {
        return { pictures: [], leftOut: [named('TOO_MANY', files)] };
    }
    const pictures: ImageBlob[] = [];
    const refused = new Map<LeftOutReason, File[]>();
    for (const file of files) {
        const read = fits(file) ? await readPicture(file) : 'TOO_LARGE';
        if (typeof read === 'object') pictures.push(read);
        else refused.set(read, [...(refused.get(read) ?? []), file]);
    }
    return { pictures, leftOut: [...refused].map(([reason, some]) => named(reason, some)) };
}

const named = (reason: LeftOutReason, files: readonly File[]): PictureLeftOut => ({
    reason,
    count: files.length,
    files: files.map((f) => f.name),
});

/** One picture, or why it is none. */
export async function readPicture(file: Blob): Promise<ImageBlob | LeftOutReason> {
    try {
        const bytes = new Uint8Array(await file.arrayBuffer());
        const mime = pictureTypeOf(bytes);
        if (mime === undefined) return bytes.length === 0 ? 'NO_DATA' : 'UNSUPPORTED_FORMAT';
        const size = pictureSizeOf(bytes, mime) ?? (await decodedSize(bytes, mime));
        return { bytes, mime, ...size };
    } catch {
        /* A folder, a file that is gone, a picture that does not decode. */
        return 'NO_DATA';
    }
}

/** What the browser says of a picture whose file does not say it itself. It
 *  decodes the whole picture for that, and throws when it cannot. */
async function decodedSize(bytes: Uint8Array, mime: string): Promise<PixelSize> {
    const bitmap = await createImageBitmap(new Blob([bytes as BlobPart], { type: mime }));
    const { width, height } = bitmap;
    bitmap.close();
    return { width, height };
}

interface PictureInsert {
    command: Extract<Command, { type: 'INSERT_IMAGE' }>;
    transfer: ArrayBuffer[];
}

/** `INSERT_IMAGE` for `pictures`, one behind the other at the engine's own
 *  caret (or in place of its selection) as one undo step, and the buffers to
 *  hand over with it. */
export function insertPictures(
    pictures: readonly ImageBlob[],
    fit: ImageFit = PICTURE_FIT,
): PictureInsert | undefined {
    const [image, ...more] = pictures;
    if (!image) return undefined;
    return {
        command: { type: 'INSERT_IMAGE', image, fit, ...(more.length > 0 ? { more } : {}) },
        transfer: pictures.map((p) => p.bytes.buffer as ArrayBuffer),
    };
}

/** The same for `pictures` off the clipboard: like every paste they take the
 *  place of whatever is selected, where an insert goes behind a shape, a text
 *  box and a picture that floats (issues #789 / #965). */
export function pastePictures(pictures: readonly ImageBlob[]): PictureInsert | undefined {
    const insert = insertPictures(pictures);
    return insert && { ...insert, command: { ...insert.command, pasted: true } };
}
