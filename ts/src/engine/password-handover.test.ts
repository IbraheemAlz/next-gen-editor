/* Issue #446 - after a crash the document comes back WITH its password, because
 * the page still knows it; the browser's storage never does. */
import 'fake-indexeddb/auto';
import { beforeEach, describe, expect, it, vi } from 'vitest';
import type { Command, Event } from '../../../crates/engine-wasm/pkg/engine_wasm.js';

vi.mock('./tab-session', () => ({
    claimTabSession: async () => ({ token: 't', db: 'engine-log', sweptArchives: 0 }),
}));

import { EngineClient } from './engine-client';
import * as eventLog from './event-log';

const OPEN = {
    type: 'OPEN_DOCUMENT',
    bytes: new Uint8Array([1]),
    format: 'docx',
} as unknown as Extract<Command, { type: 'OPEN_DOCUMENT' }>;
const evt = (type: string, extra: object = {}) => ({ type, ...extra }) as unknown as Event;

interface Sent {
    id: number;
    type?: string;
    cmd?: Command;
    passwordId?: string;
    passwords?: Map<string, string>;
    commands?: eventLog.LoggedCommand[];
    candidates?: eventLog.RecoveryCandidate[];
}

class FakeWorker {
    static instances: FakeWorker[] = [];
    onmessage: ((ev: { data: unknown }) => void) | null = null;
    sent: Sent[] = [];
    constructor() {
        FakeWorker.instances.push(this);
    }
    postMessage(msg: Sent): void {
        this.sent.push(msg);
    }
    terminate(): void {}
    /** The worker answers the last request. */
    answer(e: Event): void {
        this.onmessage?.({ data: { id: this.sent.at(-1)!.id, ok: true, evt: e } });
    }
    push(message: object): void {
        this.onmessage?.({ data: message });
    }
}

const worker = () => FakeWorker.instances.at(-1)!;
let client: EngineClient;

beforeEach(async () => {
    FakeWorker.instances = [];
    vi.stubGlobal('Worker', FakeWorker);
    vi.spyOn(console, 'error').mockImplementation(() => undefined);
    await eventLog.openEventLog('doc');
    client = new EngineClient('doc', () => {});
});

/** Dispatch `cmd`; the id its password went under. */
async function sent(cmd: Command, reply: Event): Promise<string | undefined> {
    const answered = client.dispatch(cmd);
    const { passwordId } = worker().sent.at(-1)!;
    worker().answer(reply);
    await answered;
    return passwordId;
}

/** The worker dies; what the next one is handed. */
async function handedOver(): Promise<Sent> {
    const dead = worker();
    dead.push({ ok: false, trap: true, error: 'unreachable' });
    const recovered = client.recover({} as OffscreenCanvas);
    const recover = await vi.waitFor(() => {
        const message = worker() === dead ? undefined : worker().sent.find((m) => m.type === 'RECOVER');
        if (!message) throw new Error('no RECOVER posted yet');
        return message;
    });
    worker().answer(evt('RECOVERED', { renderer: 'canvas2d', zoom: 1 }));
    await recovered;
    return recover;
}

describe('the password of a document, across a crash (#446)', () => {
    it('goes to the next worker, by the id the rows of the log name', async () => {
        const opened = await sent({ ...OPEN, password: 'open sesame' }, evt('DOCUMENT_LOADED'));
        const changed = await sent(
            { type: 'SET_DOCUMENT_PASSWORD', password: 'shut sesame' },
            evt('DOCUMENT_PASSWORD', { state: 'Set' }),
        );
        /* What the worker writes down of the two. */
        await eventLog.appendCommand(1, OPEN, { passwordId: opened! });
        await eventLog.persistSnapshot(1, new Uint8Array([7]), undefined, { passwordId: opened! });
        await eventLog.appendCommand(
            2,
            { type: 'SET_DOCUMENT_PASSWORD', withheld: true },
            { passwordId: changed! },
        );

        const recover = await handedOver();
        expect([...recover.passwords!]).toEqual([
            [opened, 'open sesame'],
            [changed, 'shut sesame'],
        ]);
        expect(recover.commands!.map((row) => row.passwordId)).toEqual([opened, changed]);
        expect(recover.candidates!.map((base) => base.passwordId)).toEqual([opened, undefined]);
    });

    it('a refused one is forgotten, and a command without one has no id', async () => {
        expect(await sent({ ...OPEN, password: 'wrong' }, evt('ERROR', { message: '' }))).toBeDefined();
        expect(await sent(OPEN, evt('DOCUMENT_LOADED'))).toBeUndefined();
        expect(await sent({ type: 'SET_DOCUMENT_PASSWORD' }, evt('PONG'))).toBeUndefined();
        expect((await handedOver()).passwords!.size).toBe(0);
    });

    it('the client says what the engine last said about it', () => {
        expect(client.filePassword).toBe('None');
        worker().push({ evt: evt('DOCUMENT_PASSWORD', { state: 'Set' }) });
        expect(client.filePassword).toBe('Set');
    });
});
