/* Issue #1272 - a first start that failed is begun again in the same page, on a
 * new canvas: `EditorSurface` offers it to a host that is no page of its own and
 * cannot load itself anew. A scripted fake `Worker`; no browser, no wasm. */
import 'fake-indexeddb/auto';
import { beforeEach, expect, it, vi } from 'vitest';

const claims = vi.hoisted(() => ({ made: 0 }));
vi.mock('./tab-session', () => ({
    claimTabSession: async () => {
        claims.made += 1;
        return { token: 't', db: 'engine-log', sweptArchives: 0 };
    },
    keepSweeping: () => ({ look: async () => undefined, stop: () => undefined }),
    makeRoom: async () => undefined,
    waitingSessions: async () => 0,
}));

import { EngineClient } from './engine-client';
import * as eventLog from './event-log';

interface Sent {
    id: number;
    type?: string;
    canvas?: unknown;
}

class FakeWorker {
    static all: FakeWorker[] = [];
    onmessage: ((ev: { data: unknown }) => void) | null = null;
    onerror: ((e: { message?: string }) => void) | null = null;
    sent: Sent[] = [];
    terminated = false;
    constructor() {
        FakeWorker.all.push(this);
    }
    postMessage(msg: Sent): void {
        this.sent.push(msg);
    }
    terminate(): void {
        this.terminated = true;
    }
    say(data: Record<string, unknown>): void {
        this.onmessage?.({ data });
    }
}

const canvas = (name: string) => ({ name }) as unknown as OffscreenCanvas;
const newest = (): FakeWorker => FakeWorker.all.at(-1)!;
const asked = (type: string): Promise<Sent> =>
    vi.waitFor(() => {
        const sent = newest().sent.find((m) => m.type === type);
        expect(sent).toBeDefined();
        return sent!;
    });

let client: EngineClient;
beforeEach(async () => {
    FakeWorker.all = [];
    claims.made = 0;
    vi.stubGlobal('Worker', FakeWorker);
    vi.spyOn(console, 'error').mockImplementation(() => undefined);
    await eventLog.openEventLog('doc');
    client = new EngineClient('doc', () => undefined);
});

/** The second start goes through, and is the only engine there is. */
async function startsAgain(): Promise<void> {
    const second = client.init(canvas('second'));
    const init = await asked('INIT');
    expect(init.canvas).toEqual({ name: 'second' });
    newest().say({ up: true });
    newest().say({ id: init.id, ok: true });
    await second;
    expect(client.restartable).toBe(true);
    expect(FakeWorker.all.map((w) => w.terminated)).toEqual([true, false]);
    /* Claimed twice, this tab would be another one, with another log. */
    expect(claims.made).toBe(1);

    const ping = client.dispatch({ type: 'PING' });
    newest().say({ id: newest().sent.at(-1)!.id, ok: true, evt: { type: 'PONG' } });
    await expect(ping).resolves.toEqual({ type: 'PONG' });
}

it('when the file of the worker did not come', async () => {
    newest().onerror?.({});
    await expect(client.init(canvas('first'))).rejects.toThrow('could not be loaded');
    await startsAgain();
});

it('when the worker had no engine to begin with', async () => {
    const first = client.init(canvas('first'));
    const failed = expect(first).rejects.toThrow('engine.wasm');
    const { id } = await asked('INIT');
    newest().say({ id, ok: false, error: 'fetch of engine.wasm failed' });
    await failed;
    await startsAgain();
});
