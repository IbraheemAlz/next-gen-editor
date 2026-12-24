/* Issue #1135 - the engine whose files do not come: the client says so instead
 * of asking for them without end, and "Try again" / "Reload engine" begins
 * again where a recovery waits for them. A scripted fake `Worker`, a fake event
 * log; no browser, no wasm. */
import 'fake-indexeddb/auto';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';

vi.mock('./tab-session', () => ({
    claimTabSession: async () => ({ token: 't', db: 'engine-log', sweptArchives: 0 }),
    keepSweeping: () => ({ look: async () => undefined, stop: () => undefined }),
    makeRoom: async () => undefined,
    waitingSessions: async () => 0,
}));

import { EngineClient } from './engine-client';
import * as eventLog from './event-log';

interface Sent {
    id: number;
    type?: string;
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
    answer(type: string, reply: Record<string, unknown> = {}): void {
        this.say({ id: this.sent.find((m) => m.type === type)!.id, ok: true, ...reply });
    }
}

const newest = (): FakeWorker => FakeWorker.all.at(-1)!;
const canvas = (): OffscreenCanvas => ({}) as OffscreenCanvas;
const asked = (type: string) =>
    vi.waitFor(() => expect(newest().sent.map((m) => m.type)).toContain(type));
let client: EngineClient;

/** Has the client recover, up to the request its next worker gets. */
async function recover(): Promise<{ done: Promise<void> }> {
    const before = FakeWorker.all.length;
    const done = client.recover(canvas());
    await vi.waitFor(() => expect(FakeWorker.all.length).toBeGreaterThan(before));
    await asked('RECOVER');
    return { done };
}
const RECOVERED = { evt: { type: 'RECOVERED', device_scale: 1, document_restored: true } };

let onCrash: ReturnType<typeof vi.fn<() => void>>;

async function booted(): Promise<void> {
    const start = client.init(canvas());
    await asked('INIT');
    newest().say({ up: true });
    newest().answer('INIT');
    await start;
}

beforeEach(async () => {
    FakeWorker.all = [];
    vi.stubGlobal('Worker', FakeWorker);
    vi.spyOn(console, 'error').mockImplementation(() => undefined);
    vi.spyOn(console, 'warn').mockImplementation(() => undefined);
    await eventLog.openEventLog('doc');
    onCrash = vi.fn<() => void>();
    client = new EngineClient('doc', onCrash);
});
afterEach(() => {
    vi.useRealTimers();
    vi.unstubAllGlobals();
    vi.restoreAllMocks();
});

describe('the file of the worker does not come (#1135)', () => {
    it('fails the first start, whenever it is known, and asks for nothing more', async () => {
        /* Known before the client has read the event log. */
        newest().onerror?.({});
        await expect(client.init(canvas())).rejects.toThrow('could not be loaded');
        /* A host that opens a file at once is told as well. */
        await expect(client.dispatch({ type: 'PING' })).rejects.toThrow('could not be loaded');
        expect(FakeWorker.all).toHaveLength(1);
        expect(onCrash).not.toHaveBeenCalled();
        expect(client.restartable, 'the log is the last session’s').toBe(false);
    });

    it('fails a recovery, which can then be begun again', async () => {
        await booted();
        expect(client.restartable).toBe(true);
        newest().say({ ok: false, trap: true, error: 'unreachable' });
        expect(onCrash).toHaveBeenCalledTimes(1);

        const recovery = await recover();
        newest().onerror?.({});
        await expect(recovery.done).rejects.toThrow('could not be loaded');
        expect(onCrash).toHaveBeenCalledTimes(1);

        void client.restartInPlace();
        await vi.waitFor(() => expect(onCrash).toHaveBeenCalledTimes(2));
        const second = await recover();
        newest().answer('RECOVER', RECOVERED);
        await second.done;
        expect(client.holdsDocument).toBe(true);
    });

    it('keeps for the next one what was typed when the last one died (#98)', async () => {
        await booted();
        for (const text of ['x', 'y', 'z']) {
            client.dispatch({ type: 'INSERT_TEXT', at: undefined, text }).catch(() => undefined);
        }
        const { id } = newest().sent.at(-3)!;
        newest().say({ id, ok: false, trap: true, error: 'unreachable' });
        const recovery = await recover();
        newest().onerror?.({});
        await expect(recovery.done).rejects.toThrow('could not be loaded');

        void client.restartInPlace();
        await vi.waitFor(() => expect(onCrash).toHaveBeenCalledTimes(2));
        await recover();
        const { commands } = newest().sent.find((m) => m.type === 'RECOVER') as unknown as {
            commands: { cmd: { text: string } }[];
        };
        expect(commands.map((row) => row.cmd.text).join('')).toBe('yz');
    });

    it('is told from a crash, which starts the next engine', async () => {
        await booted();
        newest().onerror?.({ message: 'out of memory' });
        expect(onCrash).toHaveBeenCalledTimes(1);
    });
});

describe('a recovery whose files do not come (#1135)', () => {
    const recovering = async () => {
        await booted();
        newest().say({ ok: false, trap: true, error: 'unreachable' });
        /* Its five seconds begin here, not when the test has the fake clock. */
        const began = Date.now();
        const { done: recovery } = await recover();
        return { recovery, worker: newest(), began };
    };

    it('is given up for a new one, once', async () => {
        const { recovery, worker, began } = await recovering();
        const gaveUp = expect(recovery).rejects.toThrow();
        vi.useFakeTimers({ toFake: ['setTimeout', 'clearTimeout', 'Date'], now: began });
        const done = client.restartInPlace();
        await vi.advanceTimersByTimeAsync(4_900);
        expect(onCrash, 'the files may still come').toHaveBeenCalledTimes(1);
        await vi.advanceTimersByTimeAsync(200);
        expect(onCrash).toHaveBeenCalledTimes(2);
        expect(worker.terminated).toBe(true);
        vi.useRealTimers();
        await gaveUp;

        const second = await recover();
        newest().say({ up: true });
        newest().answer('RECOVER', RECOVERED);
        await second.done;
        await done;
        expect(FakeWorker.all.filter((w) => !w.terminated)).toHaveLength(1);
    });

    it('is left alone while it works', async () => {
        const { recovery, worker } = await recovering();
        worker.say({ up: true });
        vi.useFakeTimers({ toFake: ['setTimeout', 'clearTimeout', 'Date'] });
        const done = client.restartInPlace();
        await vi.advanceTimersByTimeAsync(60_000);
        expect(onCrash).toHaveBeenCalledTimes(1);
        vi.useRealTimers();
        worker.answer('RECOVER', RECOVERED);
        await Promise.all([recovery, done]);
    });

    it('two at a time: the newest canvas gets the engine', async () => {
        await booted();
        newest().say({ ok: false, trap: true, error: 'unreachable' });
        const older = client.recover(canvas());
        const newer = client.recover(canvas());
        await expect(older).rejects.toThrow('newer');
        await vi.waitFor(() => expect(FakeWorker.all).toHaveLength(2));
        await asked('RECOVER');
        newest().answer('RECOVER', RECOVERED);
        await newer;
        expect(FakeWorker.all).toHaveLength(2);
    });
});
