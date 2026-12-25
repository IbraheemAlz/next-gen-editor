/* Issue #907 - the fonts of this computer: when the user is asked, which file
 * answers to which name, and one font cut out of a collection. A "font" is the
 * text of its name; the scripted engine takes everything and says after each
 * what the document still lacks. */
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { createFontRegistry } from './createFontRegistry';
import { fontsIn, oneFont } from './fontCollection';
import { replacedFontNotice } from './missingFontNotice';
import { spelled } from './namedFaces';
import type { Command, Event } from './types';

const FONTS = [
    { id: 'sans', label: 'Sans', url: 'sans.ttf' },
    { id: 'cairo', label: 'Cairo', url: 'cairo.ttf' },
];
const font = (family: string, style = 'Regular') => ({
    family,
    style,
    fullName: style === 'Regular' ? family : `${family} ${style}`,
    postscriptName: `${family}-${style}`.replaceAll(' ', ''),
    blob: async () => new Blob([`${family} ${style}`]),
});
const COMPUTER = [
    font('Sakkal Majalla', 'Bold'),
    font('Sakkal Majalla'),
    font('Segoe UI'),
    font('Segoe UI', 'Light'),
    font('Impact', 'Condensed'),
    font('Cairo'),
    font('Microsoft YaHei'),
];

/** A page whose browser has fonts; `state` is what the user has said before. */
function page(state: 'prompt' | 'granted' | 'denied', answer: object[] = COMPUTER) {
    const permission = Object.assign(new EventTarget(), { state });
    vi.stubGlobal('navigator', { permissions: { query: async () => permission } });
    const query = vi.fn(async () => answer);
    vi.stubGlobal('queryLocalFonts', query);
    const loaded: string[] = [];
    let emit: (e: Event) => void = () => undefined;
    let lacks = { families: [] as string[], text: '' };
    const missing = (families: string[], text = '', replaced: string[] = []) =>
        emit({ type: 'MISSING_GLYPHS', text, emoji: '', families, replaced });
    const tell = (type: 'DOCUMENT_LOADED' | 'FONT_LOADED') => {
        const { families, text } = lacks;
        /* Calibri has a stand-in of its widths. */
        const replaced = families.filter((family) => family !== 'Calibri');
        if (families.length > 0 || text !== '') missing(families, text, replaced);
        const reply = { type } as unknown as Event;
        emit(reply);
        return reply;
    };
    const registry = createFontRegistry({
        dispatch: async (cmd: Command) => {
            if (cmd.type !== 'LOAD_FONT') return { type: 'PONG' } as Event;
            const text = new TextDecoder().decode(cmd.bytes);
            loaded.push(cmd.id.startsWith('local:') ? text : cmd.id);
            const is = (family: string) =>
                spelled(loaded.at(-1)!).replace(/-(regular|bold)$/, '') === spelled(family);
            lacks = {
                ...lacks,
                families: lacks.families.filter((family) => !is(family)),
                text: is('Microsoft YaHei') ? '' : lacks.text,
            };
            return tell('FONT_LOADED');
        },
        subscribe: (fn) => {
            emit = fn;
            return () => undefined;
        },
    });
    const opens = async (families: string[], text = '') => {
        lacks = { families, text };
        tell('DOCUMENT_LOADED');
        await registry.settled();
    };
    return { registry, query, loaded, permission, missing, opens };
}

beforeEach(() => {
    vi.stubGlobal(
        'fetch',
        vi.fn(async (url: string) =>
            url.endsWith('fonts.json')
                ? { ok: true, status: 200, json: async () => ({ defaults: [], fonts: FONTS }) }
                : { ok: true, status: 200, arrayBuffer: async () => new ArrayBuffer(4) },
        ),
    );
    vi.stubGlobal('document', { baseURI: 'http://localhost/', visibilityState: 'visible' });
});
afterEach(() => {
    vi.unstubAllGlobals();
    vi.restoreAllMocks();
});

