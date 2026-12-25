/* Issue #438 - `EngineClient.init` and `EngineClient.recover` against a
 * scripted fake `Worker` and a fake-indexeddb event log: what the client
 * posts (INIT / RECOVER payloads, the transfer list), how it folds the
 * worker's reply into `RecoveryInfo`, and what it does with a persisted
 * crash-loop streak. No browser, no wasm. */
import 'fake-indexeddb/auto';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import type { Command, Event } from '../../../crates/engine-wasm/pkg/engine_wasm.js';
import { nextDocumentFor } from '@nge/core/next-document';

vi.mock('./tab-session', () => ({
    claimTabSession: async () => ({ token: 't', db: 'engine-log', sweptArchives: 0 }),
    keepSweeping: () => ({ look: async () => undefined, stop: () => undefined }),
    makeRoom: async () => undefined,
    waitingSessions: async () => 0,
}));

import { EngineClient, VELLO_TRAP_LIMIT, type RecoveryInfo } from './engine-client';
import * as eventLog from './event-log';
import { setRowKey, tabRowKey } from './sealed-rows';

interface Sent {
    id: number;
    type?: string;
    cmd?: Command;
    [k: string]: unknown;
}

class FakeWorker {
    static instances: FakeWorker[] = [];
    onmessage: ((ev: { data: unknown }) => void) | null = null;
    onerror: ((e: { message: string }) => void) | null = null;
    sent: Sent[] = [];
    transfers: unknown[][] = [];
    terminated = false;
    constructor(
        readonly url: URL,
        readonly options: unknown,
    ) {
        FakeWorker.instances.push(this);
    }
    postMessage(msg: Sent, transfer?: unknown[]): void {
        this.sent.push(msg);
        this.transfers.push(transfer ?? []);
    }
    terminate(): void {
        this.terminated = true;
    }
    reply(id: number, extra: Record<string, unknown> = {}, evt?: Event): void {
        this.onmessage?.({ data: { id, ok: true, ...(evt ? { evt } : {}), ...extra } });
    }
    trap(error = 'unreachable'): void {
        this.onmessage?.({ data: { ok: false, trap: true, error } });
    }
    byType(type: string): Sent | undefined {
        return this.sent.find((m) => m.type === type);
    }
}

const worker = (): FakeWorker => FakeWorker.instances.at(-1)!;
const canvas = (): OffscreenCanvas => ({ tag: 'canvas' }) as unknown as OffscreenCanvas;
const recoveredEvt = (o: Record<string, unknown> = {}): Event =>
    ({
        type: 'RECOVERED',
        applied_commands: 0,
        snapshot_restored: true,
        renderer: 'canvas2d',
        zoom: 1.5,
        package_lost: false,
        ...o,
    }) as unknown as Event;

let client: EngineClient;
let onCrash: ReturnType<typeof vi.fn<() => void>>;

/** Wait until the fake worker has been sent a message of `type`. */
const posted = (type: string, w: () => FakeWorker = worker) =>
    vi.waitFor(() => {
        const m = w().byType(type);
        if (!m) throw new Error(`no ${type} posted yet`);
        return m;
    });

beforeEach(async () => {
    FakeWorker.instances = [];
    vi.stubGlobal('Worker', FakeWorker);
    vi.spyOn(console, 'error').mockImplementation(() => undefined);
    vi.spyOn(console, 'warn').mockImplementation(() => undefined);
    /* A pristine primary log + streak + choice for each test. */
    await eventLog.openEventLog('doc');
    await eventLog.clearRendererStreak();
    await eventLog.saveRendererPref(undefined);
    onCrash = vi.fn<() => void>();
    client = new EngineClient('doc', onCrash);
});
afterEach(() => {
    vi.useRealTimers();
    vi.unstubAllGlobals();
});

/** A client in a session where the GPU renderer was chosen (#233): the test
 *  hook `?mockBackend=vello` stands in for the choice in Settings. */
const gpuClient = (): EngineClient => {
    vi.stubGlobal('location', { search: '?mockBackend=vello' });
    return new EngineClient('doc', onCrash);
};

