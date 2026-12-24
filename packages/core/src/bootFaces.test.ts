/* Issue #1135 - the start with the fonts that are there: how long the others
 * are waited for, when they are asked for again, and what the registry does
 * with one that comes late. */
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { ASK_AGAIN_MS, PATIENCE_MS, enoughFaces, keepAsking } from './bootFaces';
import { createFontRegistry, type FontManifest } from './createFontRegistry';
import { awaitedFontNotice } from './missingFontNotice';
import type { Command, Event } from './types';

beforeEach(() => {
    vi.useFakeTimers();
    vi.spyOn(console, 'warn').mockImplementation(() => undefined);
});
afterEach(() => {
    vi.useRealTimers();
    vi.unstubAllGlobals();
    vi.restoreAllMocks();
});

const later = (ms: number, ok = true) =>
    new Promise<void>((resolve, reject) =>
        setTimeout(() => (ok ? resolve() : reject(new Error('404'))), ms),
    );
const never = new Promise<void>(() => undefined);

/** When `p` was through, on the fake clock; `undefined` = not within `ms`. */
async function endsAt(p: Promise<unknown>, ms = 300_000): Promise<number | undefined> {
    const from = Date.now();
    let at: number | undefined;
    void p.then(() => (at = Date.now() - from));
    await vi.advanceTimersByTimeAsync(ms);
    return at;
}

describe('enoughFaces', () => {
    it('waits for all of them while they come, however they end', async () => {
        expect(await endsAt(enoughFaces([]))).toBe(0);
        expect(await endsAt(enoughFaces([later(10), later(700), later(300, false)]))).toBe(700);
    });

    it('goes on with one after a while', async () => {
        expect(await endsAt(enoughFaces([later(10), never]))).toBe(PATIENCE_MS);
        expect(await endsAt(enoughFaces([later(20_000), never]))).toBe(20_000);
    });

    it('has nothing to go on with when none came', async () => {
        const slow = [later(100, false), later(60_000, false)];
        expect(await endsAt(enoughFaces(slow))).toBe(60_000);
        expect(await endsAt(enoughFaces([later(100, false), never]))).toBeUndefined();
    });
});

describe('keepAsking', () => {
    it('asks ever more rarely for what is missing, and ends with the last one', async () => {
        const missing = new Set(['a', 'b']);
        const asked: [number, string[]][] = [];
        const from = Date.now();
        keepAsking(
            () => [...missing],
            async (ids) => {
                asked.push([Date.now() - from, ids]);
                if (asked.length === 2) missing.delete('a');
                if (asked.length === 6) missing.clear();
            },
        );
        await vi.advanceTimersByTimeAsync(3_600_000);
        const [first, second, third, rest] = ASK_AGAIN_MS;
        const at = [first, first + second, first + second + third].map((t) => t);
        expect(asked.map(([t]) => t)).toEqual([
            ...at,
            ...[1, 2, 3].map((n) => at[2]! + n * rest),
        ]);
        expect(asked.map(([, ids]) => ids.join())).toEqual(['a,b', 'a,b', 'b', 'b', 'b', 'b']);
        expect(vi.getTimerCount()).toBe(0);
    });

    it('asks at once when the connection is back, never twice at a time, and stops', async () => {
        const net = new EventTarget();
        vi.stubGlobal('addEventListener', net.addEventListener.bind(net));
        vi.stubGlobal('removeEventListener', net.removeEventListener.bind(net));
        const ask = vi.fn(() => later(1_000));
        const stop = keepAsking(() => ['a'], ask);
        net.dispatchEvent(new Event('online') as never);
        net.dispatchEvent(new Event('online') as never);
        expect(ask).toHaveBeenCalledTimes(1);
        await vi.advanceTimersByTimeAsync(1_000);
        stop();
        net.dispatchEvent(new Event('online') as never);
        await vi.advanceTimersByTimeAsync(3_600_000);
        expect(ask).toHaveBeenCalledTimes(1);
    });
});

