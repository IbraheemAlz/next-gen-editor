/* Issue #837 - the paste of a copy with pictures the clipboard only names
 * (`large-copy.ts`), in the worker: it runs in the turn of the paste command, so
 * what is typed behind a paste stays behind it, and the event log gets the
 * commands as they ran, with the pictures, not with names of them.
 *
 * - In the document the copy came from the names are enough.
 * - A picture this document already has, byte for byte, is not brought twice.
 * - What the browser kept goes into the HTML, as any copied picture does.
 * - Too much for that (the engine takes no picture over 16 MiB from HTML, and the
 *   event log no row over 127 MiB) is put into the text and taken out again: the
 *   bytes then belong to the document, so the HTML may name them. That costs two
 *   steps of the history behind the paste's own (#1125 asks the engine for a way
 *   without them).
 * - A name nobody can resolve stays in the HTML: the engine leaves that picture
 *   out by its own rules, and here it is said why. */
import { MAX_DOCUMENT_PICTURE_BYTES, insertPictures } from '@nge/core/picture-files';
import {
    MAX_CLIPBOARD_MEDIA_BYTES,
    type LeftOutReason,
    type PictureLeftOut,
} from '@nge/core/paste-notes';
import type { KeptPicture } from './copy-store';
import {
    changeNamed,
    mediaFingerprint,
    namedPictures,
    withBytes,
    withKey,
    type NamedPicture,
} from './large-copy';
import type { MediaEntry } from './media-decode';
import type { Command, Event } from './types';

/** What the paste asks of the worker. */
export interface LargePasteIo {
    /** Run a command and write it into the event log. */
    run(cmd: Command): Promise<Event>;
    /** The pictures of the document. */
    media(): readonly MediaEntry[];
    /** Those nobody has decoded yet, the newest among them. */
    freshMedia(): readonly MediaEntry[];
    selection(): Event;
    /** The command that selects again what is selected now. */
    selectionAgain(): Command;
    /** The pictures of a copy, if this browser (still) has them. */
    kept(copy: string): Promise<readonly KeptPicture[] | undefined>;
}

export interface LargePaste {
    evt: Event;
    /** The pictures that stayed out, besides those `evt` reports. */
    leftOut: PictureLeftOut[];
}

/** How the tag of a picture is written for this document, or why it stays out. */
type Way = ((tag: string) => string) | LeftOutReason;

type Pictures = ReadonlyMap<string, KeptPicture>;

/** So much is written into the HTML at most. The event log keeps the command,
 *  and Chrome stores no value over 127 MiB; base64 in a text with one letter that
 *  is not Latin takes 8/3 of the bytes, and 16 MiB may stand there already. */
const MAX_BYTES_IN_HTML = 28 * 1024 * 1024;

const idOf = (p: Pick<NamedPicture, 'key' | 'fingerprint'>): string => `${p.fingerprint} ${p.key}`;

const named = (media: readonly MediaEntry[], p: NamedPicture): MediaEntry | undefined =>
    media.find((m) => m.rel_id === p.key && mediaFingerprint(m.bytes) === p.fingerprint);

/** What a copy keeps: the pictures it names, out of its document's `media`. */
export function picturesOf(
    names: readonly NamedPicture[],
    media: readonly MediaEntry[],
): KeptPicture[] {
    const kept = new Map<string, KeptPicture>();
    for (const p of names) {
        const own = kept.has(idOf(p)) ? undefined : named(media, p);
        if (!own) continue;
        const { key, fingerprint } = p;
        kept.set(idOf(p), { key, fingerprint, type: own.mime, bytes: own.bytes });
    }
    return [...kept.values()];
}

export async function pasteNamedPictures(html: string, io: LargePasteIo): Promise<LargePaste> {
    const names = namedPictures(html);
    const media = io.media();
    const ways = new Map<string, Way>();
    for (const p of names) {
        if (!ways.has(idOf(p)) && named(media, p)) ways.set(idOf(p), (tag) => tag);
    }

    const fresh = new Map<string, KeptPicture>();
    for (const [id, picture] of await fetchKept(names.filter((p) => !ways.has(idOf(p))), io)) {
        const twin = media.find((m) => sameBytes(m.bytes, picture.bytes));
        if (twin) ways.set(id, (tag) => withKey(tag, twin.rel_id));
        else fresh.set(id, picture);
    }
    const bring = fitsIntoHtml(names, fresh, media) ? asData(fresh) : await putIn(fresh, io);
    for (const [id, way] of bring) ways.set(id, way);

    const out = new Map<LeftOutReason, number>();
    const whole = changeNamed(html, (tag, picture) => {
        const way = ways.get(idOf(picture)) ?? 'NOT_KEPT';
        if (typeof way === 'function') return way(tag);
        out.set(way, (out.get(way) ?? 0) + 1);
        return tag;
    });
    const evt = await io.run({ type: 'PASTE_HTML', html: whole });
    /* A refused paste is told by its own error. */
    if (evt.type !== 'SELECTION_CHANGED' || out.size === 0) return { evt, leftOut: [] };
    const leftOut = [...out].map(([reason, count]) => ({ reason, count }));
    return { evt: withoutOurs(evt, leftOut), leftOut };
}

