/* Issues #613 / #616 — what a paste inserts, decided from the clipboard's
 * flavours alone (pure: no DOM, no engine; unit-tested in
 * `paste-plan.test.ts`).
 *
 * A clipboard can hold rich HTML, plain text and pictures at once, and
 * which one the paste uses matters:
 *
 * - Ctrl/Cmd+Shift+V (`forcePlain`) pastes the plain text only.
 * - A picture is pasted as a PICTURE (#613: `INSERT_IMAGE` at its natural
 *   size, shrunk to the text column) when nothing else on the clipboard is
 *   content of its own: no text in the plain or HTML flavour, and no HTML
 *   picture that carries its bytes (`<img src="data:…">` — our own copy,
 *   which keeps the picture's size and media). That is a screenshot, "Copy
 *   image" in a browser (which also writes `<img src="https://…">`: a web
 *   address the editor does not download, #614) and a lone picture copied
 *   from Word (`<img src="file:///…">` + the picture's bytes).
 * - Several picture files copied in the file manager go in together, like
 *   files that are dropped (#1179).
 * - Otherwise the HTML, else the plain text.
 *
 * A picture the editor cannot take is REFUSED here, never sent: larger than
 * `INSERT_IMAGE` takes (`MAX_PICTURE_BYTES`) or not one of the formats every
 * browser decodes. The refusal is reported like the HTML door's left-behind
 * pictures (#616). */
import { MAX_PICTURE_BYTES } from '@nge/core/picture-files';
import type { PictureSkipReason } from '../engine/types';

/** The picture formats a paste inserts (`engine::media::EMBEDDABLE_IMAGE_TYPES`). */
export const PASTE_IMAGE_TYPES: readonly string[] = [
    'image/png',
    'image/jpeg',
    'image/gif',
    'image/webp',
];

/** Issue #653 — what one paste may hold: the engine takes it in one piece and
 *  the event log keeps it in one row. Every tag that opens and every line of
 *  plain text can become a paragraph: 250,000 are in after a few seconds, with
 *  500,000 the engine is out of memory. */
export const MAX_PASTE_CHARS = 32 * 1024 * 1024;
export const MAX_PASTE_PIECES = 250_000;

/** Is `text` longer than that, or does it match `piece` (a global expression)
 *  too often? */
function tooMuch(text: string, piece: RegExp): boolean {
    if (text.length > MAX_PASTE_CHARS) return true;
    let left = MAX_PASTE_PIECES;
    while (piece.test(text)) if (--left < 0) return true;
    return false;
}

/** What the clipboard holds, as far as the plan is concerned. */
export interface PasteFlavours {
    /** `text/html` (`''` when absent). */
    html: string;
    /** `text/plain` (`''` when absent). */
    plain: string;
    /** The picture files / items, in clipboard order: MIME type and size, and
     *  the name of a file. */
    images: ReadonlyArray<{ type: string; size: number; name?: string }>;
}

export type PastePlan =
    | { kind: 'html'; html: string }
    /** `unformatted`: there is HTML too, but it is too much. */
    | { kind: 'plain'; text: string; unformatted?: true }
    | { kind: 'too-much' }
    /** Insert `images[index]` as a picture. */
    | { kind: 'image'; index: number }
    /** Insert them all: files, each a picture of its own. */
    | { kind: 'image-files' }
    /** The clipboard is a picture the editor cannot take. */
    | { kind: 'refuse-image'; reason: PictureSkipReason }
    | { kind: 'none' };

/** `true` when `type` is a picture format the paste inserts. */
export function isPasteImageType(type: string): boolean {
    const t = type.trim().toLowerCase();
    return PASTE_IMAGE_TYPES.includes(t === 'image/jpg' ? 'image/jpeg' : t);
}

/* The HTML is whatever a page put on the clipboard, so everything below reads it
 * a fixed number of times: an expression that looks for an end reads on to the
 * end of the text from each beginning that has none. */

/** `text` without all that begins with `open` and ends with `close`. When one
 *  has no end, none behind it has one. */
function without(text: string, open: string, close: string): string {
    let out = '';
    let from = 0;
    for (;;) {
        const start = text.indexOf(open, from);
        const end = start < 0 ? -1 : text.indexOf(close, start + open.length);
        if (end < 0) return out + text.slice(from);
        out += text.slice(from, start);
        from = end + close.length;
    }
}

/** `html` without the elements a page does not show. */
function withoutUnseen(html: string): string {
    const open = /<(head|style|script|title|template|xml)\b/gi;
    const endless = new Set<string>();
    let out = '';
    let from = 0;
    for (let tag = open.exec(html); tag !== null; tag = open.exec(html)) {
        const name = tag[1]!.toLowerCase();
        if (endless.has(name)) continue;
        const close = new RegExp(`</${name}\\s*>`, 'gi');
        close.lastIndex = open.lastIndex;
        if (!close.test(html)) {
            endless.add(name);
            continue;
        }
        out += html.slice(from, tag.index);
        from = close.lastIndex;
        open.lastIndex = from;
    }
    return out + html.slice(from);
}

/** The visible text of an HTML fragment, roughly: no head, style, script,
 *  comment or tag; entities for spaces count as nothing. Only "is there
 *  any text at all?" is asked of it. */
export function htmlVisibleText(html: string): string {
    const shown = withoutUnseen(without(html, '<!--', '-->'));
    return without(without(shown, '<![', ']>'), '<', '>')
        .replace(/&(nbsp|#160|#xa0|#32|#x20);/gi, ' ')
        .trim();
}

/** `true` when an `<img>` of `html` carries its picture's bytes. */
export function htmlCarriesPictureData(html: string): boolean {
    for (const [tag] of html.matchAll(/<img\b[^>]*/gi)) {
        if (/\bsrc\s*=\s*(?:["']\s*)?data:/i.test(tag)) return true;
    }
    return false;
}

/** The plain text, if there is any and it is not too much. */
function planText(text: string): PastePlan {
    if (text === '') return { kind: 'none' };
    if (tooMuch(text, /\r\n?|\n/g)) return { kind: 'too-much' };
    return { kind: 'plain', text };
}

export function planPaste(f: PasteFlavours, forcePlain = false): PastePlan {
    if (forcePlain) return planText(f.plain);
    const hasText = f.plain.trim() !== '' || htmlVisibleText(f.html) !== '';
    if (f.images.length > 0 && !hasText && !htmlCarriesPictureData(f.html)) {
        /* What the browser made of a picture that is no file is called
           `image.png`, and it is ONE picture in however many formats. */
        const isFile = ({ name }: { name?: string }) => !!name && !/^image\.\w+$/.test(name);
        if (f.images.length > 1 && f.images.some(isFile)) return { kind: 'image-files' };
        const index = f.images.findIndex((im) => isPasteImageType(im.type));
        if (index < 0) return { kind: 'refuse-image', reason: 'UNSUPPORTED_FORMAT' };
        if (f.images[index]!.size > MAX_PICTURE_BYTES) {
            return { kind: 'refuse-image', reason: 'TOO_LARGE' };
        }
        return { kind: 'image', index };
    }
    if (f.html === '') return planText(f.plain);
    if (!tooMuch(f.html, /<[a-z]/gi)) return { kind: 'html', html: f.html };
    const text = planText(f.plain);
    return text.kind === 'plain' ? { ...text, unformatted: true } : { kind: 'too-much' };
}
