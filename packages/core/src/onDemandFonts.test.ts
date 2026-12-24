/* Issues #861 / #763 - which face is fetched for a character no loaded face
 * draws, and that the registry fetches each once, repaints once and tells a
 * PDF export when it is done. */
import { afterEach, describe, expect, it, vi } from 'vitest';
import { createEffect, createRoot } from 'solid-js';
import { createFontRegistry } from './createFontRegistry';
import { parseUnicodeRanges, planOnDemand, type OnDemandFont } from './onDemandFonts';
import type { Command, Event } from './types';

const FACES: OnDemandFont[] = [
    { id: 'emoji', url: 'e.ttf', ranges: 'U+2714,U+1F600-1F64F', color: true },
    { id: 'symbols', url: 's.ttf', ranges: 'U+20E3,U+2700-27BF' },
    { id: 'more', url: 'm.ttf', ranges: 'U+20E3,U+2460-24FF' },
];

describe('planOnDemand (#763)', () => {
    it('reads CSS unicode ranges and skips junk', () => {
        expect(parseUnicodeRanges('U+2714, u+27a0-27BF,nope,U+30-20')).toEqual([
            [0x2714, 0x2714],
            [0x27a0, 0x27bf],
        ]);
    });

    it('asks a text face for text and a colour face for emoji', () => {
        const none = new Set<string>();
        expect(planOnDemand({ text: '✔', emoji: '' }, FACES, none).load).toEqual(['symbols']);
        expect(planOnDemand({ text: '', emoji: '✔' }, FACES, none).load).toEqual(['emoji']);
        /* Only the emoji face has it: better than a box. */
        expect(planOnDemand({ text: '😀', emoji: '' }, FACES, none).load).toEqual(['emoji']);
    });

    it('goes on to the next face, then gives up', () => {
        const report = { text: '\u20e3', emoji: '' };
        expect(planOnDemand(report, FACES, new Set()).load).toEqual(['symbols']);
        expect(planOnDemand(report, FACES, new Set(['symbols'])).load).toEqual(['more']);
        expect(planOnDemand(report, FACES, new Set(['symbols', 'more']))).toEqual({
            load: [],
            unavailable: '\u20e3',
        });
        expect(planOnDemand({ text: '中文中', emoji: '' }, FACES, new Set()).unavailable).toBe('中文');
    });

    it('asks for the text look of a picture, and calls no picture missing', () => {
        const emoji = new Set(['emoji']);
        const check = { text: '✔', emoji: '' };
        expect(planOnDemand(check, FACES, emoji, emoji).load).toEqual(['symbols']);
        /* No text face has the smile: it stays a picture ... */
        const smile = { text: '😀', emoji: '' };
        expect(planOnDemand(smile, FACES, emoji, emoji)).toEqual({ load: [], unavailable: '' });
        /* ... or a box, when the colour face could not be fetched. */
        expect(planOnDemand(smile, FACES, emoji).unavailable).toBe('😀');
    });
});

function harness(fail: string[] = [], onLoad: () => Promise<void> = async () => undefined) {
    vi.stubGlobal(
        'fetch',
        vi.fn(async (url: string) => {
            if (url.endsWith('fonts.json')) {
                const manifest = { defaults: [], fonts: [], on_demand: FACES };
                return { ok: true, status: 200, json: async () => manifest };
            }
            const ok = !fail.some((f) => url.endsWith(f));
            return { ok, status: ok ? 200 : 404, arrayBuffer: async () => new ArrayBuffer(4) };
        }),
    );
    vi.stubGlobal('document', { baseURI: 'http://localhost/' });
    vi.spyOn(console, 'warn').mockImplementation(() => undefined);
    const sent: Command[] = [];
    let emit: (e: Event) => void = () => undefined;
    const registry = createFontRegistry({
        dispatch: async (cmd) => {
            sent.push(cmd);
            if (cmd.type === 'LOAD_FONT') await onLoad();
            return { type: 'PONG' } as Event;
        },
        subscribe: (fn) => {
            emit = fn;
            return () => undefined;
        },
    });
    const miss = (text: string, emoji = '') => emit({ type: 'MISSING_GLYPHS', text, emoji });
    const asked = () => sent.map((c) => (c.type === 'LOAD_FONT' ? c.id : c.type));
    return { registry, miss, asked, emit: (e: Event) => emit(e) };
}