describe('init', () => {
    it('boots a fresh session: INIT carries the document id, log db and the canvas (transferred)', async () => {
        const c = canvas();
        const p = client.init(c);
        const init = await posted('INIT');
        expect(init).toMatchObject({ documentId: 'doc', logDb: 'engine-log', canvas: c });
        expect(worker().transfers.at(-1)).toEqual([c]);
        worker().reply(init.id, { renderer: 'canvas2d', probed: false, crossOriginIsolated: true });
        await p;
        expect(client.renderer).toBe('canvas2d');
        expect(client.rendererDowngrade).toBeUndefined();
    });

    /* Issue #233 - the GPU renderer draws the first page and no pictures. A
       browser that offers WebGPU must not get it unasked. */
    it('never asks for the GPU renderer unless somebody chose it, at boot and in a recovery', async () => {
        const boot = client.init(canvas());
        const init = await posted('INIT');
        expect(init).not.toHaveProperty('probeGpu');
        worker().reply(init.id, { renderer: 'canvas2d', probed: false });
        await boot;
        expect(client.rendererProbed).toBe(false);

        const booted = worker();
        booted.trap();
        const back = client.recover(canvas());
        const recover = await posted('RECOVER');
        expect(recover).not.toHaveProperty('probeGpu');
        worker().reply(recover.id, { renderer: 'canvas2d' }, recoveredEvt());
        await back;
        expect(client.rendererProbed).toBe(false);
    });

    it('chosen in Settings it is asked for from then on, until Canvas2D is chosen again', async () => {
        /* The shell mounts a fresh canvas and recovers whenever the engine
           asks for it (here: the switch retires the worker). */
        onCrash.mockImplementation(() => void client.recover(canvas()));
        const boot = client.init(canvas());
        worker().reply((await posted('INIT')).id, { renderer: 'canvas2d', probed: false });
        await boot;

        for (const [kind, wanted] of [
            ['vello', true],
            ['canvas2d', undefined],
        ] as const) {
            const old = worker();
            const switched = client.setRenderer(kind);
            old.reply((await posted('RETIRE', () => old)).id);
            await vi.waitFor(() => expect(worker()).not.toBe(old));
            const recover = await posted('RECOVER');
            expect(recover.probeGpu).toBe(wanted);
            worker().reply(recover.id, { renderer: kind }, recoveredEvt({ renderer: kind }));
            await switched;
            expect(client.renderer).toBe(kind);
            expect(client.rendererProbed).toBe(kind === 'vello');
        }
    });

    /* Issue #444 - what was chosen in Settings is there after a reload. */
    it('the chosen renderer is the next page’s, too', async () => {
        onCrash.mockImplementation(() => void client.recover(canvas()));
        const choose = async (act: () => Promise<void>, kind: string, draws: string) => {
            const old = worker();
            const done = act();
            old.reply((await posted('RETIRE', () => old)).id);
            await vi.waitFor(() => expect(worker()).not.toBe(old));
            const recover = await posted('RECOVER');
            expect(recover.probeGpu, kind).toBe(kind === 'vello' ? true : undefined);
            worker().reply(recover.id, { renderer: draws }, recoveredEvt({ renderer: draws }));
            await done;
        };
        const start = async (next: EngineClient, draws: string): Promise<unknown> => {
            client = next;
            const boot = client.init(canvas());
            const init = await posted('INIT');
            worker().reply(init.id, { renderer: draws, probed: init.probeGpu === true });
            await boot;
            return init.probeGpu;
        };
        expect(await start(client, 'canvas2d'), 'nobody chose').toBeUndefined();
        expect(client.rendererChoice.chosen).toBeUndefined();
        await choose(() => client.setRenderer('vello'), 'vello', 'vello');

        expect(await start(new EngineClient('doc', onCrash), 'vello')).toBe(true);
        expect(client.rendererChoice).toMatchObject({ chosen: 'vello', fallback: undefined });
        await choose(() => client.setRenderer('canvas2d'), 'canvas2d', 'canvas2d');

        expect(await start(gpuClient(), 'canvas2d'), 'the hook only stands in').toBeUndefined();
        expect(client.rendererChoice.chosen).toBe('canvas2d');
        /* Issue #444 - "Retry" is the same act: it ends when the engine is up. */
        await choose(() => client.retryGpuRenderer(), 'vello', 'canvas2d');
        expect(client.renderer).toBe('canvas2d');
        /* Issue #331 - and says when there is no GPU for it. */
        expect(client.rendererChoice).toMatchObject({ chosen: 'vello', fallback: 'no-adapter' });
        expect(client.lastRecovery?.rendererUnavailable).toBe(true);

        expect(await start(new EngineClient('doc', onCrash), 'canvas2d')).toBe(true);
        expect(client.rendererChoice.fallback).toBe('no-adapter');
        expect(client.lastRecovery, 'a start is no news').toBeUndefined();
    });

    it('a failed INIT reply rejects with the worker error', async () => {
        const p = client.init(canvas());
        const init = await posted('INIT');
        worker().onmessage?.({ data: { id: init.id, ok: false, error: 'no webgpu adapter' } });
        await expect(p).rejects.toThrow('no webgpu adapter');
    });

    it('a persisted Vello streak at the limit boots on Canvas2D WITHOUT probing, chosen or not', async () => {
        await eventLog.saveRendererStreak({
            renderer: 'vello',
            count: VELLO_TRAP_LIMIT,
            at: Date.now() - 1000,
            live: false,
        });
        client = gpuClient();
        const p = client.init(canvas());
        const init = await posted('INIT');
        expect(init).not.toHaveProperty('probeGpu');
        expect(client.rendererDowngrade).toMatchObject({
            from: 'vello',
            to: 'canvas2d',
            reason: 'CRASH_LOOP',
            consecutive_traps: VELLO_TRAP_LIMIT,
        });
        worker().reply(init.id, { renderer: 'canvas2d', probed: false });
        await p;
        expect(client.renderer).toBe('canvas2d');
        /* Issue #331 - the banner says so: it is not what was chosen. */
        expect(client.rendererChoice).toMatchObject({ chosen: 'vello', fallback: 'failed-before' });
    });

    it('where nobody chose the GPU renderer, a streak changes nothing', async () => {
        await eventLog.saveRendererStreak({
            renderer: 'vello',
            count: VELLO_TRAP_LIMIT,
            at: Date.now() - 1000,
            live: false,
        });
        const p = client.init(canvas());
        const init = await posted('INIT');
        expect(init).not.toHaveProperty('probeGpu');
        worker().reply(init.id, { renderer: 'canvas2d', probed: false });
        await p;
        expect(client.rendererDowngrade).toBeUndefined();
        expect(client.rendererChoice.fallback).toBeUndefined();
    });

    /* Issue #271 - two quick reloads were two crashes where the browser's storage
       is blocked: the goodbye of a closed page never got there. */
    it('a page that cannot say goodbye is not taken for a crashed one', async () => {
        const live = { renderer: 'vello', count: 1, at: Date.now() - 1000, live: true, token: 'g' };
        const blocked = () => {
            throw new DOMException('blocked', 'SecurityError');
        };
        const store = new Map<string, string>();
        const works = {
            getItem: (k: string) => store.get(k) ?? null,
            setItem: (k: string, v: string) => void store.set(k, v),
            removeItem: (k: string) => void store.delete(k),
        };
        for (const [name, localStorage, streak, told] of [
            ['works', works, 2, true],
            ['blocked', { getItem: blocked, setItem: blocked, removeItem: blocked }, 1, false],
            ['takes nothing', { ...works, setItem: blocked }, 1, false],
        ] as const) {
            vi.stubGlobal('localStorage', localStorage);
            await eventLog.saveRendererStreak(live);
            client = gpuClient();
            const p = client.init(canvas());
            const init = await posted('INIT');
            expect(init.probeGpu, name).toBe(streak < VELLO_TRAP_LIMIT ? true : undefined);
            worker().reply(init.id, { renderer: 'canvas2d', probed: init.probeGpu === true });
            await p;
            expect(client.rendererChoice.exitsUnknown, name).toBe(!told);
        }
    });

    it('a stale streak (> 24 h) is discarded and the boot probes normally', async () => {
        await eventLog.saveRendererStreak({
            renderer: 'vello',
            count: 9,
            at: Date.now() - 25 * 60 * 60 * 1000,
            live: false,
        });
        client = gpuClient();
        const p = client.init(canvas());
        const init = await posted('INIT');
        expect(init).toMatchObject({ probeGpu: true });
        worker().reply(init.id, { renderer: 'vello', probed: true });
        await p;
        /* The stale count of 9 is gone: the Vello generation that booted
           starts a fresh, live record at 0. */
        await vi.waitFor(async () => {
            expect((await eventLog.loadRendererStreak())?.count ?? 0).toBe(0);
        });
    });

    it('an unreadable streak is no streak (the boot still proceeds)', async () => {
        const spy = vi.spyOn(eventLog, 'loadRendererStreak').mockRejectedValue(new Error('idb'));
        client = gpuClient();
        const p = client.init(canvas());
        const init = await posted('INIT');
        expect(init).toMatchObject({ probeGpu: true });
        worker().reply(init.id, { renderer: 'canvas2d', probed: true });
        await p;
        spy.mockRestore();
    });
});

