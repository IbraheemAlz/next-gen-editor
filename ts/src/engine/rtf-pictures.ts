/* Issue #806 - the pictures of a text copied in Word. Its HTML names files of
 * the computer it was copied on, which no web page can read; the RTF beside it
 * holds them. The page hands both to the worker, and the engine reads the
 * pictures (`engine::rtf_pictures`), which then come beside the HTML of the
 * paste (`PASTE_HTML.media`). */
import type { PastedPicture } from './types';

/** `RtfPictureReader` of the engine. */
export interface RtfReader {
    feed(piece: Uint8Array): void;
    pictures(html: string): unknown;
}

/** Whether the RTF of a paste may hold what its HTML does not: an `<img>` whose
 *  file is on another computer, or in an e-mail. The HTML is anybody's, so it is
 *  read once, however many tags begin in it and never end (`paste-plan.ts`). */
export function namesFiles(html: string): boolean {
    for (const [tag] of html.matchAll(/<img\b[^>]*/gi)) {
        if (/\ssrc\s*=\s*(?:["']\s*)?(?:file|cid):/i.test(tag)) return true;
    }
    return false;
}

/** So much of an RTF is in the engine's memory at once. */
const PIECE = 1024 * 1024;

/** The pictures of `rtf` for the files `html` names. */
export function readPictures(reader: RtfReader, rtf: string, html: string): PastedPicture[] {
    const utf8 = new TextEncoder();
    for (let at = 0; at < rtf.length; at += PIECE) {
        reader.feed(utf8.encode(rtf.slice(at, at + PIECE)));
    }
    return reader.pictures(html) as PastedPicture[];
}
