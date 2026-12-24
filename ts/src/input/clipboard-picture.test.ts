/* Issue #579 - the main-thread clipboard writer (`clipboard.ts`): what the
 * copy / cut handlers put on the system clipboard. The engine now carries a
 * picture by its bytes (`<img src="data:…">` in `html`, the blob in
 * `media`) and leaves it out of `plain`, so
 *
 *  - a picture-only payload (empty `plain`, non-empty `html`) is still a
 *    copy - `plain === ''` used to mean "nothing to copy";
 *  - the HTML and the plain text go on the clipboard together (the
 *    synchronous `setData` path and the async `ClipboardItem` path);
 *  - a lone PNG picture also goes on as `image/png`, and a refused picture
 *    flavour is retried without it before the plain-text fallback.
 *
 * Node has `Blob` but no `ClipboardItem` / `navigator.clipboard` /
 * `document`: each test stubs them. */
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { copy, cut, isEmptyPayload, pictureFlavour, writeRich, writeSync } from './clipboard';
import type { Event } from '../engine/types';

const PNG = new Uint8Array([0x89, 0x50, 0x4e, 0x47, 0x0d, 0x0a, 0x1a, 0x0a, 1, 2, 3]);
const PICTURE_HTML = '<p><img src="data:image/png;base64,iVBORw0KGgoBAgM=" data-rel-id="nge_img_1"/></p>';

/** A `ClipboardItem` stand-in that records its flavours. */
class FakeClipboardItem {
    constructor(readonly items: Record<string, Blob>) {}
    get types(): string[] {
        return Object.keys(this.items);
    }
}

interface Written {
    types: string[];
    text: Record<string, string>;
    bytes: Record<string, number[]>;
}

let written: Written[];
let writeText: string[];
/** `write` rejects while this returns true for the item's types. */
let refuse: (types: string[]) => boolean;

beforeEach(() => {
    written = [];
    writeText = [];
    refuse = () => false;
    vi.stubGlobal('ClipboardItem', FakeClipboardItem);
    vi.stubGlobal('navigator', {
        clipboard: {
            async write(items: FakeClipboardItem[]): Promise<void> {
                const item = items[0]!;
                if (refuse(item.types)) throw new DOMException('refused', 'NotAllowedError');
                const text: Record<string, string> = {};
                const bytes: Record<string, number[]> = {};
                for (const [type, blob] of Object.entries(item.items)) {
                    if (type.startsWith('text/')) text[type] = await blob.text();
                    else bytes[type] = [...new Uint8Array(await blob.arrayBuffer())];
                }
                written.push({ types: item.types, text, bytes });
            },
            async writeText(s: string): Promise<void> {
                writeText.push(s);
            },
        },
    });
    vi.stubGlobal('document', { hasFocus: () => true, querySelector: () => null });
});

afterEach(() => {
    vi.unstubAllGlobals();
});

function payload(plain: string, html: string, media?: unknown[]): Event {
    return {
        type: 'CLIPBOARD_PAYLOAD',
        plain,
        html,
        docx_fragment: new Uint8Array(),
        ...(media ? { media } : {}),
    } as unknown as Event;
}

function fakeClient(reply: Event) {
    const dispatched: Array<Record<string, unknown>> = [];
    /** Issue #837 - the copies whose pictures this browser is to keep. */
    const kept: Array<{ copy: string; html: string; after: number }> = [];
    return {
        dispatched,
        kept,
        keepPictures(copy: string, html: string): void {
            kept.push({ copy, html, after: written.length });
        },
        /* Issue #650 — nothing is posted between the copy and the delete
           here, so the cut deletes the live selection. */
        sentWrites: { selection: 0, document: 0, generation: 1 },
        async dispatch(cmd: Record<string, unknown>): Promise<Event> {
            dispatched.push(cmd);
            return cmd.type === 'GET_SELECTION_AS_CLIPBOARD'
                ? reply
                : ({ type: 'SELECTION_CHANGED' } as unknown as Event);
        },
    };
}

const pngMedia = [{ key: 'nge_img_1', content_type: 'image/png', data: PNG }];

