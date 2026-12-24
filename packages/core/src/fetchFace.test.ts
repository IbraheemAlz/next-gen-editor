/* Issue #763 - an export waits for a font on a slow line, but not for ever on
 * a dead one. */
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { fetchFace, SILENCE_MS } from './fetchFace';

/** Sends `parts` bytes, one every `every` ms, then ends or says no more. */
function serve(parts: number, every: number, ends: boolean): void {
    vi.stubGlobal('fetch', async (_url: string, { signal }: { signal: AbortSignal }) => {
        const body = new ReadableStream<Uint8Array>({
            start(out) {
                signal.addEventListener('abort', () => out.error(signal.reason));
                for (let i = 0; i < parts; i++) {
                    setTimeout(() => out.enqueue(new Uint8Array([i])), (i + 1) * every);
                }
                if (ends) setTimeout(() => out.close(), (parts + 1) * every);
            },
        });
        return new Response(body);
    });
}

/** What came of the request after `ms`. */
async function after(ms: number): Promise<number[] | string | undefined> {
    let outcome: number[] | string | undefined;
    fetchFace('emoji', 'e.ttf').then(
        (bytes) => (outcome = [...bytes]),
        (e: Error) => (outcome = e.message),
    );
    await vi.advanceTimersByTimeAsync(ms);
    return outcome;
}

describe('fetchFace (#763)', () => {
    beforeEach(() => void vi.useFakeTimers());
    afterEach(() => {
        vi.useRealTimers();
        vi.unstubAllGlobals();
    });

    it('takes a slow line as long as something comes', async () => {
        const every = SILENCE_MS * 0.8;
        serve(4, every, true);
        expect(await after(every * 5)).toEqual([0, 1, 2, 3]);
        expect(vi.getTimerCount()).toBe(0);
    });

    it('gives up a server that stops in the middle, or never answers', async () => {
        const stopped = "[@nge/core] font 'emoji' fetch e.ttf: the server stopped answering";
        serve(2, 10, false);
        expect(await after(SILENCE_MS)).toBeUndefined();
        expect(await after(SILENCE_MS + 20)).toBe(stopped);
        vi.stubGlobal(
            'fetch',
            (_url: string, { signal }: { signal: AbortSignal }) =>
                new Promise((_, reject) => {
                    signal.addEventListener('abort', () => reject(signal.reason));
                }),
        );
        expect(await after(SILENCE_MS)).toBe(stopped);
    });
});
