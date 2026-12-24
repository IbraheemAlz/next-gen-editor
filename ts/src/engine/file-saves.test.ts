/* Issue #895 - a document counts as saved when its FILE is written, not when
 * the engine has answered; issue #1022 - a download counts as saved, with a
 * doubt. The fold the worker and the client share (`clean-state.ts`), then the
 * client against a scripted worker. */
import 'fake-indexeddb/auto';
import { beforeEach, describe, expect, it, vi } from 'vitest';
import type { Command, Event } from '../../../crates/engine-wasm/pkg/engine_wasm.js';
import { foldDownload, foldReply, foldWritten, type CleanMark } from './clean-state';
import { EngineClient } from './engine-client';

const cmd = (type: string, extra: object = {}) => ({ type, ...extra }) as unknown as Command;
const evt = (type: string, extra: object = {}) => ({ type, ...extra }) as unknown as Event;

const TYPE = cmd('INSERT_TEXT', { text: 'a' });
const SAVE = cmd('SAVE_DOCUMENT', { format: 'docx' });
const OPEN = cmd('OPEN_DOCUMENT');
const SAVED = evt('DOCUMENT_SAVED');
const MOVED = evt('SELECTION_CHANGED');
const REFUSED = evt('ERROR');

describe('the mark over a save into a file (#895)', () => {
    /** Typed something, then asked for save `id`. */
    const handedOut = (id: number, from: CleanMark = { clean: false }) =>
        foldReply(from, SAVE, SAVED, false, id);

    it('the engine’s answer is no save yet, the written file is', () => {
        const asked = handedOut(7);
        expect(asked.clean).toBe(false);
        expect(foldWritten(asked, 7).clean).toBe(true);
    });

    it('a document that was edited meanwhile stays unsaved', () => {
        const edited = foldReply(handedOut(7), TYPE, MOVED, true);
        expect(foldWritten(edited, 7).clean).toBe(false);
    });

    it('... and an edit after the write is an edit', () => {
        const written = foldWritten(handedOut(7), 7);
        expect(foldReply(written, TYPE, MOVED, true).clean).toBe(false);
    });

    it('what changed nothing does not count as an edit', () => {
        for (const [c, e, changed] of [
            [TYPE, MOVED, false],
            [TYPE, REFUSED, true],
            [cmd('HIT_TEST'), evt('HIT_RESULT'), false],
        ] as const) {
            expect(foldWritten(foldReply(handedOut(7), c, e, changed), 7).clean).toBe(true);
        }
    });

    it('a field the save itself brought up to date is in its bytes', () => {
        const asked = foldReply({ clean: false }, SAVE, SAVED, true, 7);
        expect(foldWritten(asked, 7).clean).toBe(true);
    });

    it('two saves of one document: either file is the document, an older one is not', () => {
        const both = handedOut(9, handedOut(7));
        expect(foldWritten(both, 7).clean).toBe(true);
        expect(foldWritten(both, 9).clean).toBe(true);
        const edited = handedOut(9, foldReply(handedOut(7), TYPE, MOVED, true));
        expect(foldWritten(edited, 7).clean, 'written late, and out of date').toBe(false);
        expect(foldWritten(edited, 9).clean).toBe(true);
    });

    it('a refused save hands nothing out', () => {
        expect(foldWritten(foldReply({ clean: false }, SAVE, REFUSED, false, 7), 7).clean).toBe(false);
    });

    it('the file of the last document says nothing about the next one', () => {
        const next = foldReply(foldReply(handedOut(7), OPEN, evt('DOCUMENT_LOADED'), true), TYPE, MOVED, true);
        expect(foldWritten(next, 7)).toEqual({ clean: false });
    });

    it('any other save counts when the engine has answered, as before', () => {
        expect(foldReply({ clean: false }, SAVE, SAVED, false)).toEqual({ clean: true });
        expect(foldReply({ clean: false }, cmd('SAVE_DOCUMENT', { format: 'html' }), SAVED, false).clean).toBe(false);
    });
});