describe('recover', () => {
    /** Seed the log: two commands and a snapshot at seq 1. */
    async function seedLog(): Promise<void> {
        await eventLog.appendCommand(1, { type: 'INSERT_TEXT', text: 'a' } as Command);
        await eventLog.appendCommand(2, { type: 'INSERT_TEXT', text: 'b' } as Command);
        await eventLog.persistSnapshot(1, new Uint8Array([7, 7]), undefined, { pin: true });
    }

    async function trapAndRecover(c = canvas()): Promise<{ p: Promise<void>; recover: Sent; c: OffscreenCanvas }> {
        worker().trap();
        const dead = worker();
        const p = client.recover(c);
        await vi.waitFor(() => {
            if (FakeWorker.instances.at(-1) === dead) throw new Error('not respawned yet');
        });
        const recover = await posted('RECOVER');
        return { p, recover, c };
    }

    it('respawns a fresh worker and posts RECOVER with the persisted candidates, tail and lastSeq', async () => {
        await seedLog();
        const before = client.generation;
        const { p, recover, c } = await trapAndRecover();
        expect(client.generation).toBe(before + 1);
        expect(FakeWorker.instances).toHaveLength(2);
        expect(recover).toMatchObject({
            logDb: 'engine-log',
            canvas: c,
            lastSeq: 2,
        });
        const candidates = recover.candidates as eventLog.RecoveryCandidate[];
        /* Newest snapshot first, then the snapshot-less log base. */
        expect(candidates.map((x) => x.seq)).toEqual([1, 0]);
        expect(candidates[0]!.snapshot).toEqual(new Uint8Array([7, 7]));
        expect(candidates[1]!.snapshot).toHaveLength(0);
        expect((recover.commands as eventLog.LoggedCommand[]).map((x) => x.seq)).toEqual([1, 2]);
        expect(recover).not.toHaveProperty('probeGpu');
        /* The canvas and every snapshot buffer travel as transferables. */
        const transfer = worker().transfers.at(-1)!;
        expect(transfer[0]).toBe(c);
        expect(transfer).toContain(candidates[0]!.snapshot.buffer);
        worker().reply(recover.id, { restored: true, appliedCommands: 1, renderer: 'canvas2d' }, recoveredEvt());
        await p;
    });

    it('names the base of the engine that dies, when that one was brought back too (#1427)', async () => {
        await seedLog();
        const first = await trapAndRecover();
        expect(first.recover).not.toHaveProperty('recoveredFrom');
        worker().reply(first.recover.id, { restored: true, baseSeq: 1 }, recoveredEvt());
        await first.p;
        const second = await trapAndRecover();
        expect(second.recover).toMatchObject({ recoveredFrom: 1 });
        worker().reply(second.recover.id, { restored: true, baseSeq: 1 }, recoveredEvt());
        await second.p;
    });

    it('folds the worker reply into RecoveryInfo (restored, applied, zoom, degradations, journal gap)', async () => {
        await seedLog();
        const { p, recover } = await trapAndRecover();
        worker().reply(
            recover.id,
            {
                restored: true,
                appliedCommands: 1,
                renderer: 'canvas2d',
                crossOriginIsolated: true,
                snapshotFallbacks: 1,
                packageFallbacks: 2,
                packageLost: true,
                pinnedBase: true,
                tailDropped: true,
                baseTakenAt: 12345,
                journalGap: 3,
                boundsRepaired: 4,
                refusedCommands: 2,
                logComplete: true,
            },
            recoveredEvt({ device_scale: 2.5 }),
        );
        await p;
        expect(client.lastRecovery).toMatchObject({
            restored: true,
            appliedCommands: 1,
            renderer: 'canvas2d',
            zoom: 1.5,
            deviceScale: 2.5,
            layoutRestored: true,
            snapshotFallbacks: 1,
            packageFallbacks: 2,
            packageLost: true,
            pinnedBase: true,
            tailDropped: true,
            baseSnapshotAt: 12345,
            journalGap: 3,
            boundsRepaired: 4,
            refusedCommands: 2,
            logTruncated: false,
            cause: 'trap',
        } satisfies Partial<RecoveryInfo>);
    });

    it('a recovery that restored nothing from a pruned log reports logTruncated; absent fields default', async () => {
        await seedLog();
        const { p, recover } = await trapAndRecover();
        worker().reply(
            recover.id,
            { restored: false, logComplete: false },
            recoveredEvt({ snapshot_restored: false }),
        );
        await p;
        expect(client.lastRecovery).toMatchObject({
            restored: false,
            logTruncated: true,
            journalGap: 0,
            boundsRepaired: 0,
            refusedCommands: 0,
            snapshotFallbacks: 0,
            packageLost: false,
            baseSnapshotAt: undefined,
            layoutRestored: false,
        });
    });

    it('notifies onRecovery listeners only AFTER lastRecovery is final', async () => {
        await seedLog();
        const seen: Array<RecoveryInfo | undefined> = [];
        client.onRecovery((info) => seen.push(client.lastRecovery === info ? info : undefined));
        const { p, recover } = await trapAndRecover();
        worker().reply(recover.id, { restored: true, appliedCommands: 2 }, recoveredEvt());
        await p;
        expect(seen).toHaveLength(1);
        expect(seen[0]).toBeDefined();
    });

    it('an unreadable event log recovers onto an empty log instead of stranding the client', async () => {
        const spy = vi.spyOn(eventLog, 'loadRecoveryLog').mockRejectedValue(new Error('corrupt'));
        const { p, recover } = await trapAndRecover();
        expect(recover.candidates).toEqual([{ seq: 0, snapshot: new Uint8Array(0) }]);
        expect(recover.commands).toEqual([]);
        expect(recover.logComplete).toBe(false);
        /* Issue #653 - no new row takes the number of one that is still stored: the
           engine sets aside what the log holds before it writes (#1128). */
        expect(recover.log).toEqual({ session: expect.any(String), unread: true });
        spy.mockRestore();
        worker().reply(recover.id, { restored: false, logComplete: false }, recoveredEvt({ snapshot_restored: false }));
        await p;
        expect(client.lastRecovery?.logTruncated).toBe(true);
    });

    it('a failed RECOVER reply rejects', async () => {
        await seedLog();
        const { p, recover } = await trapAndRecover();
        worker().onmessage?.({ data: { id: recover.id, ok: false, error: 'replay blew up' } });
        await expect(p).rejects.toThrow('replay blew up');
    });

    it('requests sent to the dead worker are abandoned when the new generation spawns', async () => {
        const pending = client.dispatch({ type: 'INSERT_TEXT', text: 'x' } as Command);
        pending.catch(() => undefined);
        worker().trap();
        await expect(pending).rejects.toThrow();
        await seedLog();
        const { p, recover } = await trapAndRecover();
        worker().reply(recover.id, { restored: true }, recoveredEvt());
        await p;
        expect(client.generation).toBe(2);
    });
});