/** The engine counts a name it cannot resolve as too large; we know better. */
function withoutOurs(
    evt: Extract<Event, { type: 'SELECTION_CHANGED' }>,
    ours: readonly PictureLeftOut[],
): Event {
    const count = ours.reduce((sum, n) => sum + n.count, 0);
    const rest = (evt.pictures_not_pasted ?? [])
        .map((n) => (n.reason === 'TOO_LARGE' ? { ...n, count: n.count - count } : n))
        .filter((n) => n.count > 0);
    return { ...evt, pictures_not_pasted: rest };
}

/** What the browser kept of `wanted`. All names in one HTML are of one copy. */
async function fetchKept(
    wanted: readonly NamedPicture[],
    io: LargePasteIo,
): Promise<Map<string, KeptPicture>> {
    const found = new Map<string, KeptPicture>();
    const copy = wanted.find((p) => p.copy !== '')?.copy;
    if (copy === undefined) return found;
    const kept = await io.kept(copy).catch((e: unknown) => {
        console.warn('[clipboard] the pictures of the copy cannot be read', e);
        return undefined;
    });
    const ids = new Set(wanted.map(idOf));
    for (const p of kept ?? []) if (ids.has(idOf(p))) found.set(idOf(p), p);
    return found;
}

function fitsIntoHtml(
    names: readonly NamedPicture[],
    fresh: Pictures,
    media: readonly MediaEntry[],
): boolean {
    const pictures = [...fresh.values()];
    /* One that is shown five times is written five times. */
    const written = names.flatMap((p) => fresh.get(idOf(p)) ?? []);
    return (
        pictures.length === 0 ||
        (weight(written) <= MAX_BYTES_IN_HTML &&
            weight(media) + weight(pictures) <= MAX_DOCUMENT_PICTURE_BYTES &&
            pictures.every((p) => p.bytes.length <= MAX_CLIPBOARD_MEDIA_BYTES))
    );
}

const weight = (pictures: readonly { bytes: Uint8Array }[]): number =>
    pictures.reduce((sum, p) => sum + p.bytes.length, 0);

const asData = (pictures: Pictures): Map<string, Way> =>
    new Map([...pictures].map(([id, p]) => [id, (tag) => withBytes(tag, p.type, p.bytes)]));

/** U+FFFC in the engine's text. */
const OBJECT_BYTES = 3;

/** Make `pictures` pictures of the document without leaving them in its text.
 *  Whether it has room for them the engine says: all go in, or none. */
async function putIn(pictures: Pictures, io: LargePasteIo): Promise<Map<string, Way>> {
    const all = (way: Way): Map<string, Way> => new Map([...pictures.keys()].map((id) => [id, way]));
    const before = io.selection();
    const again = io.selectionAgain();
    const insert = insertPictures(
        /* As small as can be: whoever goes back that far sees nothing jump. */
        [...pictures.values()].map((p) => ({ bytes: p.bytes, mime: p.type, width: 1, height: 1 })),
        'Original',
    );
    if (before.type !== 'SELECTION_CHANGED' || !insert) return all('TOO_LARGE');
    /* Nothing of the selected text may go with them. */
    const { start } = before.range;
    await io.run({ type: 'SET_SELECTION', range: { start, end: start }, caret: start });
    const inserted = await io.run(insert.command);
    if (inserted.type !== 'SELECTION_CHANGED') {
        await io.run(again);
        const full = inserted.type === 'ERROR' && inserted.kind === 'PicturesTooLarge';
        return all(full ? 'NO_ROOM' : 'TOO_LARGE');
    }
    const keys = new Map(io.freshMedia().map((m) => [mediaFingerprint(m.bytes), m.rel_id]));
    const { end } = inserted.range;
    const first = { ...end, offset: end.offset - OBJECT_BYTES * pictures.size };
    await io.run({ type: 'SET_SELECTION', range: { start: first, end }, caret: end });
    await io.run({ type: 'DELETE_AT_CARET', forward: false, by_word: false });
    await io.run(again);
    return new Map(
        [...pictures].map(([id, p]) => {
            const key = keys.get(p.fingerprint);
            return [id, key === undefined ? 'TOO_LARGE' : (tag: string) => withKey(tag, key)];
        }),
    );
}

function sameBytes(a: Uint8Array, b: Uint8Array): boolean {
    return a.length === b.length && a.every((byte, i) => byte === b[i]);
}
