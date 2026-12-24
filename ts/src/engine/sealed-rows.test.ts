/* Issue #446 - the boxes only one tab opens (`sealed-rows.ts`). Node has the
 * browser's WebCrypto; the tab's `sessionStorage` is a stand-in. */
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import type { Command } from '../../../crates/engine-wasm/pkg/engine_wasm.js';
import {
    isSealed,
    opensHere,
    seal,
    sealCommand,
    setRowKey,
    tabRowKey,
    unseal,
    unsealCommand,
} from './sealed-rows';

const text = (s: string): Uint8Array => new TextEncoder().encode(s);
const shows = (bytes: ArrayBuffer | Uint8Array, s: string): boolean =>
    Buffer.from(bytes as ArrayBuffer).includes(s);

/** The storage of one tab. */
function tabStorage(): void {
    const kept = new Map<string, string>();
    vi.stubGlobal('sessionStorage', {
        getItem: (k: string) => kept.get(k) ?? null,
        setItem: (k: string, v: string) => void kept.set(k, v),
    });
}

beforeEach(async () => {
    tabStorage();
    setRowKey(await tabRowKey());
});
afterEach(() => vi.unstubAllGlobals());

describe('a sealed command', () => {
    const sent: Command[] = [
        { type: 'INSERT_TEXT', text: 'Zebra, مرحبا, \u{1f98a}' } as Command,
        { type: 'PASTE_HTML', html: '<b>Zebra</b>', plain: 'Zebra' } as Command,
        {
            type: 'OPEN_DOCUMENT',
            name: 'Zebra.docx',
            bytes: new Uint8Array([0, 1, 254, 255]),
        } as unknown as Command,
        /* Two files in one, one of them empty, and a list. */
        {
            type: 'TWO',
            parts: [{ bytes: new Uint8Array([7]) }, { bytes: new Uint8Array(0) }],
            on: [true, null, 1.5, 'x'],
        } as unknown as Command,
        /* The engine refuses these numbers, and a replay must meet the same. */
        { type: 'HIT_TEST', x: Number.NaN, y: Number.NEGATIVE_INFINITY } as unknown as Command,
    ];

    it.each(sent)('comes back as it was sent: $type', async (cmd) => {
        const box = await sealCommand(cmd);
        expect(await unsealCommand(box)).toEqual(cmd);
    });

    it('shows nothing of itself', async () => {
        const { box, iv } = await sealCommand(sent[0]!);
        expect(shows(box, 'Zebra') || shows(iv, 'Zebra')).toBe(false);
        expect(shows(box, 'INSERT_TEXT')).toBe(false);
    });

    it('is another box each time', async () => {
        const [a, b] = [await sealCommand(sent[0]!), await sealCommand(sent[0]!)];
        expect(new Uint8Array(a.box)).not.toEqual(new Uint8Array(b.box));
        expect(a.iv).not.toEqual(b.iv);
    });

    it('that never was sealed is read as it stands', async () => {
        expect(await unsealCommand(sent[0]!)).toBe(sent[0]);
        const bytes = text('Zebra');
        expect(await unseal(bytes)).toBe(bytes);
        expect(isSealed(bytes)).toBe(false);
        expect(opensHere(bytes)).toBe(true);
    });
});

describe('who opens a box', () => {
    it('the tab that wrote it, also after a reload', async () => {
        const box = await seal(text('Zebra'));
        setRowKey(await tabRowKey());
        expect(opensHere(box)).toBe(true);
        expect(await unseal(box)).toEqual(text('Zebra'));
    });

    it('no other tab', async () => {
        const box = await seal(text('Zebra'));
        tabStorage();
        setRowKey(await tabRowKey());
        expect(opensHere(box)).toBe(false);
        expect(await unseal(box)).toBeUndefined();
    });

    it('nobody, once a byte of it changed', async () => {
        const sealed = await seal(text('Zebra'));
        new Uint8Array(sealed.box)[0]! ^= 1;
        expect(await unseal(sealed)).toBeUndefined();
        expect(await unsealCommand(sealed)).toBeUndefined();
    });

    it('nobody without a key, and nothing is written without one', async () => {
        const box = await seal(text('Zebra'));
        setRowKey(undefined);
        expect(await unseal(box)).toBeUndefined();
        await expect(seal(text('Zebra'))).rejects.toThrow('no key');
    });
});

describe('the key of a tab', () => {
    it('cannot be read out of its handle', async () => {
        const { key } = await tabRowKey();
        await expect(crypto.subtle.exportKey('raw', key)).rejects.toThrow();
    });

    it.each(['', 'null', '7', '{"id":"a"}', '{"id":"a","key":"AAAA"}', '{"id":"a","key":"%"}'])(
        'is made anew when what is stored is none: %s',
        async (stored) => {
            sessionStorage.setItem('nge.row-key', stored);
            const { id } = await tabRowKey();
            expect(id).not.toBe('a');
            expect((await tabRowKey()).id).toBe(id);
        },
    );

    it('lives in the page where the browser stores nothing', async () => {
        const refuse = (): never => {
            throw new DOMException('blocked', 'SecurityError');
        };
        vi.stubGlobal('sessionStorage', { getItem: refuse, setItem: refuse });
        setRowKey(await tabRowKey());
        expect(await unseal(await seal(text('Zebra')))).toEqual(text('Zebra'));
        /* The reloaded page has another one. */
        const box = await seal(text('Zebra'));
        setRowKey(await tabRowKey());
        expect(await unseal(box)).toBeUndefined();
    });
});