/* ---- Issue #906: a document opened while the editor is loading ------------ */

describe('a document opened during the boot (#906)', () => {
    const open = { type: 'OPEN_DOCUMENT', bytes: new Uint8Array(1), format: 'docx' } as Command;
    const loaded = { type: 'DOCUMENT_LOADED' } as unknown as Event;
    const refused = { type: 'ERROR', message: 'damaged' } as unknown as Event;
    const cmds = (): Array<string | undefined> => worker().sent.map((m) => m.cmd?.type ?? m.type);

    /** A client whose engine has started. */
    async function started(): Promise<void> {
        const p = client.init(canvas());
        const init = await posted('INIT');
        worker().reply(init.id, { renderer: 'canvas2d' });
        await p;
    }

    it('commands dispatched while init() prepares are posted right behind INIT, in order', async () => {
        const boot = client.init(canvas());
        const opened = client.dispatch(open);
        const typed = client.dispatch({ type: 'INSERT_TEXT', text: 'a' } as Command);
        /* Nothing reaches a worker that has no engine yet. */
        expect(cmds()).toEqual([]);
        expect(client.writesInFlight).toBe(2);
        const init = await posted('INIT');
        expect(cmds()).toEqual(['INIT', 'OPEN_DOCUMENT', 'INSERT_TEXT']);
        worker().reply(init.id, { renderer: 'canvas2d' });
        await boot;
        for (const m of worker().sent.slice(1)) worker().reply(m.id, {}, loaded);
        expect((await opened).type).toBe('DOCUMENT_LOADED');
        await typed;
        /* From here on a command is posted at once. */
        void client.dispatch({ type: 'PING' } as Command);
        expect(cmds().at(-1)).toBe('PING');
    });

    it('a boot that recovers posts them behind RECOVER, to the worker that lives on', async () => {
        await clearArchive();
        await unsavedSession('kept in place');
        failArchiveWrites();
        const boot = client.init(canvas());
        const opened = client.dispatch(open);
        const recover = await posted('RECOVER');
        expect(cmds()).toEqual(['RECOVER', 'OPEN_DOCUMENT']);
        worker().reply(recover.id, { restored: true }, recoveredEvt());
        worker().reply(worker().sent[1]!.id, {}, loaded);
        await boot;
        expect((await opened).type).toBe('DOCUMENT_LOADED');
        vi.restoreAllMocks();
    });

    it('a boot that fails before INIT does not swallow the commands it held', async () => {
        vi.spyOn(FakeWorker.prototype, 'postMessage').mockImplementationOnce(() => {
            throw new Error('canvas already transferred');
        });
        const boot = client.init(canvas());
        const held = client.dispatch(open);
        await expect(boot).rejects.toThrow('canvas already transferred');
        /* Posted after all: the worker answers it (with its own refusal). */
        worker().onmessage?.({
            data: { id: worker().sent.at(-1)!.id, ok: false, error: 'engine not initialized' },
        });
        await expect(held).rejects.toThrow('engine not initialized');
        vi.restoreAllMocks();
    });

    it('openingDocument settles with the reply; only an open that took effect is held', async () => {
        await started();
        expect(client.openingDocument).toBeUndefined();
        expect(client.holdsDocument).toBe(false);

        const bad = client.dispatch(open);
        const first = client.openingDocument;
        expect(first).toBeInstanceOf(Promise);
        worker().reply(worker().sent.at(-1)!.id, {}, refused);
        await bad;
        await first;
        expect(client.openingDocument).toBeUndefined();
        expect(client.holdsDocument).toBe(false);

        const good = client.dispatch(open);
        worker().reply(worker().sent.at(-1)!.id, {}, loaded);
        await good;
        expect(client.holdsDocument).toBe(true);
        /* An ordinary edit is no opening. */
        void client.dispatch({ type: 'INSERT_TEXT', text: 'a' } as Command);
        expect(client.openingDocument).toBeUndefined();
    });

    it('a second open keeps openingDocument pending after the first settles', async () => {
        await started();
        const a = client.dispatch(open);
        const first = client.openingDocument;
        const b = client.dispatch(open);
        const second = client.openingDocument;
        expect(second).not.toBe(first);
        const [ma, mb] = worker().sent.slice(-2);
        worker().reply(ma!.id, {}, loaded);
        await a;
        expect(client.openingDocument).toBe(second);
        worker().reply(mb!.id, {}, loaded);
        await b;
        expect(client.openingDocument).toBeUndefined();
    });

    it('an open the dying worker never answered settles and is not held', async () => {
        await started();
        const lost = client.dispatch(open);
        lost.catch(() => undefined);
        const opening = client.openingDocument;
        worker().trap();
        await expect(lost).rejects.toThrow('trapped');
        await opening;
        expect(client.holdsDocument).toBe(false);
    });

    it.each([
        /* Opened while the fonts loaded: the document, no layout config. */
        [{ document_restored: true }, true, false],
        [{ document_restored: true, device_scale: 2 }, true, true],
        /* Nothing in the log: the shell shows its start page. */
        [{ document_restored: false, snapshot_restored: false }, false, false],
    ])('a recovery answers from its own report: %o', async (report, holds, layout) => {
        await started();
        const opened = client.dispatch(open);
        worker().reply(worker().sent.at(-1)!.id, {}, loaded);
        await opened;
        worker().trap();
        const dead = worker();
        const p = client.recover(canvas());
        await vi.waitFor(() => {
            if (worker() === dead) throw new Error('not respawned yet');
        });
        const recover = await posted('RECOVER');
        worker().reply(
            recover.id,
            { restored: (report as { snapshot_restored?: boolean }).snapshot_restored !== false },
            recoveredEvt(report),
        );
        await p;
        expect(client.holdsDocument).toBe(holds);
        expect(client.lastRecovery?.layoutRestored).toBe(layout);
    });
});

