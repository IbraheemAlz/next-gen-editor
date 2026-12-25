/* Issue #472 - the font registry's per-script defaults: the manifest's
 * `defaults_by_script` is normalised, mapped onto the bridge `Script`
 * names and sent as ONE `SET_FONT_PRIORITY`; the engine's effective answer
 * comes back, and a refusal never rejects. A stubbed `fetch` serves the
 * manifest, a scripted engine answers - no DOM, no worker. */
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { createFontRegistry, normalizeScriptDefaults, type FontManifest } from './createFontRegistry';
import type { Command, Event } from './types';

const manifest = (extra: Partial<FontManifest>): FontManifest => ({
    defaults: ['amiri', 'liberation'],
    fonts: [],
    ...extra,
});

function registryFor(m: FontManifest, answer: (cmd: Command) => Event | Promise<Event>) {
    vi.stubGlobal(
        'fetch',
        vi.fn(async () => ({ ok: true, status: 200, json: async () => m })),
    );
    const sent: Command[] = [];
    const registry = createFontRegistry(
        {
            dispatch: async (cmd: Command) => {
                sent.push(cmd);
                return answer(cmd);
            },
        },
        { manifestUrl: 'http://localhost/fonts.json' },
    );
    return { registry, sent };
}

afterEach(() => {
    vi.unstubAllGlobals();
    vi.restoreAllMocks();
});

describe('FontRegistry.documentFont (#932)', () => {
    const face = { id: 'liberation', label: 'Liberation Sans', url: 'l.ttf' };
    const document_font = { id: 'arial', label: 'Arial', drawn_with: 'liberation' };
    const refused: Event = { type: 'ERROR', message: 'x' };

    it('is offered first, by its own name, and loads the face that draws it', async () => {
        const { registry, sent } = registryFor(
            manifest({ fonts: [face], document_font }),
            () => refused,
        );
        await registry.loadManifest();
        expect(registry.fonts().map((f) => f.label)).toEqual(['Arial', 'Liberation Sans']);
        expect(registry.documentFont()).toEqual(document_font);
        vi.stubGlobal('document', { baseURI: 'http://localhost/' });
        vi.stubGlobal(
            'fetch',
            vi.fn(async () => ({ ok: true, status: 200, arrayBuffer: async () => new ArrayBuffer(4) })),
        );
        await expect(registry.ensureFont('arial')).rejects.toThrow(/liberation/);
        expect(sent.map((c) => c.type === 'LOAD_FONT' && c.id)).toEqual(['liberation']);
        expect(registry.stateOf('arial')).toBe('error');
        expect(registry.stateOf('arial')).toBe(registry.stateOf('liberation'));
    });

    /* Issue #474 - somebody who knows Word looks for its names. */
    it('stands in the list among the others by name, like all fonts a face stands for', async () => {
        const mono = { id: 'liberation-mono', label: 'Liberation Mono', url: 'm.ttf' };
        const { registry } = registryFor(
            manifest({ fonts: [face, { ...mono, stands_for: 'Courier New' }], document_font }),
            () => refused,
        );
        await registry.loadManifest();
        expect(registry.fonts().map(({ id, label }) => [id, label])).toEqual([
            ['arial', 'Arial'],
            ['courier-new', 'Courier New'],
            ['liberation-mono', 'Liberation Mono'],
            ['liberation', 'Liberation Sans'],
        ]);
        /* The document says the name, not the id. */
        expect(registry.nameOf('courier-new')).toBe('Courier New');
        expect(registry.offers('courier-new')).toBe(true);
        expect(registry.stateOf('courier-new')).toBe(registry.stateOf('liberation-mono'));
        expect(registry.documentFont()).toEqual(document_font);
    });

    it('is not offered when no face here draws it', async () => {
        const { registry } = registryFor(manifest({ document_font }), () => refused);
        await registry.loadManifest();
        expect(registry.fonts()).toEqual([]);
        expect(registry.documentFont()).toBeUndefined();
    });
});

