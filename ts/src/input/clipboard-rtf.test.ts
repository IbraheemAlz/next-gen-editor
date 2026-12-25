/* Issue #806 — the pictures of a text copied in Word are in the RTF of the same
 * copy, which only a `paste` event has. */
import { afterEach, expect, it, vi } from 'vitest';
import type { PictureLeftOut } from '@nge/core/paste-notes';
import type { Command, Event, PastedPicture } from '../engine/types';
import { paste } from './clipboard';

const HTML = '<p>a<img width=30 src="file:///C:/x/clip_image002.png">b</p>';
const NAME = 'file:///C:/x/clip_image002.png';
const RTF = '{\\rtf1 a{\\pict 00}b}';
const PICTURE: PastedPicture = { name: NAME, bytes: new Uint8Array([1, 2]) };
const MISSING = [
    { reason: 'LINKED_FILE', count: 2 },
    { reason: 'NO_DATA', count: 1 },
];

function shell(read: () => Promise<PastedPicture[]> = async () => [PICTURE]) {
    const sent: Command[] = [];
    const asked: string[][] = [];
    const told: PictureLeftOut[][] = [];
    const client = {
        dispatch: async (cmd: Command): Promise<Event> => {
            sent.push(cmd);
            const pictures_not_pasted = 'media' in cmd ? [] : MISSING;
            return { type: 'SELECTION_CHANGED', pictures_not_pasted } as unknown as Event;
        },
        rtfPictures: (...what: [string, string]) => {
            asked.push(what);
            return read();
        },
        reportPasteNotes: (notes: PictureLeftOut[]) => void told.push(notes),
    };
    return { client, sent, asked, told };
}

const transfer = (flavours: Record<string, string>, files: File[] = []): DataTransfer =>
    ({
        types: Object.keys(flavours),
        items: files.map((file) => ({ kind: 'file', type: file.type, getAsFile: () => file })),
        getData: (type: string) => flavours[type] ?? '',
    }) as unknown as DataTransfer;

afterEach(() => void vi.unstubAllGlobals());

it('they are read out of it and go in with the text', async () => {
    const { client, sent, asked, told } = shell();
    const data = transfer({ 'text/plain': 'ab', 'text/html': HTML, 'text/rtf': RTF });
    await paste(client, { data });
    expect(asked).toEqual([[RTF, HTML]]);
    expect(sent).toEqual([{ type: 'PASTE_HTML', html: HTML, media: [PICTURE] }]);
    expect(told).toEqual([]);
});

it('one that cannot be read leaves the text', async () => {
    vi.spyOn(console, 'warn').mockImplementation(() => undefined);
    const { client, sent, told } = shell(() => Promise.reject(new Error('no')));
    const data = transfer({ 'text/plain': 'ab', 'text/html': HTML, 'text/rtf': RTF });
    await paste(client, { data });
    expect(sent).toEqual([{ type: 'PASTE_HTML', html: HTML }]);
    expect(told, 'the engine says it').toEqual([]);
    vi.restoreAllMocks();
});

it('nobody waits for an RTF that is not needed', () => {
    const { client, sent, asked } = shell();
    for (const [html, rtf] of [
        ['<p>text</p>', RTF],
        ['<p>a<img src="data:image/png;base64,AAAA">b</p>', RTF],
        [HTML, ''],
    ] as const) {
        void paste(client, { data: transfer({ 'text/html': html, 'text/rtf': rtf }) });
        expect(sent.pop(), 'in the task of the event').toEqual({ type: 'PASTE_HTML', html });
    }
    expect(asked).toEqual([]);
});

it('a picture alone comes from it, or is what the screen showed', async () => {
    const file = new File([new Uint8Array(3)], 'image.png', { type: 'image/png' });
    const flavours = { 'text/html': HTML.replace(/[ab]?<\/?p>[ab]?/g, ''), 'text/rtf': RTF };
    const { client, sent } = shell();
    await paste(client, { data: transfer(flavours, [file]) });
    expect(sent).toMatchObject([{ type: 'PASTE_HTML', media: [PICTURE] }]);

    const without = shell(async () => []);
    vi.stubGlobal('createImageBitmap', () => Promise.reject(new Error('no picture')));
    await paste(without.client, { data: transfer(flavours, [file]) });
    expect(without.asked).toHaveLength(1);
    expect(without.told).toEqual([[{ reason: 'UNSUPPORTED_FORMAT', count: 1 }]]);
});

it('a button that gets none says what brings them', async () => {
    const types = ['text/html'];
    const items = [{ types, getType: async () => new Blob([HTML], { type: 'text/html' }) }];
    vi.stubGlobal('navigator', { clipboard: { read: async () => items } });
    const { client, sent, told } = shell();
    await paste(client);
    expect(sent).toEqual([{ type: 'PASTE_HTML', html: HTML }]);
    expect(told).toEqual([
        [
            { reason: 'BY_KEY', count: 2 },
            { reason: 'NO_DATA', count: 1 },
        ],
    ]);
});