/* ---- Issues #646 / #649: the archived previous session -------------------- */

const insertText = (text: string): Command => ({ type: 'INSERT_TEXT', text }) as Command;

/** Texts of the active log's command rows. */
async function activeTexts(): Promise<string[]> {
    return (await eventLog.loadRecoveryLog()).commands.map(
        (c) => (c.cmd as { text?: string }).text ?? c.cmd.type,
    );
}

/** An empty archive ring (fake-indexeddb is shared by every test here). */
async function clearArchive(): Promise<void> {
    for (const e of await eventLog.listArchive()) await eventLog.discardArchive(e.id);
}

/** What a page that typed and never saved leaves in the active log. */
async function unsavedSession(text: string): Promise<void> {
    await eventLog.appendCommand(1, insertText(text));
    await eventLog.writeCleanMarker(false);
}

/** Fail every `put` into the `archive` store, as a full quota does. */
function failArchiveWrites(): void {
    const realPut = IDBObjectStore.prototype.put;
    vi.spyOn(IDBObjectStore.prototype, 'put').mockImplementation(function (
        this: IDBObjectStore,
        ...args: Parameters<IDBObjectStore['put']>
    ) {
        if (this.name === 'archive') {
            throw new DOMException('The quota has been exceeded.', 'QuotaExceededError');
        }
        return realPut.apply(this, args);
    });
}

describe('a previous session that cannot be set aside (#646)', () => {
    beforeEach(clearArchive);

    it('is reopened in place (RECOVER), never cleared by INIT', async () => {
        await unsavedSession('precious unsaved words');
        failArchiveWrites();
        const boot = worker();
        const p = client.init(canvas());
        const recover = await posted('RECOVER');
        /* No new session was started over the log. */
        expect(FakeWorker.instances.some((w) => w.byType('INIT'))).toBe(false);
        expect(boot.terminated).toBe(true);
        expect((recover.commands as eventLog.LoggedCommand[]).map((c) => c.seq)).toEqual([1]);
        worker().reply(
            recover.id,
            { restored: false, appliedCommands: 1, logComplete: true },
            recoveredEvt({ snapshot_restored: false, applied_commands: 1 }),
        );
        await p;
        expect(client.lastRecovery?.cause).toBe('session-kept');
        expect(client.hasUnsavedChanges).toBe(true);
        /* The log still holds the session; nothing was offered. */
        expect(await activeTexts()).toEqual(['precious unsaved words']);
        expect(await eventLog.listArchive()).toEqual([]);
        expect(client.previousSessions).toEqual([]);
    });

    it('a successful archive still offers it and starts a new session', async () => {
        await unsavedSession('kept aside');
        const p = client.init(canvas());
        const init = await posted('INIT');
        worker().reply(init.id, { renderer: 'canvas2d' });
        await p;
        expect(client.previousSessions).toHaveLength(1);
        expect(client.previousSessions[0]!.commandCount).toBe(1);
    });

    it('is not reopened when only another tab can read it (#446)', async () => {
        setRowKey(await tabRowKey());
        await eventLog.appendCommand(1, insertText('of a closed tab'), { sealed: true });
        await eventLog.writeCleanMarker(false);
        failArchiveWrites();
        const p = client.init(canvas());
        const init = await posted('INIT');
        worker().reply(init.id, { renderer: 'canvas2d' });
        await p;
        expect(FakeWorker.instances.some((w) => w.byType('RECOVER'))).toBe(false);
        expect(client.previousSessions).toEqual([]);
        expect(client.hasUnsavedChanges).toBe(false);
    });

    it('a clean log is neither archived nor reopened', async () => {
        await eventLog.appendCommand(1, insertText('saved'));
        failArchiveWrites();
        const p = client.init(canvas());
        const init = await posted('INIT');
        worker().reply(init.id, { renderer: 'canvas2d' });
        await p;
        expect(client.previousSessions).toEqual([]);
    });
});

