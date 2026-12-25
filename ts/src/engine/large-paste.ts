/* Issue #837 - the paste of a copy with pictures the clipboard only names
 * (`large-copy.ts`), in the worker: it runs in the turn of the paste command, so
 * what is typed behind a paste stays behind it.
 *
 * What the browser kept of them goes along beside the HTML (`PASTE_HTML.media`,
 * issue #1125), and so into the event log: a replay has nobody to ask. The
 * document needs none it has under that name; one it has under another name, or
 * has no room for, the engine leaves out. A name nobody can resolve stays in
 * the HTML: that picture is not pasted, and here it is said why. */
import type { PictureLeftOut } from '@nge/core/paste-notes';
import type { KeptPicture } from './copy-store';
import { mediaFingerprint, namedPictures, type NamedPicture } from './large-copy';
import type { MediaEntry } from './media-decode';
import type { Command, Event } from './types';

export type PasteHtml = Extract<Command, { type: 'PASTE_HTML' }>;

/** What the paste asks of the worker. */
export interface LargePasteIo {
    run(cmd: Command): Promise<Event>;
    /** The pictures of the document. */
    media(): readonly MediaEntry[];
    /** The pictures of a copy, if this browser (still) has them. */
    kept(copy: string): Promise<readonly KeptPicture[] | undefined>;
}

export interface LargePaste {
    /** The command as it ran, for the event log. */
    cmd: PasteHtml;
    evt: Event;
    /** The pictures that stayed out, besides those `evt` reports. */
    leftOut: PictureLeftOut[];
}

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

export async function pasteNamedPictures(asked: PasteHtml, io: LargePasteIo): Promise<LargePaste> {
    const own = io.media();
    const wanted = namedPictures(asked.html).filter((p) => !named(own, p));
    const kept = await fetchKept(wanted, io);
    const media = [
        ...(asked.media ?? []),
        ...[...kept.values()].map((p) => ({
            name: p.key,
            fingerprint: p.fingerprint,
            bytes: p.bytes,
        })),
    ];
    const cmd: PasteHtml = media.length > 0 ? { ...asked, media } : asked;
    const evt = await io.run(cmd);
    const count = wanted.filter((p) => !kept.has(idOf(p))).length;
    /* A refused paste is told by its own error. */
    if (evt.type !== 'SELECTION_CHANGED' || count === 0) return { cmd, evt, leftOut: [] };
    return { cmd, evt: withoutOurs(evt, count), leftOut: [{ reason: 'NOT_KEPT', count }] };
}

/** The engine counts `count` names it cannot resolve as too large; we know
 *  better. */
function withoutOurs(
    evt: Extract<Event, { type: 'SELECTION_CHANGED' }>,
    count: number,
): Event {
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