describe('isEmptyPayload', () => {
    it('is empty only when both the plain text and the HTML are', () => {
        expect(isEmptyPayload({ plain: '', html: '' })).toBe(true);
        expect(isEmptyPayload({ plain: '', html: PICTURE_HTML })).toBe(false);
        expect(isEmptyPayload({ plain: 'a', html: '<p>a</p>' })).toBe(false);
    });
});

describe('writeSync (the trusted copy event, prefetch hit)', () => {
    it('puts the HTML and the plain text on the event clipboard', () => {
        const data = new Map<string, string>();
        const e = { clipboardData: { setData: (t: string, v: string) => void data.set(t, v) } };
        const client = fakeClient(payload('', ''));
        expect(writeSync(client, e as never, { plain: 'ab', html: '<p>ab</p>' })).toBe(true);
        expect(Object.fromEntries(data)).toEqual({ 'text/plain': 'ab', 'text/html': '<p>ab</p>' });
        expect(client.kept.map((k) => k.html)).toEqual(['<p>ab</p>']);
        expect(writeSync(client, { clipboardData: null }, { plain: 'a', html: 'a' })).toBe(false);
        expect(client.kept).toHaveLength(1);
    });
});

/* Issue #837 - of a picture the clipboard has no room for the HTML has only the
   name. This browser keeps the picture, under a name the copy gets. */
describe('a picture that is too large for the clipboard', () => {
    const LARGE =
        '<p>ab<img src="" data-rel-id="nge_img_2" data-nge-media="too-large"' +
        ' data-nge-media-fp="a2363e9fc3ce9450" width="160" height="100"></p>';
    const nameIn = (html: string | undefined): string | undefined =>
        /<img data-nge-media-copy="([0-9a-f-]{36})"/.exec(html ?? '')?.[1];

    it('is kept by this browser once the copy is on the clipboard', async () => {
        const client = fakeClient(payload('ab', LARGE));
        await copy(client as never);
        const html = written[0]!.text['text/html']!;
        const [kept] = client.kept;
        expect(nameIn(html)).toBe(kept!.copy);
        expect(kept).toEqual({ copy: kept!.copy, html, after: 1 });
    });

    it('is kept in the trusted copy event too', () => {
        const data = new Map<string, string>();
        const e = { clipboardData: { setData: (t: string, v: string) => void data.set(t, v) } };
        const client = fakeClient(payload('', ''));
        writeSync(client, e as never, { plain: 'ab', html: LARGE });
        expect(nameIn(data.get('text/html'))).toBe(client.kept[0]!.copy);
    });

    it('is kept before a cut deletes it', async () => {
        const client = fakeClient(payload('ab', LARGE));
        const order: string[] = [];
        const keep = client.keepPictures;
        client.keepPictures = (name, html) => {
            order.push(...client.dispatched.map((c) => String(c.type)), 'keep');
            keep(name, html);
        };
        await cut(client as never);
        expect(order).toEqual(['GET_SELECTION_AS_CLIPBOARD', 'keep']);
    });

    it('is not kept when nothing reached the clipboard: the copy before is still there', async () => {
        refuse = () => true;
        const client = fakeClient(payload('', LARGE));
        await expect(copy(client as never)).rejects.toThrow('clipboard write blocked');
        expect(client.kept).toEqual([]);
    });

    it('is kept from the hidden text too, which only this page pastes', async () => {
        const hidden = LARGE.replace('nge_img_2', 'nge_img_3');
        const reply = payload('ab', LARGE) as unknown as Record<string, unknown>;
        const client = fakeClient({ ...reply, own_html: LARGE + hidden } as unknown as Event);
        await copy(client as never);
        const html = written[0]!.text['text/html']!;
        expect(html).not.toContain('nge_img_3');
        expect(client.kept[0]!.html).toContain('nge_img_3');
        expect(nameIn(client.kept[0]!.html)).toBe(nameIn(html));
    });
});

