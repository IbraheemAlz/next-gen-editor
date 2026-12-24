/* Issues #861 / #763 - which face is fetched for a character no loaded face
 * draws, and that the registry fetches each once, repaints with it and tells a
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

    it('fetches the one part of the emoji face that has all of an emoji (#908)', () => {
        const [smile, woman, man, heart, rocket, elephant] = ['😀', '👩', '👨', '❤', '🚀', '🐘'];
        const parts: OnDemandFont[] = [
            { id: 'faces', url: '1.ttf', ranges: 'U+2764,U+1F600-1F64F', color: true },
            { id: 'work', url: '2.ttf', ranges: 'U+1F468-1F469,U+1F680', color: true },
            { id: 'couples', url: '3.ttf', ranges: 'U+2764,U+1F468-1F469', color: true },
            { id: 'animals', url: '4.ttf', ranges: 'U+1F400-1F43F', color: true },
        ];
        const plan = (emoji_clusters: string[], asked: string[] = []) =>
            planOnDemand(
                { text: '', emoji: [...new Set(emoji_clusters.join(''))].join(''), emoji_clusters },
                parts,
                new Set(asked),
                new Set(asked),
            );
        expect(plan([smile!]).load).toEqual(['faces']);
        expect(plan([`${woman}${rocket}`]).load).toEqual(['work']);
        expect(plan([`${woman}${heart}${man}`]).load).toEqual(['couples']);
        /* Two files would do for the two of them; one does. */
        expect(plan([woman!, `${woman}${heart}${man}`]).load).toEqual(['couples']);
        /* No part has both: each on its own, and nothing is missing then. */
        const unknown = [`${woman}${elephant}`];
        expect(plan(unknown)).toEqual({ load: ['work', 'animals'], unavailable: '' });
        expect(plan(unknown, ['work', 'animals'])).toEqual({ load: [], unavailable: '' });
        expect(plan(['🫪'])).toEqual({ load: [], unavailable: '🫪' });
        /* A plain heart is a picture already: no second part for it. */
        const faces = new Set(['faces']);
        const plain = { text: heart!, emoji: '' };
        expect(planOnDemand(plain, parts, faces, faces)).toEqual({ load: [], unavailable: '' });
        /* An engine that names characters alone. */
        expect(planOnDemand({ text: '', emoji: `${smile}${rocket}` }, parts, new Set()).load).toEqual([
            'faces',
            'work',
        ]);
    });

    it('takes a symbol from the face for formulas last (#1029)', () => {
        const faces: OnDemandFont[] = [
            ...FACES,
            { id: 'math', url: 'm.ttf', ranges: 'U+2208,U+2714' },
        ];
        const math = new Set(['math']);
        const none = new Set<string>();
        const text = (t: string) => ({ text: t, emoji: '' });
        expect(planOnDemand(text('∈✔'), faces, none).load).toEqual(['symbols', 'math']);
        /* A formula brought it: the check mark still gets its own face. */
        expect(planOnDemand(text('∈✔中'), faces, math, math)).toEqual({
            load: ['symbols'],
            unavailable: '中',
        });
    });
});

const MATH = { id: 'math', label: 'Math', url: 'math.ttf' };

