/* Issue #1022 - a document that was only ever downloaded is set aside before
 * another one takes its place: the archive ring's part, and the client's
 * against a scripted worker. */
import 'fake-indexeddb/auto';
import { beforeEach, describe, expect, it, vi } from 'vitest';
import type { Command, Event } from '../../../crates/engine-wasm/pkg/engine_wasm.js';

vi.mock('./tab-session', () => ({
    claimTabSession: async () => ({ token: 't', db: 'engine-log', sweptArchives: 0 }),
    keepSweeping: () => ({ look: async () => undefined, stop: () => undefined }),
    makeRoom: async () => undefined,
    waitingSessions: async () => 0,
}));

import { EngineClient } from './engine-client';
import * as log from './event-log';

const typed = (text: string) => ({ type: 'INSERT_TEXT', text }) as Command;
const evt = (type: string, extra: object = {}) => ({ type, ...extra }) as unknown as Event;

/** A session in the active log. */
async function session(text: string): Promise<void> {
    await log.openEventLog('doc');
    await log.appendCommand(1, typed(text));
}
/** The entries that wait. */
async function waiting(): Promise<{ id: string; replaced: boolean }[]> {
    return (await log.listArchive()).map((e) => ({ id: e.id, replaced: e.replaced === true }));
}

beforeEach(async () => {
    await log.openEventLog('doc');
    for (const e of await log.listArchive()) await log.discardArchive(e.id);
});

describe('the archive ring', () => {
    it('keeps one replaced document, the latest', async () => {
        await session('one');
        await log.archiveLog(undefined, { replaced: true });
        await session('two');
        const two = await log.archiveLog(undefined, { replaced: true });
        expect(await waiting()).toEqual([{ id: two, replaced: true }]);
    });

    it('gives it up before any session with unsaved edits', async () => {
        await session('downloaded');
        const downloaded = await log.archiveLog(undefined, { replaced: true });
        const unsaved: string[] = [];
        for (const text of ['a', 'b', 'c']) {
            await session(text);
            unsaved.push(await log.archiveLog());
        }
        const ids = (await waiting()).map((e) => e.id);
        expect(ids.sort()).toEqual(unsaved.sort());
        expect(ids).not.toContain(downloaded);
        /* Issue #653 - nor does the next one push any of them out. */
        await session('downloaded too');
        await log.archiveLog(undefined, { replaced: true });
        expect((await waiting()).map((e) => e.id).sort()).toEqual(ids);
    });

    it('comes back as a document with unsaved changes', async () => {
        await session('downloaded');
        await log.writeCleanMarker(true);
        const id = await log.archiveLog(undefined, { replaced: true });
        await session('the next one');
        expect(await log.restoreArchive(id)).toBe(true);
        expect((await log.loadRecoveryLog()).commands.map((c) => c.cmd)).toEqual([typed('downloaded')]);
        expect(await log.loadCleanMarker(), 'nobody knows of a file that holds it').toBe(false);
        expect(await waiting()).toEqual([]);
    });
});

class FakeWorker {
    static instances: FakeWorker[] = [];
    onmessage: ((ev: { data: unknown }) => void) | null = null;
    sent: { id: number; type?: string; cmd?: Command }[] = [];
    constructor() {
        FakeWorker.instances.push(this);
    }
    postMessage(msg: (typeof this.sent)[number]): void {
        this.sent.push(msg);
    }
    terminate(): void {}
    answer(extra: object): void {
        this.onmessage?.({ data: { id: this.sent.at(-1)!.id, ok: true, ...extra } });
    }
}

describe('EngineClient.setSessionAside', () => {
    let client: EngineClient;
    const worker = () => FakeWorker.instances.at(-1)!;
    const run = async (cmd: Command, reply: Event, documentChanged: boolean) => {
        const done = client.dispatch(cmd);
        worker().answer({ evt: reply, documentChanged });
        await done;
    };
    const type = () => run(typed('a'), evt('SELECTION_CHANGED'), true);
    /** File > Save in a browser that can only download. */
    const download = () =>
        run({ type: 'SAVE_DOCUMENT', format: 'docx' } as Command, evt('DOCUMENT_SAVED'), false);
    /** What the worker does behind every command sent so far. */
    const setAside = async (text = 'downloaded') => {
        const asked = client.setSessionAside();
        expect(worker().sent.at(-1)?.type).toBe('SET_ASIDE');
        await session(text);
        worker().answer({ aside: await log.archiveLog(undefined, { replaced: true }) });
        return (await asked)!;
    };

    beforeEach(async () => {
        FakeWorker.instances = [];
        vi.stubGlobal('Worker', FakeWorker);
        vi.spyOn(console, 'warn').mockImplementation(() => undefined);
        client = new EngineClient('doc', () => {});
        client.subscribe((e) => {
            if (e.type === 'DOCUMENT_SAVED') client.savedAsDownload();
        });
        await type();
    });

    it('a document that was downloaded is kept, and offered once it is replaced', async () => {
        await download();
        const aside = await setAside();
        expect(client.previousSessions, 'it is still in the window').toEqual([]);
        await aside.offer();
        expect(client.previousSessions).toMatchObject([{ replaced: true }]);
    });

    it('is forgotten when the document stays', async () => {
        await download();
        await (await setAside()).drop();
        expect(await waiting()).toEqual([]);
        expect(client.previousSessions).toEqual([]);
    });

    it('is not asked for a document nobody downloaded, or that was given up', async () => {
        expect(await client.setSessionAside(), 'unsaved: "Don’t save" was the answer').toBeUndefined();
        await download();
        await type();
        expect(await client.setSessionAside(), 'edited since').toBeUndefined();
        expect(worker().sent.some((m) => m.type === 'SET_ASIDE')).toBe(false);
    });

    it('a copy that could not be made does not stand in the way', async () => {
        await download();
        const asked = client.setSessionAside();
        worker().onmessage?.({ data: { id: worker().sent.at(-1)!.id, ok: false, error: 'full' } });
        expect(await asked).toBeUndefined();
    });

    it('Dismiss ends the offer; an unsaved session stays for the next boot', async () => {
        await session('unsaved');
        const unsaved = await log.archiveLog();
        await download();
        await (await setAside()).offer();
        expect(client.previousSessions).toHaveLength(2);
        await client.dismissPreviousSessions();
        expect(client.previousSessions.map((s) => s.id)).toEqual([unsaved]);
        expect(await waiting()).toEqual([{ id: unsaved, replaced: false }]);
    });
});
