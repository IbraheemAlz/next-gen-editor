/* Issue #1155 - a font somebody chose while the document is already open: the
 * text is in it at once, its file comes behind. */
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { ASK_AGAIN_MS } from './bootFaces';
import { createFontRegistry, type FontManifest } from './createFontRegistry';
import type { Command, Event } from './types';

const face = (id: string) => ({ id, label: id.toUpperCase(), url: `${id}.ttf` });
const MANIFEST: FontManifest = {
    defaults: ['boot'],
    fonts: [face('boot'), face('cairo')],
    document_font: { id: 'arial', label: 'Arial', drawn_with: 'boot' },
};

/** A registry whose start is over; `refused` faces cannot be fetched. */
async function started() {
    const sent: Command['type'][] = [];
    const refused = new Set<string>();
    const fetching = vi.fn(async (url: string) => {
        if (url.endsWith('.json')) return { ok: true, status: 200, json: async () => MANIFEST };
        if ([...refused].some((id) => url.endsWith(`${id}.ttf`))) throw new TypeError('no net');
        return { ok: true, status: 200, arrayBuffer: async () => new ArrayBuffer(4) };
    });
    vi.stubGlobal('fetch', fetching);
    vi.stubGlobal('document', { baseURI: 'http://localhost/' });
    const registry = createFontRegistry({
        dispatch: async (cmd) => {
            sent.push(cmd.type);
            return { type: 'PONG' } as Event;
        },
    });
    await registry.loadDefaults();
    sent.length = 0;
    fetching.mockClear();
    return { registry, sent, refused, fetching };
}

beforeEach(() => {
    vi.useFakeTimers();
    vi.spyOn(console, 'warn').mockImplementation(() => undefined);
});
afterEach(() => {
    vi.useRealTimers();
    vi.unstubAllGlobals();
    vi.restoreAllMocks();
});

describe('FontRegistry.bringFont (#1155)', () => {
    it('loads the face and paints with it; one that is there needs nothing', async () => {
        const { registry, sent, fetching } = await started();
        await registry.bringFont('cairo');
        expect(sent).toEqual(['LOAD_FONT', 'REQUEST_PAINT']);
        await registry.bringFont('cairo');
        /* Drawn with a face of the start. */
        await registry.bringFont('arial');
        expect(fetching).toHaveBeenCalledTimes(1);
        expect(registry.awaited()).toEqual([]);
    });

    it('names one that does not come, and asks for it again', async () => {
        const { registry, sent, refused } = await started();
        refused.add('cairo');
        await registry.bringFont('cairo');
        expect(registry.awaited()).toEqual(['CAIRO']);
        await vi.advanceTimersByTimeAsync(ASK_AGAIN_MS[0]);
        expect(registry.awaited()).toEqual(['CAIRO']);
        refused.clear();
        await vi.advanceTimersByTimeAsync(ASK_AGAIN_MS[1]);
        expect(registry.awaited()).toEqual([]);
        expect(sent).toEqual(['LOAD_FONT', 'REQUEST_PAINT']);
        expect(vi.getTimerCount(), 'nothing is asked for any more').toBe(0);
    });

    it('waits for none after a crash that began meanwhile', async () => {
        const { registry, refused } = await started();
        refused.add('cairo');
        const asked = registry.bringFont('cairo');
        registry.reset();
        await asked;
        expect(registry.awaited()).toEqual([]);
        expect(vi.getTimerCount()).toBe(0);
    });
});
