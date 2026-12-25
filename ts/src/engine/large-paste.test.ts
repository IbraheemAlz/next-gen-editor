/* Issue #837 - what a paste makes of pictures its HTML only names, against a
 * stand-in for the engine that knows the pictures of its document. */
import { describe, expect, it, vi } from 'vitest';
import type { KeptPicture } from './copy-store';
import { mediaFingerprint, namedPictures } from './large-copy';
import { pasteNamedPictures, picturesOf, type LargePasteIo, type PasteHtml } from './large-paste';
import type { MediaEntry } from './media-decode';
import type { Command, Event } from './types';

const COPY = '0f8fad5b-d9cb-469f-a165-70867728950e';

/** Bytes no other seed gives. */
const bytes = (seed: number, length = 64): Uint8Array => new Uint8Array(length).fill(seed);
const media = (rel_id: string, data: Uint8Array): MediaEntry => ({
    rel_id,
    mime: 'image/png',
    bytes: data,
});
const kept = (key: string, data: Uint8Array): KeptPicture => ({
    key,
    fingerprint: mediaFingerprint(data),
    type: 'image/png',
    bytes: data,
});
const tagOf = (key: string, data: Uint8Array, copy = COPY): string =>
    `<img data-nge-media-copy="${copy}" src="" data-rel-id="${key}" ` +
    `data-nge-media="too-large" data-nge-media-fp="${mediaFingerprint(data)}" width="160">`;
const paste = (html: string): PasteHtml => ({ type: 'PASTE_HTML', html });
/** As the command has it. */
const beside = (key: string, data: Uint8Array) => ({
    name: key,
    fingerprint: mediaFingerprint(data),
    bytes: data,
});

class Doc implements LargePasteIo {
    ran: Command[] = [];
    asked: string[] = [];
    refuse: Event | undefined;

    constructor(
        private own: MediaEntry[] = [],
        private store: KeptPicture[] | undefined = undefined,
    ) {}

    media = (): readonly MediaEntry[] => this.own;
    kept = async (copy: string): Promise<KeptPicture[] | undefined> => {
        this.asked.push(copy);
        return this.store;
    };
    run = async (cmd: Command): Promise<Event> => {
        this.ran.push(cmd);
        if (this.refuse) return this.refuse;
        const { html, media } = cmd as PasteHtml;
        const here = [
            ...this.own.map((m) => `${m.rel_id} ${mediaFingerprint(m.bytes)}`),
            ...(media ?? []).map((m) => `${m.name} ${m.fingerprint}`),
        ];
        const lost = namedPictures(html).filter((p) => !here.includes(`${p.key} ${p.fingerprint}`));
        const pictures_not_pasted =
            lost.length > 0 ? [{ reason: 'TOO_LARGE', count: lost.length }] : [];
        return { type: 'SELECTION_CHANGED', pictures_not_pasted } as unknown as Event;
    };
}

