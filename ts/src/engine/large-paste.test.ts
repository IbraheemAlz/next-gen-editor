/* Issue #837 - what a paste makes of pictures its HTML only names, against a
 * stand-in for the engine that knows the pictures of its document. */
import { describe, expect, it, vi } from 'vitest';
import type { KeptPicture } from './copy-store';
import { mediaFingerprint, namedPictures } from './large-copy';
import { pasteNamedPictures, picturesOf, type LargePasteIo } from './large-paste';
import type { MediaEntry } from './media-decode';
import type { Command, Event } from './types';

const MIB = 1024 * 1024;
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

const pos = (offset: number) => ({ path: { steps: [{ kind: 'BLOCK', idx: 2 }] }, offset });
const selection = (start: number, end: number, more: object = {}): Event =>
    ({
        type: 'SELECTION_CHANGED',
        range: { start: pos(start), end: pos(end) },
        ...more,
    }) as unknown as Event;
const AGAIN = { type: 'RESTORE_SELECTION', state: bytes(9, 3) } as unknown as Command;

/** A document with a selection from 4 to 9. */
class Doc implements LargePasteIo {
    ran: Command[] = [];
    asked: string[] = [];
    refuseInsert: Event | undefined;
    refusePaste: Event | undefined;
    private fresh: MediaEntry[] = [];

    constructor(
        private own: MediaEntry[] = [],
        private store: KeptPicture[] | undefined = undefined,
    ) {}

    media = (): readonly MediaEntry[] => this.own;
    freshMedia = (): readonly MediaEntry[] => this.fresh;
    selection = (): Event => selection(4, 9);
    selectionAgain = (): Command => AGAIN;
    kept = async (copy: string): Promise<KeptPicture[] | undefined> => {
        this.asked.push(copy);
        return this.store;
    };
    run = async (cmd: Command): Promise<Event> => {
        this.ran.push(cmd);
        if (cmd.type === 'INSERT_IMAGE') {
            if (this.refuseInsert) return this.refuseInsert;
            const images = [cmd.image, ...(cmd.more ?? [])];
            this.fresh = images.map((p, i) => media(`minted_${i + 1}`, p.bytes));
            this.own = [...this.own, ...this.fresh];
            const end = 4 + 3 * images.length;
            return selection(end - 3, end);
        }
        if (cmd.type !== 'PASTE_HTML') return selection(4, 4);
        if (this.refusePaste) return this.refusePaste;
        const lost = namedPictures(cmd.html).filter((p) => !this.has(p.key, p.fingerprint));
        return selection(20, 20, {
            pictures_not_pasted: lost.length > 0 ? [{ reason: 'TOO_LARGE', count: lost.length }] : [],
        });
    };
    has = (key: string, fingerprint: string): boolean =>
        this.own.some((m) => m.rel_id === key && mediaFingerprint(m.bytes) === fingerprint);
    /** The HTML the engine got. */
    get html(): string {
        const last = this.ran.at(-1);
        return last?.type === 'PASTE_HTML' ? last.html : '';
    }
    get steps(): string[] {
        return this.ran.map((c) => c.type);
    }
}