describe('Recover previous document (#649)', () => {
    let oldId: string;

    /** Archive an "old" unsaved session, then boot a fresh, clean one. */
    beforeEach(async () => {
        await clearArchive();
        await unsavedSession('old words');
        await eventLog.writeDocumentName('Old.docx');
        oldId = await eventLog.archiveLog();
        await eventLog.openEventLog('doc');
        const p = client.init(canvas());
        const init = await posted('INIT');
        worker().reply(init.id, { renderer: 'canvas2d' });
        await p;
        expect(client.previousSessions.map((s) => s.id)).toEqual([oldId]);
    });

    /** The user types in the new session (the worker logs it). */
    async function typeInCurrent(text: string): Promise<void> {
        const sent = client.dispatch(insertText(text));
        const w = worker();
        const msg = await vi.waitFor(() => {
            const m = w.sent.find((x) => (x.cmd as { text?: string } | undefined)?.text === text);
            if (!m) throw new Error('not sent');
            return m;
        });
        w.reply(msg.id, {}, { type: 'SELECTION_CHANGED' } as unknown as Event);
        await sent;
        await unsavedSession(text);
        expect(client.hasUnsavedChanges).toBe(true);
    }

    /** Answer the RETIRE, then run what the shell's onCrash does
     *  (`recover()` on a fresh canvas) and answer its RECOVER. */
    async function retireAndRecover(opts: { answerRetire?: boolean } = {}): Promise<void> {
        const retiring = worker();
        const retire = await posted('RETIRE');
        if (opts.answerRetire !== false) retiring.reply(retire.id);
        await vi.waitFor(() => expect(onCrash).toHaveBeenCalled());
        const r = client.recover(canvas());
        await vi.waitFor(() => {
            if (worker() === retiring) throw new Error('not respawned yet');
        });
        const rec = await posted('RECOVER');
        worker().reply(rec.id, { restored: true, appliedCommands: 1 }, recoveredEvt());
        await r;
    }

    it('sets the current unsaved session aside first: it becomes an offer, nothing is lost', async () => {
        await typeInCurrent('current words');
        const p = client.recoverPreviousSession(oldId);
        await retireAndRecover();
        await p;
        expect(client.lastRecovery?.cause).toBe('session-restore');
        expect(await activeTexts()).toEqual(['old words']);
        const offers = client.previousSessions;
        expect(offers).toHaveLength(1);
        expect(offers[0]!.id).not.toBe(oldId);

        /* ... and recovering THAT offer brings the current session back. */
        onCrash.mockClear();
        const back = client.recoverPreviousSession(offers[0]!.id);
        await retireAndRecover();
        await back;
        expect(await activeTexts()).toEqual(['current words']);
        /* The restored "old" session was unsaved by construction: set aside. */
        expect(client.previousSessions).toHaveLength(1);
    });

    it('#1464: from the press on, what is typed is for the document that comes back', async () => {
        const { coming } = nextDocumentFor(client);
        const atTheStart: boolean[] = [];
        onCrash.mockImplementation(() => atTheStart.push(coming()));
        expect(coming()).toBe(false);
        const p = client.recoverPreviousSession(oldId);
        expect(coming(), 'in the task of the press').toBe(true);
        await retireAndRecover();
        expect(atTheStart, 'until the shell knows that there is no engine').toEqual([true]);
        expect(coming(), 'or a page that goes meanwhile would not take it along').toBe(false);
        await p;
    });

    it('#1464: it goes to the engine that stays when this session cannot be set aside', async () => {
        const { coming } = nextDocumentFor(client);
        const p = client.recoverPreviousSession(oldId);
        worker().reply((await posted('RETIRE')).id, { ok: false, unlogged: true });
        await expect(p).rejects.toThrow(/could not be set aside/);
        expect(coming()).toBe(false);
        expect(onCrash).not.toHaveBeenCalled();
    });

    it('#1258: what comes back has its name, and the engine is told', async () => {
        const told = () => worker().sent.filter((m) => m.type === 'DOCUMENT_NAMED');
        client.nameDocument('Current.docx');
        client.nameDocument('Current.docx');
        expect(told()).toMatchObject([{ name: 'Current.docx' }]);

        expect(client.previousSessions[0]?.documentName).toBe('Old.docx');
        const p = client.recoverPreviousSession(oldId);
        await retireAndRecover();
        await p;
        expect(client.lastRecovery?.documentName).toBe('Old.docx');
        expect(told()).toMatchObject([{ name: 'Old.docx' }]);
    });

    it('a clean current session is replaced without an offer of its own', async () => {
        const p = client.recoverPreviousSession(oldId);
        await retireAndRecover();
        await p;
        expect(await activeTexts()).toEqual(['old words']);
        expect(client.previousSessions).toEqual([]);
    });

    it('#1022: a current session that was only downloaded gives way too, and is offered', async () => {
        client.subscribe((e) => {
            if (e.type === 'DOCUMENT_SAVED') client.savedAsDownload();
        });
        await typeInCurrent('current words');
        const save = client.dispatch({ type: 'SAVE_DOCUMENT', format: 'docx' } as Command);
        worker().reply(worker().sent.at(-1)!.id, {}, { type: 'DOCUMENT_SAVED' } as unknown as Event);
        await save;
        await eventLog.writeCleanMarker(true);
        expect(client.hasUnsavedChanges).toBe(false);
        const p = client.recoverPreviousSession(oldId);
        await retireAndRecover();
        await p;
        expect(await activeTexts()).toEqual(['old words']);
        expect(client.previousSessions).toMatchObject([{ replaced: true }]);
    });

    it('a discarded offer goes at once, and is back when it could not be deleted', async () => {
        let refuse: (e: Error) => void = () => undefined;
        const deletion = vi
            .spyOn(eventLog, 'discardArchive')
            .mockImplementationOnce(() => new Promise((_, no) => (refuse = no)));
        const stuck = client.discardPreviousSession(oldId);
        expect(client.previousSessions).toEqual([]);
        refuse(new Error('disk'));
        await expect(stuck).rejects.toThrow('disk');
        expect(client.previousSessions.map((s) => s.id)).toEqual([oldId]);

        deletion.mockRestore();
        await client.discardPreviousSession();
        expect(client.previousSessions).toEqual([]);
        expect(await eventLog.listArchive()).toEqual([]);
    });

    it('a full ring never evicts the entry being recovered to make room for the current session', async () => {
        for (const t of ['s2', 's3']) {
            await eventLog.openEventLog('doc');
            await unsavedSession(t);
            await eventLog.archiveLog();
        }
        await eventLog.openEventLog('doc');
        /* Refresh the offers: three entries, `oldId` the oldest. */
        await client.discardPreviousSession('none');
        expect(client.previousSessions.map((s) => s.id)).toContain(oldId);
        expect(client.previousSessions).toHaveLength(3);
        await typeInCurrent('current words');
        const p = client.recoverPreviousSession(oldId);
        await retireAndRecover();
        await p;
        expect(await activeTexts()).toEqual(['old words']);
        /* s2 and s3 stay; the current session took the recovered one's place. */
        expect(client.previousSessions).toHaveLength(3);
        expect(client.previousSessions.map((s) => s.id)).not.toContain(oldId);
    });

    it('a retirement that times out: the old worker is terminated BEFORE the active log is swapped', async () => {
        vi.useFakeTimers({ toFake: ['setTimeout', 'clearTimeout'] });
        const realRestore = eventLog.restoreArchive;
        const live = worker();
        let terminatedAtSwap: boolean | undefined;
        vi.spyOn(eventLog, 'restoreArchive').mockImplementation(async (id?: string) => {
            terminatedAtSwap = live.terminated;
            return realRestore(id);
        });
        const p = client.recoverPreviousSession(oldId);
        await posted('RETIRE');
        await vi.advanceTimersByTimeAsync(3000 + 2500);
        vi.useRealTimers();
        await retireAndRecover({ answerRetire: false });
        await p;
        expect(terminatedAtSwap).toBe(true);
        expect(await activeTexts()).toEqual(['old words']);
    });

    it('a current session that cannot be set aside is not replaced: Recover rejects, the session comes back', async () => {
        await typeInCurrent('current words');
        failArchiveWrites();
        const p = client.recoverPreviousSession(oldId);
        p.catch(() => undefined);
        await retireAndRecover();
        await expect(p).rejects.toThrow(/could not be set aside/);
        expect(client.lastRecovery?.cause).toBe('engine-reload');
        expect(await activeTexts()).toEqual(['current words']);
        expect(client.previousSessions.map((s) => s.id)).toEqual([oldId]);
    });
});

/* ---- Issue #1128: a log that could not be opened for this session --------- */