describe('copy (the async path)', () => {
    it('copies a picture-only selection: its HTML, an empty plain text and the PNG', async () => {
        const client = fakeClient(payload('', PICTURE_HTML, pngMedia));
        await copy(client as never);
        expect(written).toHaveLength(1);
        expect(written[0]!.types.sort()).toEqual(['image/png', 'text/html', 'text/plain']);
        expect(written[0]!.text).toEqual({ 'text/plain': '', 'text/html': PICTURE_HTML });
        expect(written[0]!.bytes['image/png']).toEqual([...PNG]);
    });

    it('writes no image/png when the copy holds text besides the picture', async () => {
        const client = fakeClient(payload('ab', PICTURE_HTML.replace('<p>', '<p>ab'), pngMedia));
        await copy(client as never);
        expect(written[0]!.types.sort()).toEqual(['text/html', 'text/plain']);
        expect(written[0]!.text['text/plain']).toBe('ab');
    });

    it('retries without the picture flavour before falling back to plain text', async () => {
        refuse = (types) => types.includes('image/png');
        const client = fakeClient(payload('', PICTURE_HTML, pngMedia));
        await copy(client as never);
        expect(written).toHaveLength(1);
        expect(written[0]!.types.sort()).toEqual(['text/html', 'text/plain']);
        expect(written[0]!.text['text/html']).toBe(PICTURE_HTML);
        expect(writeText).toEqual([]);
    });

    it('falls back to plain text when no rich write is allowed', async () => {
        refuse = () => true;
        await copy(fakeClient(payload('ab', '<p>ab</p>')) as never);
        expect(written).toEqual([]);
        expect(writeText).toEqual(['ab']);
    });

    it('writes nothing for an empty selection', async () => {
        await copy(fakeClient(payload('', '')) as never);
        expect(written).toEqual([]);
        expect(writeText).toEqual([]);
    });
});

describe('cut', () => {
    it('cuts a picture-only selection: written first, then deleted', async () => {
        const client = fakeClient(payload('', PICTURE_HTML, pngMedia));
        await cut(client as never);
        expect(written).toHaveLength(1);
        expect(client.dispatched.map((c) => c.type)).toEqual([
            'GET_SELECTION_AS_CLIPBOARD',
            'DELETE_AT_CARET',
        ]);
    });

    it('never deletes pictures it could not write: no empty plain-text fallback', async () => {
        refuse = () => true;
        const client = fakeClient(payload('', PICTURE_HTML, pngMedia));
        await expect(cut(client as never)).rejects.toThrow('clipboard write blocked');
        expect(writeText, 'an empty plain text is no copy of a picture').toEqual([]);
        expect(client.dispatched.map((c) => c.type)).toEqual(['GET_SELECTION_AS_CLIPBOARD']);
    });

    it('deletes nothing for an empty selection', async () => {
        const client = fakeClient(payload('', ''));
        await cut(client as never);
        expect(client.dispatched.map((c) => c.type)).toEqual(['GET_SELECTION_AS_CLIPBOARD']);
    });
});

describe('pictureFlavour', () => {
    it('is the PNG of a lone PNG picture with no text, else nothing', async () => {
        const blob = pictureFlavour({ plain: '', html: PICTURE_HTML, media: pngMedia });
        expect(blob?.type).toBe('image/png');
        expect([...new Uint8Array(await blob!.arrayBuffer())]).toEqual([...PNG]);
        const jpeg = [{ key: 'k', content_type: 'image/jpeg', data: PNG }];
        expect(pictureFlavour({ plain: '', html: 'x', media: jpeg })).toBeNull();
        expect(pictureFlavour({ plain: '', html: 'x', media: [...pngMedia, ...pngMedia] })).toBeNull();
        expect(pictureFlavour({ plain: 'a', html: 'x', media: pngMedia })).toBeNull();
        expect(pictureFlavour({ plain: '', html: 'x' })).toBeNull();
    });
});

/* `writeRich` is the tier ladder both `copy` and `cut` use. */
describe('writeRich', () => {
    it('rejects with ClipboardWriteError only when every tier failed', async () => {
        refuse = () => true;
        vi.stubGlobal('navigator', {
            clipboard: {
                write: async () => {
                    throw new Error('no');
                },
                writeText: async () => {
                    throw new Error('no');
                },
            },
        });
        const client = fakeClient(payload('', ''));
        await expect(writeRich(client, { plain: 'a', html: '<p>a</p>' })).rejects.toThrow(
            'clipboard write blocked',
        );
    });
});