describe('FontRegistry.loadMathFont (#858)', () => {
    const math = { id: 'math', label: 'Math', url: 'math.ttf' };
    /* What the manifest's URLs are relative to. */
    beforeEach(() => vi.stubGlobal('document', { baseURI: 'http://localhost/' }));
    const serve = (fontStatus: number) =>
        vi.fn(async (url: string) =>
            url.endsWith('.json')
                ? { ok: true, status: 200, json: async () => manifest({ math }) }
                : {
                      ok: fontStatus === 200,
                      status: fontStatus,
                      arrayBuffer: async () => new ArrayBuffer(4),
                  },
        );
    const loaded: Event = {
        type: 'FONT_LOADED',
        id: 'math',
        metrics: {
            units_per_em: 1,
            ascent: 1,
            descent: 0,
            leading: 0,
            cap_height: 1,
            x_height: 1,
        },
    };

    it('loads the face once and repaints, lists it nowhere, and again after a reset', async () => {
        const { registry, sent } = registryFor(manifest({ math }), () => loaded);
        vi.stubGlobal('fetch', serve(200));
        await registry.loadManifest();
        await Promise.all([registry.loadMathFont(), registry.loadMathFont()]);
        await registry.loadMathFont();
        expect(sent.map((c) => c.type)).toEqual(['LOAD_FONT', 'REQUEST_PAINT']);
        expect(registry.isLoaded('math')).toBe(true);
        expect(registry.fonts()).toEqual([]);
        registry.reset();
        await registry.loadMathFont();
        expect(sent).toHaveLength(4);
    });

    it('asks once for a face that cannot be had, and never rejects', async () => {
        const warn = vi.spyOn(console, 'warn').mockImplementation(() => undefined);
        const { registry, sent } = registryFor(manifest({ math }), () => loaded);
        const fetching = serve(404);
        vi.stubGlobal('fetch', fetching);
        await registry.loadMathFont();
        await registry.loadMathFont();
        expect(sent).toEqual([]);
        expect(fetching.mock.calls.filter(([url]) => url.endsWith(math.url))).toHaveLength(1);
        expect(warn).toHaveBeenCalledTimes(1);
    });

    it('is nothing where the manifest names no math face', async () => {
        const { registry, sent } = registryFor(manifest({}), () => loaded);
        await registry.loadMathFont();
        expect(sent).toEqual([]);
    });
});

describe('normalizeScriptDefaults (#472)', () => {
    it('keeps ordered lists, wraps a bare id and drops junk', () => {
        expect(
            normalizeScriptDefaults({
                Latin: 'liberation',
                arabic: ['amiri', '', 'noto-naskh'],
                common: [],
            }),
        ).toEqual({ latin: ['liberation'], arabic: ['amiri', 'noto-naskh'] });
        expect(normalizeScriptDefaults(undefined)).toEqual({});
    });
});

describe('FontRegistry.applyScriptDefaults (#472)', () => {
    it('sends the manifest table as one SET_FONT_PRIORITY and returns the effective lists', async () => {
        const effective = [{ script: 'Latin' as const, ids: ['liberation'] }];
        const { registry, sent } = registryFor(
            manifest({
                defaults_by_script: {
                    latin: ['liberation'],
                    arabic: ['amiri', 'noto-naskh'],
                    common: ['liberation'],
                },
            }),
            () => ({ type: 'FONT_PRIORITY_APPLIED', priorities: effective }),
        );
        expect(await registry.applyScriptDefaults()).toEqual(effective);
        expect(sent).toEqual([
            {
                type: 'SET_FONT_PRIORITY',
                priorities: [
                    { script: 'Latin', ids: ['liberation'] },
                    { script: 'Arabic', ids: ['amiri', 'noto-naskh'] },
                    /* Issue #490 - the explicit script-neutral default
                     * (digits, punctuation, empty paragraphs, marker glyphs). */
                    { script: 'Common', ids: ['liberation'] },
                ],
            },
        ]);
        expect(registry.scriptDefaults()).toEqual({
            latin: ['liberation'],
            arabic: ['amiri', 'noto-naskh'],
            common: ['liberation'],
        });
    });

    it('sends nothing for a manifest that declares no defaults', async () => {
        const { registry, sent } = registryFor(manifest({}), () => {
            throw new Error('must not be asked');
        });
        expect(await registry.applyScriptDefaults()).toEqual([]);
        expect(sent).toEqual([]);
    });

    it('warns about an unknown script key and still sends the known ones', async () => {
        const warn = vi.spyOn(console, 'warn').mockImplementation(() => undefined);
        const { registry, sent } = registryFor(
            manifest({ defaults_by_script: { klingon: ['x'], latin: 'liberation' } }),
            () => ({ type: 'FONT_PRIORITY_APPLIED', priorities: [] }),
        );
        await registry.applyScriptDefaults();
        expect(warn).toHaveBeenCalledWith(expect.stringContaining("unknown script 'klingon'"));
        expect(sent).toEqual([
            { type: 'SET_FONT_PRIORITY', priorities: [{ script: 'Latin', ids: ['liberation'] }] },
        ]);
    });

    it('never rejects: an engine error or a throw leaves the engine fallback and warns', async () => {
        const warn = vi.spyOn(console, 'warn').mockImplementation(() => undefined);
        const failing = registryFor(manifest({ defaults_by_script: { latin: 'liberation' } }), () => ({
            type: 'ERROR',
            message: 'nope',
        }));
        expect(await failing.registry.applyScriptDefaults()).toEqual([]);
        const throwing = registryFor(manifest({ defaults_by_script: { latin: 'liberation' } }), () => {
            throw new Error('worker gone');
        });
        expect(await throwing.registry.applyScriptDefaults()).toEqual([]);
        expect(warn).toHaveBeenCalledTimes(2);
    });
});
