/* Issue #474 - which bold and italic files are fetched for text that is drawn
 * with a made-up style, and that the registry fetches each once, together,
 * with one repaint, and never by itself. */
import { afterEach, describe, expect, it, vi } from 'vitest';
import { createFontRegistry } from './createFontRegistry';
import { planStyles, styleFaces } from './styleFaces';
import type { Command, Event, MissingStyle } from './types';

const FONTS = [
    {
        id: 'sans',
        label: 'Sans',
        url: 'sans.ttf',
        styles: { bold: 'sans-b.ttf', italic: 'sans-i.ttf', bold_italic: 'sans-bi.ttf' },
    },
    { id: 'naskh', label: 'Naskh', url: 'naskh.ttf', styles: { bold: 'naskh-b.ttf' } },
    { id: 'cairo', label: 'Cairo', url: 'cairo.ttf' },
];
const FACES = styleFaces(FONTS);

const want = (font_id: string, style: '' | 'b' | 'i' | 'bi'): MissingStyle => ({
    font_id,
    bold: style.includes('b'),
    italic: style.includes('i'),
});

describe('planStyles (#474)', () => {
    it('names the files a manifest row declares', () => {
        expect(FACES.map((f) => [f.id, f.url])).toEqual([
            ['sans:bold-italic', 'sans-bi.ttf'],
            ['sans:bold', 'sans-b.ttf'],
            ['sans:italic', 'sans-i.ttf'],
            ['naskh:bold', 'naskh-b.ttf'],
        ]);
    });

    it('takes the file with the style, else the nearest without another one', () => {
        expect(planStyles([want('sans', 'b')], FACES)).toEqual(['sans:bold']);
        expect(planStyles([want('sans', 'i'), want('sans', 'bi')], FACES)).toEqual([
            'sans:italic',
            'sans:bold-italic',
        ]);
        /* Bold italic of a family that has bold alone; italic of it: nothing. */
        expect(planStyles([want('naskh', 'bi')], FACES)).toEqual(['naskh:bold']);
        expect(planStyles([want('naskh', 'i')], FACES)).toEqual([]);
        expect(planStyles([want('cairo', 'b'), want('no-such-font', 'b')], FACES)).toEqual([]);
    });

    it('goes on to the next file when one cannot be had', () => {
        const lost = (...ids: string[]) => (id: string) => ids.includes(id);
        const both = [want('sans', 'bi')];
        expect(planStyles(both, FACES, lost('sans:bold-italic'))).toEqual(['sans:bold']);
        expect(planStyles(both, FACES, lost('sans:bold-italic', 'sans:bold'))).toEqual([
            'sans:italic',
        ]);
    });

    it('names a file once', () => {
        const twice = [want('naskh', 'b'), want('naskh', 'bi')];
        expect(planStyles(twice, FACES)).toEqual(['naskh:bold']);
    });
});

function harness(fail: string[] = []) {
    const fetched: string[] = [];
    vi.stubGlobal(
        'fetch',
        vi.fn(async (url: string) => {
            if (url.endsWith('fonts.json')) {
                const manifest = { defaults: ['sans'], fonts: FONTS };
                return { ok: true, status: 200, json: async () => manifest };
            }
            const file = url.slice(url.lastIndexOf('/') + 1);
            fetched.push(file);
            const ok = !fail.includes(file);
            return { ok, status: ok ? 200 : 404, arrayBuffer: async () => new ArrayBuffer(4) };
        }),
    );
    vi.stubGlobal('document', { baseURI: 'http://localhost/' });
    vi.spyOn(console, 'warn').mockImplementation(() => undefined);
    const sent: string[] = [];
    let emit: (e: Event) => void = () => undefined;
    const registry = createFontRegistry({
        dispatch: async (cmd: Command) => {
            sent.push(cmd.type === 'LOAD_FONT' ? cmd.id : cmd.type);
            return { type: 'PONG' } as Event;
        },
        subscribe: (fn) => {
            emit = fn;
            return () => undefined;
        },
    });
    const missing = (...styles: MissingStyle[]) =>
        emit({ type: 'MISSING_GLYPHS', text: '', emoji: '', styles });
    return { registry, missing, sent, fetched };
}

describe('FontRegistry styles (#474)', () => {
    afterEach(() => {
        vi.unstubAllGlobals();
        vi.restoreAllMocks();
    });

    it('fetches no style file at boot', async () => {
        const { registry, fetched } = harness();
        await registry.loadDefaults();
        expect(await registry.settled()).toBe(false);
        expect(fetched).toEqual(['sans.ttf']);
    });

    it('loads the files of a report together and repaints once', async () => {
        const { registry, missing, sent } = harness();
        missing(want('sans', 'b'), want('sans', 'i'), want('naskh', 'b'));
        expect(registry.loading()).toBe(true);
        expect(await registry.settled()).toBe(true);
        expect(sent.at(-1)).toBe('REQUEST_PAINT');
        expect(sent.slice(0, -1).sort()).toEqual(['naskh:bold', 'sans:bold', 'sans:italic']);
        expect(registry.unavailable()).toBe('');
    });

    it('asks for a file once, whether it helped or not', async () => {
        const { registry, missing, sent } = harness();
        missing(want('naskh', 'bi'));
        await registry.settled();
        /* The slant is still made up: the family has no file for it. */
        missing(want('naskh', 'bi'), want('cairo', 'b'));
        expect(await registry.settled()).toBe(false);
        expect(sent).toEqual(['naskh:bold', 'REQUEST_PAINT']);
        registry.reset();
        missing(want('naskh', 'b'));
        expect(await registry.settled()).toBe(true);
        expect(sent.slice(2)).toEqual(['naskh:bold', 'REQUEST_PAINT']);
    });

    it('takes the nearest file when one cannot be fetched', async () => {
        const { registry, missing, sent, fetched } = harness(['sans-bi.ttf']);
        missing(want('sans', 'bi'));
        expect(await registry.settled()).toBe(true);
        expect(fetched).toEqual(['sans-bi.ttf', 'sans-b.ttf']);
        expect(sent).toEqual(['sans:bold', 'REQUEST_PAINT']);
        /* And does not paint for nothing. */
        const none = harness(['naskh-b.ttf']);
        none.missing(want('naskh', 'b'));
        expect(await none.registry.settled()).toBe(false);
        expect(none.sent).toEqual([]);
    });
});
