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
 * - Otherwise the HTML, else the plain text.
 *
 * A picture the editor cannot take is REFUSED here, never sent: over the
 * clipboard budget (`MAX_CLIPBOARD_MEDIA_BYTES`, the HTML door's bound) or
 * not one of the formats every browser decodes. The refusal is reported
 * like the HTML door's left-behind pictures (#616). */
import { MAX_CLIPBOARD_MEDIA_BYTES } from '@nge/core/paste-notes';
import type { PictureSkipReason } from '../engine/types';

/** The picture formats a paste inserts (`engine::media::EMBEDDABLE_IMAGE_TYPES`). */
export const PASTE_IMAGE_TYPES: readonly string[] = [
    'image/png',
    'image/jpeg',
    'image/gif',
    'image/webp',
];

/** What the clipboard holds, as far as the plan is concerned. */
export interface PasteFlavours {
    /** `text/html` (`''` when absent). */
    html: string;
    /** `text/plain` (`''` when absent). */
    plain: string;
    /** The picture files / items, in clipboard order: MIME type and size. */
    images: ReadonlyArray<{ type: string; size: number }>;
}

export type PastePlan =
    | { kind: 'html'; html: string }
    | { kind: 'plain'; text: string }
    /** Insert `images[index]` as a picture. */
    | { kind: 'image'; index: number }
    /** The clipboard is a picture the editor cannot take. */
    | { kind: 'refuse-image'; reason: PictureSkipReason }
    | { kind: 'none' };

/** `true` when `type` is a picture format the paste inserts. */
export function isPasteImageType(type: string): boolean {
    const t = type.trim().toLowerCase();
    return PASTE_IMAGE_TYPES.includes(t === 'image/jpg' ? 'image/jpeg' : t);
}

/** The visible text of an HTML fragment, roughly: no head, style, script,
 *  comment or tag; entities for spaces count as nothing. Only "is there
 *  any text at all?" is asked of it. */
export function htmlVisibleText(html: string): string {
    return html
        .replace(/<!--[\s\S]*?-->/g, '')
        .replace(/<(head|style|script|title|template|xml)\b[\s\S]*?<\/\1\s*>/gi, '')
        .replace(/<!\[[\s\S]*?\]>/g, '')
        .replace(/<[^>]*>/g, '')
        .replace(/&(nbsp|#160|#xa0|#32|#x20);/gi, ' ')
        .trim();
}

/** `true` when an `<img>` of `html` carries its picture's bytes. */
export function htmlCarriesPictureData(html: string): boolean {
    return /<img\b[^>]*\bsrc\s*=\s*["']?\s*data:/i.test(html);
}

export function planPaste(f: PasteFlavours, forcePlain = false): PastePlan {
    if (forcePlain) return f.plain !== '' ? { kind: 'plain', text: f.plain } : { kind: 'none' };
    const hasText = f.plain.trim() !== '' || htmlVisibleText(f.html) !== '';
    if (f.images.length > 0 && !hasText && !htmlCarriesPictureData(f.html)) {
        const index = f.images.findIndex((im) => isPasteImageType(im.type));
        if (index < 0) return { kind: 'refuse-image', reason: 'UNSUPPORTED_FORMAT' };
        if (f.images[index]!.size > MAX_CLIPBOARD_MEDIA_BYTES) {
            return { kind: 'refuse-image', reason: 'TOO_LARGE' };
        }
        return { kind: 'image', index };
    }
    if (f.html !== '') return { kind: 'html', html: f.html };
    if (f.plain !== '') return { kind: 'plain', text: f.plain };
    return { kind: 'none' };
}