function harness(
    fail: string[] = [],
    onLoad: () => Promise<void> = async () => undefined,
    boot: string[] = [],
    faces: OnDemandFont[] = FACES,
) {
    vi.stubGlobal(
        'fetch',
        vi.fn(async (url: string) => {
            if (url.endsWith('fonts.json')) {
                const fonts = boot.map((id) => ({ id, label: id, url: `${id}.ttf` }));
                const manifest = { defaults: boot, fonts, on_demand: faces, math: MATH };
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

    it('loads what a report needs and repaints with each face', async () => {
        const { registry, miss, asked } = harness();
        expect(registry.loading()).toBe(false);
        expect(await registry.settled()).toBe(false);
        miss('✔①', '😀');
        expect(registry.loading()).toBe(true);
        expect(await registry.settled()).toBe(true);
        expect(registry.loading()).toBe(false);
        const paint = 'REQUEST_PAINT';
        expect(asked().at(-1)).toBe(paint);
        expect(asked().sort()).toEqual([paint, paint, paint, 'emoji', 'more', 'symbols']);
        expect(await registry.settled()).toBe(false);
    });

    it('paints the symbols while the emoji are still on their way', async () => {
        const arrive: (() => void)[] = [];
        const { registry, miss, asked } = harness([], () => new Promise((r) => arrive.push(() => r())));
        miss('✔', '😀');
        await vi.waitFor(() => expect(arrive).toHaveLength(2));
        const first = asked()[0];
        arrive[0]!();
        await vi.waitFor(() => expect(asked().at(-1)).toBe('REQUEST_PAINT'));
        expect(registry.loading()).toBe(true);
        expect(registry.isLoaded(first!)).toBe(true);
        arrive[1]!();
        expect(await registry.settled()).toBe(true);
        expect(asked().filter((c) => c === 'REQUEST_PAINT')).toHaveLength(2);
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

    it('waits for the boot faces: what the first one lacks the next one may have', async () => {
        const arrive: (() => void)[] = [];
        const loaded = { type: 'FONT_LOADED' } as Event;
        const begin = async () => {
            const h = harness([], () => new Promise((r) => arrive.push(() => r())), ['boot']);
            const boot = h.registry.loadDefaults();
            await vi.waitFor(() => expect(arrive).toHaveLength(1));
            /* The document is read with one face, the other is on its way. */
            h.miss('✔');
            h.emit(loaded);
            await new Promise((r) => setTimeout(r));
            expect(h.asked()).toEqual(['boot']);
            return { ...h, boot };
        };
        /* The other one has it: nothing is reported with it. */
        const has = await begin();
        has.emit(loaded);
        arrive.shift()?.();
        await has.boot;
        expect(await has.registry.settled()).toBe(false);
        expect(has.asked()).toEqual(['boot']);
        /* The other one lacks it too: now it is worth a download. */
        const lacks = await begin();
        lacks.miss('✔');
        lacks.emit(loaded);
        arrive.shift()?.();
        await lacks.boot;
        await vi.waitFor(() => expect(arrive).toHaveLength(1));
        arrive.shift()?.();
        expect(await lacks.registry.settled()).toBe(true);
        expect(lacks.asked()).toEqual(['boot', 'symbols', 'REQUEST_PAINT']);
    });

    it('loads the face for formulas like any other the document needs', async () => {
        const { registry, miss, asked, emit } = harness();
        const wanted = { type: 'MATH_FONT_WANTED' } as Event;
        /* An export waits for it. */
        emit(wanted);
        expect(registry.loading()).toBe(true);
        expect(await registry.settled()).toBe(true);
        expect(asked()).toEqual(['math', 'REQUEST_PAINT']);
        emit(wanted);
        expect(await registry.settled()).toBe(false);
        expect(asked()).toHaveLength(2);
        /* It is asked for between a document's report and its reply: the
         * report still counts. */
        miss('中');
        emit(wanted);
        emit({ type: 'DOCUMENT_LOADED' } as Event);
        await registry.settled();
        expect(registry.unavailable()).toBe('中');
    });

    it('calls nothing missing that the face for formulas draws (#1029)', async () => {
        /* The engine names it again with the face, before the shell is told
         * that the face is there: a text face might have it. */
        const again = (): Promise<void> => {
            h.miss('∈');
            h.emit({ type: 'FONT_LOADED' } as Event);
            return new Promise((r) => setTimeout(r));
        };
        const faces = [...FACES, { ...MATH, ranges: 'U+2208' }];
        const h = harness([], again, [], faces);
        const told: string[] = [];
        const stop = createRoot((dispose) => {
            createEffect(() => told.push(h.registry.unavailable()));
            return dispose;
        });
        h.miss('∈');
        expect(await h.registry.settled()).toBe(true);
        expect(h.asked()).toEqual(['math', 'REQUEST_PAINT']);
        h.emit({ type: 'PONG' } as Event);
        h.miss('∈');
        expect(await h.registry.settled()).toBe(false);
        expect(told).toEqual(['']);
        stop();
        /* It cannot be fetched: now there is no font for it. */
        const without = harness(['math.ttf'], undefined, [], faces);
        without.miss('∈');
        await without.registry.settled();
        expect(without.registry.unavailable()).toBe('∈');
    });

    it('takes the list back when the document is closed', async () => {
        const { registry, miss, emit } = harness();
        miss('中');
        await registry.settled();
        emit({ type: 'PONG' } as Event);
        expect(registry.unavailable()).toBe('中');
        emit({ type: 'DOCUMENT_CLOSED' });
        expect(registry.unavailable()).toBe('');
    });

    it('loads a face once when the engine crashes while it is fetched', async () => {
        const { registry, asked } = harness([], undefined, ['boot']);
        const before = registry.ensureFont('boot');
        registry.reset();
        await Promise.all([before, registry.ensureFont('boot')]);
        expect(asked()).toEqual(['boot']);
        expect(registry.isLoaded('boot')).toBe(true);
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