describe('a paste of pictures the clipboard only names', () => {
    it('leaves them as they are in the document they came from', async () => {
        const doc = new Doc([media('a', bytes(1))]);
        const html = `<p>x${tagOf('a', bytes(1))}</p>`;
        expect(await pasteNamedPictures(html, doc)).toMatchObject({ leftOut: [] });
        expect(doc.ran).toEqual([{ type: 'PASTE_HTML', html }]);
        expect(doc.asked, 'the store is not asked').toEqual([]);
    });

    it('takes what the browser kept into the HTML, where its key names another picture', async () => {
        const doc = new Doc([media('a', bytes(7))], [kept('a', bytes(1)), kept('b', bytes(2))]);
        const result = await pasteNamedPictures(
            `<p>${tagOf('a', bytes(1))}-${tagOf('b', bytes(2))}-${tagOf('a', bytes(1))}</p>`,
            doc,
        );
        expect(doc.steps).toEqual(['PASTE_HTML']);
        const data = [...doc.html.matchAll(/src="data:image\/png;base64,([^"]+)"/g)];
        expect(data.map((m) => Buffer.from(m[1]!, 'base64')[0])).toEqual([1, 2, 1]);
        expect(doc.asked).toEqual([COPY]);
        expect(result.leftOut).toEqual([]);
    });

    it('does not bring a picture twice', async () => {
        const doc = new Doc([media('mine', bytes(1))], [kept('a', bytes(1))]);
        await pasteNamedPictures(tagOf('a', bytes(1)), doc);
        expect(namedPictures(doc.html)[0]!.key).toBe('mine');
        expect(doc.html).not.toContain('base64');
    });

    it('puts one over 16 MiB into the document first and leaves the selection alone', async () => {
        const big = bytes(1, 16 * MIB + 1);
        const doc = new Doc([], [kept('a', big), kept('b', bytes(2))]);
        const result = await pasteNamedPictures(tagOf('a', big) + tagOf('b', bytes(2)), doc);
        expect(doc.steps).toEqual([
            'SET_SELECTION',
            'INSERT_IMAGE',
            'SET_SELECTION',
            'DELETE_AT_CARET',
            'RESTORE_SELECTION',
            'PASTE_HTML',
        ]);
        expect(doc.ran[0]).toMatchObject({ range: { start: pos(4), end: pos(4) } });
        expect(doc.ran[1]).toMatchObject({ image: { width: 1, height: 1 }, more: [{ width: 1 }] });
        expect(doc.ran[2], 'both pictures, and nothing else').toMatchObject({
            range: { start: pos(4), end: pos(10) },
        });
        expect(doc.ran[4]).toBe(AGAIN);
        expect(namedPictures(doc.html).map((p) => p.key)).toEqual(['minted_1', 'minted_2']);
        expect(result.leftOut).toEqual([]);
        expect(result.evt).toMatchObject({ pictures_not_pasted: [] });
    });

    /* 84 MB of text: on a busy machine more than the 5 seconds a test has. */
    it('writes no more into the HTML than the event log takes', { timeout: 60_000 }, async () => {
        const logo = bytes(1, 7 * MIB);
        const store = [kept('a', logo)];
        const four = new Doc([], store);
        await pasteNamedPictures(tagOf('a', logo).repeat(4), four);
        expect(four.steps).toEqual(['PASTE_HTML']);
        const five = new Doc([], store);
        await pasteNamedPictures(tagOf('a', logo).repeat(5), five);
        expect(five.steps).toContain('INSERT_IMAGE');
        expect(namedPictures(five.html)).toHaveLength(5);
    });

    it('asks the engine whether there is room when it may be too much', async () => {
        const own = media('mine', bytes(7, 100 * MIB));
        const doc = new Doc([own], [kept('a', bytes(1, 13 * MIB))]);
        await pasteNamedPictures(tagOf('a', bytes(1, 13 * MIB)), doc);
        expect(doc.steps).toContain('INSERT_IMAGE');
    });
});

describe('a picture that does not come across', () => {
    it('is told as not kept; the text goes in', async () => {
        const doc = new Doc([], undefined);
        const html = `<p>text${tagOf('a', bytes(1))}</p>`;
        const { evt, leftOut } = await pasteNamedPictures(html, doc);
        expect(leftOut).toEqual([{ reason: 'NOT_KEPT', count: 1 }]);
        expect(evt, 'not told twice').toMatchObject({ pictures_not_pasted: [] });
        expect(doc.html, 'what becomes of the tag is the engine\'s rule').toBe(html);
    });

    it('is not asked for where nobody can have it', async () => {
        const doc = new Doc([], [kept('a', bytes(1))]);
        const { leftOut } = await pasteNamedPictures(tagOf('a', bytes(1), 'elsewhere'), doc);
        expect(doc.asked).toEqual([]);
        expect(leftOut).toEqual([{ reason: 'NOT_KEPT', count: 1 }]);
    });

    it('is told by the ones that are missing when others are there', async () => {
        const doc = new Doc([], [kept('a', bytes(1))]);
        const html = tagOf('a', bytes(1)) + tagOf('b', bytes(2)) + tagOf('b', bytes(2));
        const { leftOut } = await pasteNamedPictures(html, doc);
        expect(leftOut).toEqual([{ reason: 'NOT_KEPT', count: 2 }]);
        expect(doc.html).toContain('base64');
    });

    it('stays out when the document would grow too large, and nothing was moved', async () => {
        const big = bytes(1, 17 * MIB);
        const doc = new Doc([], [kept('a', big)]);
        doc.refuseInsert = { type: 'ERROR', kind: 'PicturesTooLarge', message: '' } as Event;
        const { leftOut } = await pasteNamedPictures(tagOf('a', big), doc);
        expect(doc.steps).toEqual([
            'SET_SELECTION',
            'INSERT_IMAGE',
            'RESTORE_SELECTION',
            'PASTE_HTML',
        ]);
        expect(leftOut).toEqual([{ reason: 'NO_ROOM', count: 1 }]);
    });

    it('is not told when the paste was refused', async () => {
        const doc = new Doc();
        const refused = { type: 'ERROR', kind: 'Protected', message: '' } as Event;
        doc.refusePaste = refused;
        expect(await pasteNamedPictures(tagOf('a', bytes(1)), doc)).toEqual({
            evt: refused,
            leftOut: [],
        });
    });

    it('is not kept when the store cannot be read', async () => {
        vi.spyOn(console, 'warn').mockImplementation(() => undefined);
        const doc = new Doc();
        doc.kept = async () => {
            throw new Error('no');
        };
        const { leftOut } = await pasteNamedPictures(tagOf('a', bytes(1)), doc);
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
