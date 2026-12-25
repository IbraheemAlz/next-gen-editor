/* Issue #1196 - a document written in a font of the list opens in it. */
import { afterEach, describe, expect, it, vi } from 'vitest';
import { createFontRegistry } from './createFontRegistry';
import { namedFaces } from './namedFaces';
import type { Command, Event } from './types';

const FONTS = [
    { id: 'sans', label: 'Sans', url: 'sans.ttf', styles: { bold: 'sans-b.ttf' } },
    { id: 'cairo', label: 'Cairo', url: 'cairo.ttf' },
    { id: 'noto-naskh', label: 'Noto Naskh Arabic', url: 'naskh.ttf' },
];

describe('namedFaces (#1196)', () => {
    it('knows a font by its id and by its name, however it is spelled', () => {
        expect(namedFaces(['cairo'], FONTS)).toEqual(['cairo']);
        expect(namedFaces(['noto-naskh', ' CAIRO '], FONTS)).toEqual(['cairo', 'noto-naskh']);
        expect(namedFaces(['"Noto Naskh  arabic"'], FONTS)).toEqual(['noto-naskh']);
    });

    /* Issue #1479 - the static files of Cairo are families of their own. */
    it('knows the file a weight with a name is in', () => {
        const fonts = [{ ...FONTS[1]!, weights: ['Light', 'SemiBold'] }, FONTS[2]!];
        expect(namedFaces(['cairo-semibold'], fonts)).toEqual(['cairo']);
        expect(namedFaces(['Cairo  Light', 'cairo'], fonts)).toEqual(['cairo']);
        expect(namedFaces(['Cairo Black', 'SemiBold', 'Light'], fonts)).toEqual([]);
        expect(namedFaces(['Noto Naskh Arabic Light'], fonts)).toEqual([]);
    });

    it('leaves a font alone that the list does not have', () => {
        expect(namedFaces(['Calibri', 'Cairo Play', '', ' - '], FONTS)).toEqual([]);
        expect(namedFaces([], FONTS)).toEqual([]);
    });
});

function harness(fail: string[] = []) {
    vi.stubGlobal(
        'fetch',
        vi.fn(async (url: string) => {
            if (url.endsWith('fonts.json')) {
                const manifest = { defaults: ['sans'], fonts: FONTS };
                return { ok: true, status: 200, json: async () => manifest };
            }
            const ok = !fail.some((file) => url.endsWith(file));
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
    const names = (families: string[], bold: string[] = []) => {
        const styles = bold.map((font_id) => ({ font_id, bold: true, italic: false }));
        emit({ type: 'MISSING_GLYPHS', text: '', emoji: '', families, styles });
    };
    return { registry, names, sent };
}

describe('FontRegistry and the fonts a document names (#1196)', () => {
    afterEach(() => {
        vi.unstubAllGlobals();
        vi.restoreAllMocks();
    });

    it('loads them with the bold letters it needs, and paints once', async () => {
        const { registry, names, sent } = harness();
        names(['cairo', 'somebody-elses'], ['sans']);
        expect(registry.loading()).toBe(true);
        expect(await registry.settled()).toBe(true);
        expect(sent).toHaveLength(3);
        expect(sent.slice(0, 2).sort()).toEqual(['cairo', 'sans:bold']);
        expect(sent.at(-1)).toBe('REQUEST_PAINT');
        expect(registry.isLoaded('cairo')).toBe(true);
        expect(registry.unavailable()).toBe('');
    });

    it('asks for a font once per engine, and not for one that is there', async () => {
        const { registry, names, sent } = harness(['cairo.ttf']);
        names(['Cairo']);
        expect(await registry.settled()).toBe(false);
        names(['Cairo']);
        expect(await registry.settled()).toBe(false);
        expect(sent).toEqual([]);

        const { registry: other, names: say, sent: loads } = harness();
        await other.ensureFont('cairo');
        say(['Cairo']);
        expect(await other.settled()).toBe(false);
        expect(loads).toEqual(['cairo']);
        other.reset();
        say(['Cairo']);
        expect(await other.settled()).toBe(true);
        expect(loads).toEqual(['cairo', 'cairo', 'REQUEST_PAINT']);
    });
});