describe('the fonts of this computer (#907)', () => {
    it('are asked for by name, once, and only for a document that lacks some', async () => {
        const at = page('prompt');
        await vi.waitFor(() => expect(at.registry.computer.askable()).toBe(true));
        expect(at.query).not.toHaveBeenCalled();
        /* Typed or pasted: no question. */
        at.missing(['Dubai'], '', ['Dubai']);
        await at.registry.settled();
        expect(at.registry.replaced()).toEqual([]);

        await at.opens(['Sakkal Majalla', 'Calibri', 'Arial', 'Cairo']);
        /* Cairo is one of ours. */
        expect(at.registry.replaced()).toEqual(['Sakkal Majalla', 'Arial']);
        expect(at.registry.groups()).toEqual([]);

        await at.registry.computer.use();
        await at.registry.settled();
        expect(at.registry.computer.askable()).toBe(false);
        expect(at.loaded).toEqual([
            'cairo',
            'Sakkal Majalla Bold',
            'Sakkal Majalla Regular',
        ]);
        expect(at.registry.replaced()).toEqual(['Arial']);
        expect(at.registry.groups().map((g) => [g.label, g.fonts.map((f) => f.label)])).toEqual([
            ['On this computer', ['Impact', 'Microsoft YaHei', 'Sakkal Majalla', 'Segoe UI']],
        ]);
    });

    it('come without a question once allowed, again after a crash too', async () => {
        const at = page('granted');
        await vi.waitFor(() => expect(at.registry.groups()).toHaveLength(1));
        expect(at.registry.computer.askable()).toBe(false);
        await at.opens(['segoe-ui-light']);
        expect(at.loaded).toEqual(['Segoe UI Light']);
        at.registry.reset();
        await at.opens(['segoe-ui-light']);
        expect(at.loaded).toEqual(['Segoe UI Light', 'Segoe UI Light']);
        expect(at.query).toHaveBeenCalledTimes(1);

        expect(at.registry.stateOf('impact')).toBe('idle');
        expect(at.registry.nameOf('sakkal-majalla')).toBe('Sakkal Majalla');
        await at.registry.bringFont('impact');
        expect(at.loaded.at(-1)).toBe('Impact Condensed');
        expect(at.registry.isLoaded('impact')).toBe(true);
    });

    it('draw a writing no font here has', async () => {
        const at = page('prompt');
        await at.opens([], '中');
        expect(at.registry.unavailable()).toBe('中');
        await at.registry.computer.use();
        await at.registry.settled();
        expect(at.loaded).toEqual(['Microsoft YaHei Regular']);
        expect(at.registry.unavailable()).toBe('');
    });

    it('are left alone after a "no", and in a browser without them', async () => {
        const no = page('prompt', []);
        await vi.waitFor(() => expect(no.registry.computer.askable()).toBe(true));
        await no.registry.computer.use();
        expect(no.registry.computer.askable()).toBe(false);
        expect(no.registry.groups()).toEqual([]);

        const denied = page('denied');
        await denied.opens(['Dubai']);
        expect(denied.registry.computer.askable()).toBe(false);
        expect(denied.query).not.toHaveBeenCalled();
    });

    it('come into a page that was in the background, or whose neighbour asked', async () => {
        const events = new EventTarget();
        const hidden = Object.assign(events, { baseURI: 'http://localhost/', visibilityState: 'hidden' });
        vi.stubGlobal('document', hidden);
        const at = page('prompt');
        await vi.waitFor(() => expect(at.registry.computer.askable()).toBe(true));
        at.permission.state = 'granted';
        at.permission.dispatchEvent(new Event('change'));
        expect(at.query).not.toHaveBeenCalled();
        hidden.visibilityState = 'visible';
        hidden.dispatchEvent(new Event('visibilitychange'));
        await vi.waitFor(() => expect(at.registry.groups()).toHaveLength(1));
    });

    it('are named in one line', () => {
        expect(replacedFontNotice([], true)).toBeUndefined();
        const two = replacedFontNotice(['sakkal-majalla', 'Dubai'], false);
        expect(two?.title).toBe(
            'This document uses “Sakkal Majalla” and “Dubai”, shown with other fonts',
        );
        expect(replacedFontNotice(['A', 'B', 'C', 'D', 'E'], true)?.title).toBe(
            'This document uses “A”, “B”, “C”, and 2 more, shown with other fonts',
        );
    });

    it('can be had as files, in every browser', () => {
        const [here, there] = [true, false].map((ask) => replacedFontNotice(['Dubai'], ask)!);
        expect(here!.detail).toContain('the browser asks you once');
        expect(there!.detail).toBe('Lines and pages may break elsewhere.');
        for (const notice of [here!, there!]) {
            expect(notice.action).toMatch(/^If you have the font file, choose it here\./);
        }
        expect(replacedFontNotice(['Dubai', 'Tajawal'], false)!.action).toMatch(
            /^If you have the font files, choose them here\./,
        );
    });
});