describe('a registry whose boot faces do not all come', () => {
    const MANIFEST: FontManifest = {
        defaults: ['arabic', 'latin'],
        substitutes: ['stand-in'],
        defaults_by_script: { latin: ['latin'] },
        fonts: ['arabic', 'latin', 'stand-in', 'other'].map((id) => ({
            id,
            label: `The ${id} font`,
            url: `${id}.ttf`,
        })),
    };
    /** `answer`: how a file is answered at the moment, by its id. */
    function registry(answer: Record<string, 'ok' | 'refused' | 'hangs'> = {}) {
        vi.stubGlobal('document', { baseURI: 'http://localhost/' });
        const requests: string[] = [];
        vi.stubGlobal(
            'fetch',
            vi.fn(async (url: string) => {
                const id = url.split('/').at(-1)!.split('.')[0]!;
                requests.push(id);
                if (answer[id] === 'hangs') await never;
                if (answer[id] === 'refused') throw new TypeError('Failed to fetch');
                return {
                    ok: true,
                    status: 200,
                    json: async () => MANIFEST,
                    arrayBuffer: async () => new ArrayBuffer(4),
                };
            }),
        );
        const sent: string[] = [];
        const fonts = createFontRegistry({
            dispatch: async (cmd: Command) => {
                sent.push(cmd.type === 'LOAD_FONT' ? cmd.id : cmd.type);
                return { type: 'FONT_LOADED' } as Event;
            },
        });
        return { fonts, requests, sent };
    }

    it('starts without the one that is refused, names it, and paints with it when it comes', async () => {
        const answer: Record<string, 'ok' | 'refused'> = { latin: 'refused' };
        const { fonts, sent } = registry(answer);
        expect(await endsAt(fonts.loadDefaults(), 1)).toBe(0);
        expect(fonts.seedFace()).toBe('arabic');
        expect(fonts.awaited()).toEqual(['The latin font']);
        expect(sent).toEqual(['arabic', 'stand-in']);

        await vi.advanceTimersByTimeAsync(ASK_AGAIN_MS[0]);
        expect(fonts.awaited(), 'refused again').toEqual(['The latin font']);
        answer.latin = 'ok';
        await vi.advanceTimersByTimeAsync(ASK_AGAIN_MS[1]);
        expect(fonts.awaited()).toEqual([]);
        expect(fonts.seedFace()).toBe('latin');
        expect(sent.slice(2)).toEqual(['latin', 'REQUEST_PAINT']);
        expect(vi.getTimerCount(), 'nothing is asked for any more').toBe(0);
    });

    it('does not wait for one that hangs, but an export does', async () => {
        const { fonts } = registry({ latin: 'hangs' });
        expect(await endsAt(fonts.loadDefaults(), PATIENCE_MS)).toBe(PATIENCE_MS);
        expect(fonts.awaited()).toEqual(['The latin font']);
        expect(fonts.loading()).toBe(true);
    });

    it('says nothing about a stand-in, and starts with it when nothing else came', async () => {
        const quiet = registry({ 'stand-in': 'refused' });
        await quiet.fonts.loadDefaults();
        expect(quiet.fonts.awaited()).toEqual([]);
        const poor = registry({ arabic: 'refused', latin: 'refused' });
        await poor.fonts.loadDefaults();
        expect(poor.fonts.seedFace()).toBe('stand-in');
        const none = registry({ arabic: 'refused', latin: 'refused', 'stand-in': 'refused' });
        await none.fonts.loadDefaults();
        expect(none.fonts.seedFace()).toBeUndefined();
    });

    it('asks for the list again after a failure, and after a crash for one that hangs', async () => {
        const answer: Record<string, 'ok' | 'refused' | 'hangs'> = { fonts: 'refused' };
        const { fonts, requests } = registry(answer);
        await expect(fonts.loadDefaults()).rejects.toThrow('Failed to fetch');
        answer.fonts = 'hangs';
        expect(await endsAt(fonts.loadDefaults(), 1_000)).toBeUndefined();
        answer.fonts = 'ok';
        fonts.reset();
        await fonts.loadDefaults();
        expect(requests.filter((r) => r === 'fonts')).toHaveLength(3);
        /* Known, it is not asked for again. */
        fonts.reset();
        await fonts.loadDefaults();
        expect(requests.filter((r) => r === 'fonts')).toHaveLength(3);
    });

    it('forgets what it was asking for when the engine is another one', async () => {
        const answer: Record<string, 'ok' | 'refused'> = { latin: 'refused' };
        const { fonts, requests } = registry(answer);
        await fonts.loadDefaults();
        answer.latin = 'ok';
        fonts.reset();
        expect(fonts.awaited(), 'the start is not over').toEqual([]);
        await fonts.loadDefaults();
        const before = requests.length;
        await vi.advanceTimersByTimeAsync(3_600_000);
        expect(requests).toHaveLength(before);
        expect(fonts.awaited()).toEqual([]);
    });
});

describe('awaitedFontNotice', () => {
    it('names the fonts, says that the text is safe, and that they are asked for', () => {
        expect(awaitedFontNotice([])).toBeUndefined();
        const one = awaitedFontNotice(['Amiri'])!;
        expect(one.title).toBe('The font “Amiri” could not be loaded');
        expect(one.detail).toContain('is not changed');
        expect(one.action).toContain('keeps asking for the font.');
        const two = awaitedFontNotice(['Amiri', 'Liberation Sans'])!;
        expect(two.title).toBe('The fonts “Amiri” and “Liberation Sans” could not be loaded');
        expect(two.action).toContain('keeps asking for the fonts.');
    });
});