describe('a paste of pictures the clipboard only names', () => {
    it('leaves them as they are in the document they came from', async () => {
        const doc = new Doc([media('a', bytes(1))]);
        const cmd = paste(`<p>x${tagOf('a', bytes(1))}</p>`);
        expect(await pasteNamedPictures(cmd, doc)).toMatchObject({ cmd, leftOut: [] });
        expect(doc.ran).toEqual([cmd]);
        expect(doc.asked, 'the store is not asked').toEqual([]);
    });

    it('takes along what the browser kept, where its key names another picture', async () => {
        const doc = new Doc([media('a', bytes(7))], [kept('a', bytes(1)), kept('b', bytes(2))]);
        const html = `${tagOf('a', bytes(1))}-${tagOf('b', bytes(2))}-${tagOf('a', bytes(1))}`;
        const { cmd, leftOut } = await pasteNamedPictures(paste(html), doc);
        const ran = { ...paste(html), media: [beside('a', bytes(1)), beside('b', bytes(2))] };
        expect(doc.ran, 'one command, one step to undo').toEqual([ran]);
        expect(cmd, 'what the event log gets').toEqual(ran);
        expect(doc.asked).toEqual([COPY]);
        expect(leftOut).toEqual([]);
    });

    it('takes none along the document has', async () => {
        const doc = new Doc([media('a', bytes(1))], [kept('a', bytes(1)), kept('b', bytes(2))]);
        const html = tagOf('a', bytes(1)) + tagOf('b', bytes(2));
        const { cmd } = await pasteNamedPictures(paste(html), doc);
        expect(cmd.media).toEqual([beside('b', bytes(2))]);
    });

    it('keeps what came with the command', async () => {
        const mine = { name: 'x.png', bytes: bytes(5) };
        const doc = new Doc([], [kept('a', bytes(1))]);
        const asked = { ...paste(tagOf('a', bytes(1))), media: [mine] };
        const { cmd } = await pasteNamedPictures(asked, doc);
        expect(cmd.media).toEqual([mine, beside('a', bytes(1))]);
    });
});

describe('a picture that does not come across', () => {
    it('is told as not kept; the text goes in', async () => {
        const doc = new Doc([], undefined);
        const asked = paste(`<p>text${tagOf('a', bytes(1))}</p>`);
        const { cmd, evt, leftOut } = await pasteNamedPictures(asked, doc);
        expect(leftOut).toEqual([{ reason: 'NOT_KEPT', count: 1 }]);
        expect(evt, 'not told twice').toMatchObject({ pictures_not_pasted: [] });
        expect(cmd, "what becomes of the tag is the engine's rule").toBe(asked);
    });

    it('is not asked for where nobody can have it', async () => {
        const doc = new Doc([], [kept('a', bytes(1))]);
        const asked = paste(tagOf('a', bytes(1), 'elsewhere'));
        const { leftOut } = await pasteNamedPictures(asked, doc);
        expect(doc.asked).toEqual([]);
        expect(leftOut).toEqual([{ reason: 'NOT_KEPT', count: 1 }]);
    });

    it('is told by the ones that are missing when others are there', async () => {
        const doc = new Doc([], [kept('a', bytes(1))]);
        const html = tagOf('a', bytes(1)) + tagOf('b', bytes(2)) + tagOf('b', bytes(2));
        const { cmd, leftOut } = await pasteNamedPictures(paste(html), doc);
        expect(leftOut).toEqual([{ reason: 'NOT_KEPT', count: 2 }]);
        expect(cmd.media).toHaveLength(1);
    });

    it('is not told when the paste was refused', async () => {
        const doc = new Doc();
        doc.refuse = { type: 'ERROR', kind: 'Protected', message: '' } as Event;
        const result = await pasteNamedPictures(paste(tagOf('a', bytes(1))), doc);
        expect(result).toMatchObject({ evt: doc.refuse, leftOut: [] });
    });

    it('is not kept when the store cannot be read', async () => {
        vi.spyOn(console, 'warn').mockImplementation(() => undefined);
        const doc = new Doc();
        doc.kept = async () => {
            throw new Error('no');
        };
        const { leftOut } = await pasteNamedPictures(paste(tagOf('a', bytes(1))), doc);
        expect(leftOut).toEqual([{ reason: 'NOT_KEPT', count: 1 }]);
        vi.restoreAllMocks();
    });
});

describe('picturesOf', () => {
    it('takes each picture the copy names once, by key and content', () => {
        const own = [media('a', bytes(1)), media('b', bytes(2)), media('c', bytes(3))];
        const names = namedPictures(
            tagOf('b', bytes(2)) + tagOf('a', bytes(1)) + tagOf('b', bytes(2)) + tagOf('c', bytes(4)),
        );
        expect(picturesOf(names, own)).toEqual([kept('b', bytes(2)), kept('a', bytes(1))]);
    });
});