/* A collection of two fonts that share a table, as `msyh.ttc` does. */
function collection(): Uint8Array {
    const ascii = (s: string) => [...s].map((c) => c.charCodeAt(0));
    const u16 = (n: number) => [n >> 8, n & 255];
    const u32 = (n: number) => [...u16(n >>> 16), ...u16(n & 65535)];
    const name = (ps: string) => {
        const wide = [...ps].flatMap((c) => [0, c.charCodeAt(0)]);
        return [...u16(0), ...u16(1), ...u16(18), ...u16(3), ...u16(1), ...u16(1033), ...u16(6),
            ...u16(wide.length), ...u16(0), ...wide];
    };
    const [one, two, shared] = [name('First'), name('Other'), ascii('glyphs!')];
    const heads = [20, 20 + 44];
    const at = [108, 108 + one.length, 108 + one.length + two.length];
    const directory = (from: number, length: number) => [
        ...u32(0x10000), ...u16(2), ...u16(0), ...u16(0), ...u16(0),
        ...ascii('glyf'), ...u32(0), ...u32(at[2]!), ...u32(shared.length),
        ...ascii('name'), ...u32(0), ...u32(from), ...u32(length),
    ];
    return new Uint8Array([
        ...ascii('ttcf'), ...u32(0x10000), ...u32(2), ...u32(heads[0]!), ...u32(heads[1]!),
        ...directory(at[0]!, one.length), ...directory(at[1]!, two.length),
        ...one, ...two, ...shared,
    ]);
}

describe('oneFont (#907)', () => {
    it('cuts the face out by its name, whole and by itself', () => {
        const file = collection();
        const cut = oneFont(file, 'Other');
        const view = new DataView(cut.buffer);
        expect([view.getUint32(0), view.getUint16(4)]).toEqual([0x10000, 2]);
        const table = (row: number) => {
            const at = 12 + 16 * row;
            return cut.subarray(view.getUint32(at + 8), view.getUint32(at + 8) + view.getUint32(at + 12));
        };
        expect(String.fromCharCode(...table(0))).toBe('glyphs!');
        expect(String.fromCharCode(...table(1).filter((b) => b > 31))).toBe('Other');
        /* A name nobody has gives the first one. */
        expect(String.fromCharCode(...oneFont(file, '?')).replace(/\0/g, '')).toContain('First');
        /* A single font stays what it is. */
        expect(oneFont(cut, 'x')).toBe(cut);
    });

    it('gives every font of a file while there is room, and the first in any case', () => {
        const file = collection();
        const all = fontsIn(file, 1_000);
        expect(all).toEqual([oneFont(file, 'First'), oneFont(file, 'Other')]);
        const [first] = all as [Uint8Array];
        expect(fontsIn(file, first.length + 1)).toEqual([first]);
        expect(fontsIn(file, 0)).toEqual([first]);
        expect(fontsIn(first, 0), 'a single font').toEqual([first]);
        for (let length = 4; length < file.length; length += 1) {
            expect(() => fontsIn(file.subarray(0, length), 1_000)).toThrow(RangeError);
        }
    });

    it('ends with a damaged file', () => {
        const file = collection();
        for (let length = 4; length < file.length; length += 1) {
            expect(() => oneFont(file.subarray(0, length), 'Other')).toThrow(RangeError);
        }
        /* A table that is the whole file, beside another one. */
        const view = new DataView(file.buffer);
        for (const row of [32, 76]) {
            view.setUint32(row + 8, 0);
            view.setUint32(row + 12, file.length);
        }
        expect(() => oneFont(file, 'Other')).toThrow('on top of each other');
    });
});