describe('the doubt about a download (#1022)', () => {
    const downloaded = foldReply(foldDownload({ clean: false }), SAVE, SAVED, false);

    it('stays with the document until it changes or is in a file', () => {
        expect(downloaded).toEqual({ clean: true, download: true });
        expect(foldReply(downloaded, cmd('HIT_TEST'), evt('HIT_RESULT'), false)).toBe(downloaded);
        expect(foldReply(downloaded, TYPE, MOVED, true)).toEqual({ clean: false });
        expect(foldReply(downloaded, OPEN, evt('DOCUMENT_LOADED'), true)).toEqual({ clean: true });
        const intoFile = foldReply(downloaded, SAVE, SAVED, false, 7);
        expect(foldWritten(intoFile, 7).download).toBeUndefined();
    });

    it('a file that was written before the download settles it as well', () => {
        const file = foldReply({ clean: false }, SAVE, SAVED, false, 7);
        const both = foldReply(foldDownload(file), SAVE, SAVED, false);
        expect(foldWritten(both, 7)).toMatchObject({ clean: true });
        expect(foldWritten(both, 7).download).toBeUndefined();
    });
});

class FakeWorker {
    static instances: FakeWorker[] = [];
    onmessage: ((ev: { data: unknown }) => void) | null = null;
    sent: { id: number; type?: string; cmd?: Command; forFile?: boolean; save?: number }[] = [];
    constructor() {
        FakeWorker.instances.push(this);
    }
    postMessage(msg: (typeof this.sent)[number]): void {
        this.sent.push(msg);
    }
    terminate(): void {}
    /** Answer the last request, as the worker does (it echoes `forFile`). */
    answer(e: Event, documentChanged = false): void {
        const { id, forFile } = this.sent.at(-1)!;
        this.onmessage?.({
            data: { id, ok: true, evt: e, documentChanged, ...(forFile ? { forFile } : {}) },
        });
    }
}

describe('EngineClient.saveForFile', () => {
    let client: EngineClient;
    const worker = () => FakeWorker.instances.at(-1)!;
    const edit = async () => {
        const typed = client.dispatch(TYPE);
        worker().answer(MOVED, true);
        await typed;
    };
    const saveForFile = async () => {
        const save = client.saveForFile();
        worker().answer(evt('DOCUMENT_SAVED', { bytes: new Uint8Array([1]) }));
        return save;
    };

    beforeEach(async () => {
        FakeWorker.instances = [];
        vi.stubGlobal('Worker', FakeWorker);
        vi.spyOn(console, 'error').mockImplementation(() => undefined);
        client = new EngineClient('doc', () => {});
        await edit();
    });

    it('tells the worker, and keeps the document unsaved until the file is written', async () => {
        const save = await saveForFile();
        expect(worker().sent.at(-1)).toMatchObject({ cmd: SAVE, forFile: true });
        const id = worker().sent.at(-1)!.id;
        expect(save.evt).toMatchObject({ bytes: new Uint8Array([1]) });
        expect(client.hasUnsavedChanges).toBe(true);
        save.written();
        expect(client.hasUnsavedChanges).toBe(false);
        /* The log's own marker follows: a reload would lose nothing now. */
        expect(worker().sent.at(-1)).toMatchObject({ type: 'SAVE_WRITTEN', save: id });
    });

    it('an edit during the write stays unsaved', async () => {
        const save = await saveForFile();
        await edit();
        save.written();
        expect(client.hasUnsavedChanges).toBe(true);
    });

    it('its reply is told from a save somebody may download, while it is fanned out', async () => {
        const seen: [string, boolean][] = [];
        client.subscribe((e) => seen.push([e.type, client.isForFile(e)]));
        await saveForFile();
        const plain = client.dispatch(SAVE);
        worker().answer(SAVED);
        await plain;
        expect(seen).toEqual([
            ['DOCUMENT_SAVED', true],
            ['DOCUMENT_SAVED', false],
        ]);
    });

    it('a refusal reaches the caller and marks nothing', async () => {
        const save = client.saveForFile();
        worker().answer(evt('ERROR', { message: 'SaveDocument: no' }));
        expect((await save).evt).toMatchObject({ type: 'ERROR' });
        expect(client.hasUnsavedChanges).toBe(true);
    });

    it('a file written after the editor restarted marks nothing', async () => {
        const save = await saveForFile();
        worker().onmessage?.({ data: { ok: false, trap: true, error: 'unreachable' } });
        const before = FakeWorker.instances.length;
        void client.recover({} as OffscreenCanvas).catch(() => undefined);
        await vi.waitFor(() => expect(FakeWorker.instances.length).toBeGreaterThan(before));
        save.written();
        expect(client.hasUnsavedChanges).toBe(true);
        expect(worker().sent.some((m) => m.type === 'SAVE_WRITTEN')).toBe(false);
    });
});