describe('FontRegistry on demand (#763)', () => {
    afterEach(() => {
        vi.unstubAllGlobals();
        vi.restoreAllMocks();
    });

    it('loads what a report needs, then repaints once', async () => {
        const { registry, miss, asked } = harness();
        expect(registry.loading()).toBe(false);
        expect(await registry.settled()).toBe(false);
        miss('✔①', '😀');
        expect(registry.loading()).toBe(true);
        expect(await registry.settled()).toBe(true);
        expect(registry.loading()).toBe(false);
        expect(asked().sort()).toEqual(['REQUEST_PAINT', 'emoji', 'more', 'symbols']);
        expect(asked().at(-1)).toBe('REQUEST_PAINT');
        expect(await registry.settled()).toBe(false);
    });

    it('asks for a face once, whether it helped or failed', async () => {
        const { registry, miss, asked } = harness(['s.ttf']);
        const keycap = '\u20e3';
        /* The symbols face cannot be fetched: the next one is asked. */
        miss(keycap);
        expect(await registry.settled()).toBe(true);
        expect(asked()).toEqual(['more', 'REQUEST_PAINT']);
        expect(registry.unavailable()).toBe('');
        /* The engine still misses it: that face did not help either. */
        miss(keycap);
        expect(await registry.settled()).toBe(false);
        expect(registry.unavailable()).toBe(keycap);
    });

    it('says what no face has when the last one cannot be fetched', async () => {
        const { registry, miss, asked } = harness(['m.ttf']);
        miss('①✔');
        expect(await registry.settled()).toBe(true);
        expect(asked()).toEqual(['symbols', 'REQUEST_PAINT']);
        expect(registry.unavailable()).toBe('①');
    });

    it('keeps the list to the open document and the faces it has', async () => {
        const { registry, miss, emit } = harness();
        const other = { type: 'PONG' } as Event;
        miss('✔中');
        await registry.settled();
        expect(registry.unavailable()).toBe('中');
        /* The report of an opened document comes right before its reply. */
        emit(other);
        miss('ก');
        emit({ type: 'DOCUMENT_LOADED' } as Event);
        await registry.settled();
        expect(registry.unavailable()).toBe('ก');
        emit(other);
        emit({ type: 'FONT_LOADED' } as Event);
        expect(registry.unavailable()).toBe('');
    });

    it('tells the list of another document anew, also when it is the same', async () => {
        const { registry, miss, emit } = harness();
        const told: string[] = [];
        const stop = createRoot((dispose) => {
            createEffect(() => told.push(registry.unavailable()));
            return dispose;
        });
        miss('中');
        await registry.settled();
        emit({ type: 'PONG' } as Event);
        miss('中');
        await registry.settled();
        emit({ type: 'DOCUMENT_LOADED' } as Event);
        expect(told).toEqual(['', '中', '', '中']);
        stop();
    });

    it('does not cry wolf while the boot faces are on their way', async () => {
        let arrive: () => void = () => undefined;
        const { registry, miss, emit } = harness([], () => new Promise((r) => (arrive = () => r())));
        const boot = registry.ensureFont('more');
        await vi.waitFor(() => expect(registry.stateOf('more')).toBe('loading'));
        miss('ب');
        await registry.settled();
        expect(registry.unavailable()).toBe('');
        await vi.waitFor(() => arrive());
        emit({ type: 'PONG' } as Event);
        emit({ type: 'FONT_LOADED' } as Event);
        await vi.waitFor(() => {
            arrive();
            expect(registry.stateOf('more')).toBe('loaded');
        });
        await boot;
        expect(registry.unavailable()).toBe('');
    });

    it('forgets everything with a recovered engine', async () => {
        const { registry, miss, asked } = harness();
        miss('✔中');
        await registry.settled();
        registry.reset();
        expect(registry.unavailable()).toBe('');
        miss('✔');
        expect(await registry.settled()).toBe(true);
        expect(asked()).toEqual(['symbols', 'REQUEST_PAINT', 'symbols', 'REQUEST_PAINT']);
    });
});