describe('a log that is not this session’s (#1128)', () => {
    beforeEach(clearArchive);

    /** A client whose engine runs; `opened` is what its worker says of the log. */
    async function started(opened: boolean): Promise<eventLog.LogStart> {
        const boot = client.init(canvas());
        const init = await posted('INIT');
        worker().reply(init.id, { renderer: 'canvas2d', logOpen: opened });
        await boot;
        return init.log as eventLog.LogStart;
    }

    async function crashed(): Promise<Sent> {
        const dead = worker();
        dead.trap();
        void client.recover(canvas());
        await vi.waitFor(() => expect(worker()).not.toBe(dead));
        return posted('RECOVER');
    }

    /** Something is typed, and the worker says that it is the log's row `row`. */
    async function typed(text: string, row: number): Promise<void> {
        const answered = client.dispatch(insertText(text));
        const reply = { type: 'SELECTION_CHANGED' } as unknown as Event;
        worker().reply(worker().sent.at(-1)!.id, { row, documentChanged: true }, reply);
        await answered;
    }

    it('a crash brings back what this page has, never another session’s document', async () => {
        await eventLog.appendCommand(1, insertText('saved last week'));
        const log = await started(false);
        expect(log).toMatchObject({ unread: false });
        await typed('only here', 1);
        const recover = await crashed();
        expect(recover).toMatchObject({
            commands: [{ seq: 1, cmd: insertText('only here') }],
            unstored: [1],
            lastSeq: 1,
            logComplete: true,
            unsaved: true,
        });
        expect(recover.log, 'the worker still has to open it').toMatchObject({ unread: false });
    });

    it('a copy the browser is still writing down does not hide the key the engine hangs in', async () => {
        await started(false);
        client.keepPictures('copy', '<p>small</p>');
        for (const text of ['x', 'y']) client.dispatch(insertText(text)).catch(() => undefined);
        client.forceTrap();
        void client.recover(canvas());
        const recover = await posted('RECOVER');
        expect(recover.commands).toEqual([{ seq: 1, cmd: insertText('y') }]);
    });

    it('a page reload while the next engine is still coming up takes the newest changes along', async () => {
        const { session } = await started(true);
        await eventLog.openEventLog('doc', session);
        await typed('of today', 1);
        await crashed();
        expect(await activeTexts(), 'the dead engine had not stored it').toEqual([]);
        await client.prepareCarryOver();
        expect(await activeTexts()).toEqual(['of today']);
        expect(await eventLog.loadCleanMarker(), 'and is unsaved there').toBe(false);
        expect(client.hasUnsavedChanges, 'the page may go').toBe(false);
        client.typedAhead = () => [undefined];
        expect(client.hasUnsavedChanges, 'not with keys that wait: no log has them').toBe(true);
        client.typedForNext = () => 1;
        expect(client.hasUnsavedChanges, 'but for the document that comes (#1436)').toBe(false);
    });

    it('an engine whose files do not come: the newest changes are stored without it', async () => {
        const { session } = await started(true);
        await eventLog.openEventLog('doc', session);
        await typed('of today', 1);
        worker().trap();
        const recovering = client.recover(canvas());
        await posted('RECOVER');
        worker().onerror?.({ message: 'not found' });
        await expect(recovering).rejects.toThrow('not found');
        await vi.waitFor(async () => expect(await activeTexts()).toEqual(['of today']));
    });

    /** What the worker says when the document gets a password, or loses it. */
    const password = (state: string): void =>
        worker().onmessage?.({ data: { evt: { type: 'DOCUMENT_PASSWORD', state } } });

    it('what the page stores of a document with a password only this tab can read (#446)', async () => {
        const { session } = await started(true);
        await eventLog.openEventLog('doc', session);
        password('Set');
        await typed('secret', 1);
        /* Another document takes its place before that is stored. */
        password('None');
        await typed('open to all', 2);
        await crashed();
        await client.prepareCarryOver();
        expect((await eventLog.loadRecoveryLog()).commands).toEqual([
            { seq: 1, cmd: insertText('secret'), sealed: true },
            { seq: 2, cmd: insertText('open to all') },
        ]);
    });

    /** An open that brings `word`, and what the engine says to it. */
    async function opened(word: string, evt: unknown): Promise<void> {
        const cmd = { type: 'OPEN_DOCUMENT', format: 'docx', name: 'a.docx', password: word };
        const answered = client.dispatch(cmd as unknown as Command);
        worker().reply(worker().sent.at(-1)!.id, { row: 1 }, evt as Event);
        await answered;
    }

    it('a crash opens a document with its password again, where nothing was stored (#445)', async () => {
        await started(false);
        password('Set');
        await opened('geheim', { type: 'DOCUMENT_LOADED' });
        await typed('in it', 2);
        const { commands, passwords } = await crashed();
        const [open, text] = commands as eventLog.LoggedCommand[];
        expect(open!.cmd).not.toHaveProperty('password');
        expect((passwords as Map<string, string>).get(open!.passwordId!)).toBe('geheim');
        expect(text).toEqual({ seq: 2, cmd: insertText('in it'), sealed: true });
    });

    it('nobody looks for a password that was refused: what was typed since comes back (#445)', async () => {
        await started(false);
        await opened('mistyped', { type: 'ERROR', message: 'OpenDocument: no', kind: 'WrongPassword' });
        await typed('still the old one', 2);
        const { commands, passwords } = await crashed();
        const [refused, text] = commands as eventLog.LoggedCommand[];
        expect(refused).toMatchObject({ seq: 1, cmd: { type: 'OPEN_DOCUMENT', name: 'a.docx' } });
        expect(refused!.passwordId).toBeUndefined();
        expect((passwords as Map<string, string>).size).toBe(0);
        expect(text).toEqual({ seq: 2, cmd: insertText('still the old one') });
    });

    it('a document that is opened while nothing can be stored is copied, not handed over', async () => {
        await started(false);
        const open = async (more: { password?: string } = {}): Promise<unknown[]> => {
            const bytes = new Uint8Array(4);
            void client.dispatch({ type: 'OPEN_DOCUMENT', format: 'docx', bytes, ...more } as Command, [
                bytes.buffer,
            ]);
            return worker().transfers.at(-1)!;
        };
        expect(await open()).toHaveLength(1);
        const evt = { type: 'CHECKPOINT_STATE', ok: true, failures: 1, journal_failing: false };
        worker().onmessage?.({ data: { evt } });
        expect(await open()).toHaveLength(0);
        expect(await open({ password: 'geheim' }), 'the page knows it (#445)').toHaveLength(0);
        worker().onmessage?.({ data: { evt: { ...evt, failures: 0 } } });
        expect(await open()).toHaveLength(1);
    });

    it('a picture a command brings is copied too, whichever command it is', async () => {
        await started(true);
        for (const type of ['INSERT_IMAGE', 'SET_PICTURE_WATERMARK', 'REPLACE_PICTURE']) {
            const image = { bytes: new Uint8Array(4), mime: 'image/png', width: 1, height: 1 };
            void client.dispatch({ type, image } as unknown as Command, [image.bytes.buffer]);
            expect(worker().transfers.at(-1), type).toHaveLength(0);
        }
    });

    it('the log this session has opened is the one a crash goes on with', async () => {
        const { session } = await started(true);
        await eventLog.openEventLog('doc', session);
        await eventLog.appendCommand(1, insertText('mine'));
        const recover = await crashed();
        expect(recover).toMatchObject({ lastSeq: 1, logComplete: true });
        expect(recover).not.toHaveProperty('log');
    });

    it('unsaved edits nobody could look at are offered once the worker has the log', async () => {
        await unsavedSession('unsaved, unread');
        const unreadable = vi
            .spyOn(eventLog, 'inspectActiveLog')
            .mockRejectedValue(new Error('Internal error opening backing store'));
        const log = await started(false);
        expect(log).toMatchObject({ unread: true });
        expect(client.previousSessions).toEqual([]);
        unreadable.mockRestore();

        /* What the worker does when the browser lets it, and what it says. */
        await eventLog.startLog('doc', log);
        worker().onmessage?.({
            data: { evt: { type: 'CHECKPOINT_STATE', ok: true, failures: 0, journal_failing: false } },
        });
        await vi.waitFor(() => expect(client.previousSessions).toHaveLength(1));
        expect(await activeTexts()).toEqual([]);
    });

    it('Recover waits while the log has not taken the edits of the current document', async () => {
        await unsavedSession('kept');
        await started(false);
        const offer = client.previousSessions[0]!.id;
        const typed = client.dispatch(insertText('only in the worker'));
        worker().reply(worker().sent.at(-1)!.id, {}, { type: 'SELECTION_CHANGED' } as unknown as Event);
        await typed;
        const recovering = client.recoverPreviousSession(offer);
        const live = worker();
        const retire = await posted('RETIRE');
        expect(retire).toMatchObject({ keepUnlogged: true });
        live.onmessage?.({ data: { id: retire.id, ok: false, unlogged: true, error: 'no' } });
        await expect(recovering).rejects.toThrow(/Save your work first/);
        expect(live.terminated, 'the document is still there').toBe(false);
        expect(onCrash).not.toHaveBeenCalled();
    });

    /* Issue #98 - what a reload cannot carry is not said to be kept: then the
       browser asks, as it does before any page with unsaved edits goes. */
    describe('nothing can be stored, and the page is to be loaded anew', () => {
        beforeEach(() => eventLog.appendCommand(1, insertText('of another session')));
        const stays = (): void => {
            expect(client.hasUnsavedChanges, 'the browser asks').toBe(true);
        };

        it('by a running engine: it goes on', async () => {
            await started(false);
            await typed('of this one', 1);
            const live = worker();
            const prepared = client.prepareCarryOver();
            const retire = await posted('RETIRE');
            expect(retire).toMatchObject({ keepUnlogged: true });
            live.onmessage?.({ data: { id: retire.id, ok: false, unlogged: true, error: 'no' } });
            await prepared;
            stays();
            expect(live.terminated).toBe(false);
            expect(onCrash).not.toHaveBeenCalled();
        });

        it('by one that hangs: the next one comes when the page has stayed', async () => {
            vi.stubGlobal('addEventListener', () => undefined);
            vi.stubGlobal('removeEventListener', () => undefined);
            await started(false);
            await typed('of this one', 1);
            vi.useFakeTimers({ toFake: ['setTimeout', 'clearTimeout'] });
            const prepared = client.prepareCarryOver();
            await vi.advanceTimersByTimeAsync(3_000);
            await prepared;
            stays();
            expect(onCrash).not.toHaveBeenCalled();
            await vi.advanceTimersByTimeAsync(20_000);
            vi.useRealTimers();
            expect(onCrash).toHaveBeenCalledExactlyOnceWith('engine-reload');
            void client.recover(canvas());
            expect((await posted('RECOVER')).commands).toEqual([
                { seq: 1, cmd: insertText('of this one') },
            ]);
        });

        it('while the next engine is coming up', async () => {
            await started(false);
            await typed('of this one', 1);
            await crashed();
            await client.prepareCarryOver();
            stays();
        });

        it('a document whose bytes only the dead engine had', async () => {
            const { session } = await started(true);
            await eventLog.openEventLog('doc', session);
            const bytes = new Uint8Array(4);
            const open = { type: 'OPEN_DOCUMENT', format: 'docx', bytes } as Command;
            const opened = client.dispatch(open, [bytes.buffer]);
            const loaded = { type: 'DOCUMENT_LOADED' } as unknown as Event;
            worker().reply(worker().sent.at(-1)!.id, { row: 1 }, loaded);
            await opened;
            await typed('and typed in it', 2);
            await crashed();
            await client.prepareCarryOver();
            stays();
        });
    });

    it('Recover does not give up a document that is stored nowhere, whatever the engine does', async () => {
        await unsavedSession('kept');
        await started(false);
        await typed('only here', 1);
        await eventLog.openEventLog('doc', 'of-somebody-else');
        const offer = client.previousSessions[0]!.id;
        vi.useFakeTimers({ toFake: ['setTimeout', 'clearTimeout'] });
        const recovering = client.recoverPreviousSession(offer);
        const refused = expect(recovering).rejects.toThrow(/Save your work first/);
        await vi.advanceTimersByTimeAsync(60_000);
        vi.useRealTimers();
        await vi.waitFor(() => expect(onCrash).toHaveBeenCalledExactlyOnceWith('engine-reload'));
        void client.recover(canvas());
        const recover = await posted('RECOVER');
        expect(recover.commands).toEqual([{ seq: 1, cmd: insertText('only here') }]);
        worker().reply(recover.id, {}, recoveredEvt());
        await refused;
        expect(client.previousSessions.map((s) => s.id)).toContain(offer);
    });

    it('a reload that carries the document does not take up another session', async () => {
        await eventLog.appendCommand(1, insertText('of another session'));
        await started(false);
        await typed('of this one', 1);
        const prepared = client.prepareCarryOver();
        worker().reply((await posted('RETIRE')).id);
        await prepared;
        expect(await activeTexts(), 'row 1 is still its own').toEqual(['of another session']);
        FakeWorker.instances = [];
        client = new EngineClient('doc', onCrash);
        void client.init(canvas());
        await posted('INIT');
        expect(FakeWorker.instances.some((w) => w.byType('RECOVER'))).toBe(false);
    });
});
