/* Issues #861 / #763 - which face is fetched for a character no loaded face
 * draws, and that the registry fetches each once, repaints once and tells a
 * PDF export when it is done. */
import { afterEach, describe, expect, it, vi } from 'vitest';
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
});

function harness(fail: string[] = []) {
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
        expect(await registry.settled()).toBe(false);
        miss('✔①', '😀');
        expect(await registry.settled()).toBe(true);
        expect(asked().sort()).toEqual(['REQUEST_PAINT', 'emoji', 'more', 'symbols']);
        expect(asked().at(-1)).toBe('REQUEST_PAINT');
        expect(await registry.settled()).toBe(false);
    });

    it('asks for a face once, whether it helped or failed', async () => {
        const { registry, miss, asked } = harness(['s.ttf']);
        miss('✔');
        expect(await registry.settled()).toBe(false);
        miss('✔');
        expect(await registry.settled()).toBe(true);
        expect(asked()).toEqual(['emoji', 'REQUEST_PAINT']);
        miss('✔');
        expect(await registry.settled()).toBe(false);
        expect(registry.unavailable()).toBe('✔');
    });

    it('forgets everything with a recovered engine and the list with a document', async () => {
        const { registry, miss, asked, emit } = harness();
        miss('✔中');
        await registry.settled();
        expect(registry.unavailable()).toBe('中');
        emit({ type: 'DOCUMENT_LOADED' } as Event);
        expect(registry.unavailable()).toBe('');
        registry.reset();
        miss('✔');
        expect(await registry.settled()).toBe(true);
        expect(asked()).toEqual(['symbols', 'REQUEST_PAINT', 'symbols', 'REQUEST_PAINT']);
    });
});
