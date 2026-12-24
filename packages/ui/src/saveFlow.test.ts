import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import type { Event, FileSave, SaveNote } from '@nge/core';
import type { FileConflict } from './fileConflict';
import { versionOfBytes } from './fileVersion';
import { createSaveFlow, SLOW_SAVE_MS, type DiskFile, type SaveOutcome } from './saveFlow';

/* Issues #895 / #1022 - a save is done when the file is on the disk. The file
 * is a fake; what the browser does to it is what the API's errors are named
 * after. */

const failure = (name: string) => Object.assign(new Error(name), { name });
const text = (bytes: Uint8Array) => new TextDecoder().decode(bytes);
const bytes = (text: string) => new TextEncoder().encode(text);

interface Disk {
    /** What is in the file. */
    content: string;
    /** Every content this window gave it, in order. */
    history: string[];
    aborted: number;
    /** Its time stamp; none: the file is gone. */
    stamp: number | undefined;
}

/** A file on a disk that answers as told. A write takes until `hold` settles. */
function fakeFile(
    name: string,
    over: {
        permission?: PermissionState;
        asked?: PermissionState;
        open?: Error;
        write?: Error;
        close?: Error;
        hold?: () => Promise<void>;
    } = {},
): DiskFile & { disk: Disk; request: ReturnType<typeof vi.fn> } {
    const disk: Disk = {
        content: 'what was there',
        history: [],
        aborted: 0,
        stamp: Date.now() - 60_000,
    };
    const request = vi.fn(async () => over.asked ?? 'granted');
    return {
        /* The browser's own handle has one: it must not be taken for an outcome. */
        ...({ kind: 'file' } as object),
        name,
        disk,
        request,
        queryPermission: async () => over.permission ?? 'granted',
        requestPermission: request,
        getFile: async () => {
            const { content, stamp } = disk;
            if (stamp === undefined) throw failure('NotFoundError');
            return {
                size: bytes(content).length,
                lastModified: stamp,
                arrayBuffer: async () => {
                    if (disk.stamp !== stamp) throw failure('NotReadableError');
                    return bytes(content).buffer as ArrayBuffer;
                },
            };
        },
        createWritable: async () => {
            if (over.open) throw over.open;
            let pending = '';
            return {
                write: async (data) => {
                    await over.hold?.();
                    if (over.write) throw over.write;
                    pending += text(data as Uint8Array);
                },
                close: async () => {
                    if (over.close) throw over.close;
                    disk.content = pending;
                    disk.stamp = Date.now();
                    disk.history.push(pending);
                },
                abort: async () => {
                    disk.aborted++;
                },
            };
        },
    };
}

/** A document that is typed into, an engine that saves it, and the unsaved mark. */
function rig(over: { pickers?: boolean; place?: () => Promise<DiskFile> } = {}) {
    const doc = { text: 'one', unsaved: true };
    const downloads: string[] = [];
    /** What each download was to be called, when it says so. */
    const calledFor: (string | undefined)[] = [];
    let answer: (() => Promise<void>) | undefined;
    let refuse: Event | undefined;
    const place = vi.fn(over.place ?? (() => Promise.reject(failure('AbortError'))));
    const slow = vi.fn();
    const names: string[] = [];
    const held: (string | undefined)[] = [];
    const questions: FileConflict[] = [];
    let conflict: FileConflict | undefined;
    const forFile = vi.fn(async (_name: string): Promise<FileSave> => {
        const saved = doc.text;
        const evt =
            refuse ??
            ({ type: 'DOCUMENT_SAVED', bytes: new TextEncoder().encode(saved) } as Event);
        await answer?.();
        return { evt, written: () => (doc.unsaved = doc.text !== saved) };
    });
    const flow = createSaveFlow({
        forFile,
        ...(over.pickers === false ? {} : { askPlace: place }),
        download: async (name) => {
            calledFor.push(name);
            const evt = refuse ?? ({ type: 'DOCUMENT_SAVED', bytes: new Uint8Array(4) } as Event);
            if (evt.type === 'DOCUMENT_SAVED') {
                downloads.push(doc.text);
                doc.unsaved = false;
            }
            return evt;
        },
        suggestedName: () => 'Report.docx',
        onFile: (name) => names.push(name),
        onHold: (file) => held.push(file?.name),
        onSlow: slow,
        onConflict: (question) => {
            conflict = question;
            if (question) questions.push(question);
        },
    });
    return {
        doc,
        /** The questions about a changed file so far, and the open one. */
        questions,
        conflict: () => conflict,
        downloads,
        calledFor,
        names,
        held,
        place,
        slow,
        forFile,
        flow,
        type: (more: string) => {
            doc.text += more;
            doc.unsaved = true;
        },
        engineTakes: (until: () => Promise<void>) => (answer = until),
        engineRefuses: (evt: Event) => (refuse = evt),
    };
}

const why = (o: SaveOutcome) => (o.kind === 'not-saved' ? o.why : `saved ${o.file ?? 'nowhere'}`);

describe('Save into the file the document came from', () => {
    it('writes the document back, asks for no place, and only then counts as saved', async () => {
        let landed!: () => void;
        const file = fakeFile('Report.docx', { hold: () => new Promise((r) => (landed = r)) });
        const r = rig();
        r.flow.replaced(file);
        const save = r.flow.save();
        await vi.waitFor(() => expect(landed).toBeDefined());
        expect(r.doc.unsaved, 'the engine has answered, the file is not there yet').toBe(true);
        expect(file.disk.content).toBe('what was there');
        landed();
        expect(await save).toEqual({ kind: 'saved', file: 'Report.docx', repaired: false });
        expect(file.disk.content).toBe('one');
        expect(r.doc.unsaved).toBe(false);
        expect(r.place).not.toHaveBeenCalled();
        expect(r.downloads).toEqual([]);
    });

    it('asks the browser before it asks the engine', async () => {
        const file = fakeFile('Report.docx', { permission: 'prompt', asked: 'granted' });
        const r = rig();
        r.flow.replaced(file);
        file.request.mockImplementation(async () => {
            expect(r.forFile, 'the click is still fresh').not.toHaveBeenCalled();
            return 'granted' as const;
        });
        expect((await r.flow.save()).kind).toBe('saved');
        expect(file.request).toHaveBeenCalledTimes(1);
    });

    it('holds the bytes the engine answered, also when the user types on', async () => {
        const file = fakeFile('Report.docx');
        const r = rig();
        r.flow.replaced(file);
        r.engineTakes(async () => r.type(' two'));
        expect((await r.flow.save()).kind).toBe('saved');
        expect(file.disk.content).toBe('one');
        expect(r.doc.unsaved, 'the second word is in no file').toBe(true);
    });

    it('is a repair only when the file is not quite the document (#485, #1197)', async () => {
        const r = rig();
        r.flow.replaced(fakeFile('Contract.docx'));
        const saved = (...notes: SaveNote[]) =>
            ({ type: 'DOCUMENT_SAVED', bytes: new Uint8Array(4), notes }) as Event;
        r.engineRefuses(saved({ type: 'SIGNATURE_REMOVED' }, { type: 'MACROS_LEFT_OUT' }));
        expect(await r.flow.save()).toMatchObject({ kind: 'saved', repaired: false });
        r.engineRefuses(saved({ type: 'FORBIDDEN_CHARACTERS_REPLACED', count: 1 }));
        expect(await r.flow.save()).toMatchObject({ kind: 'saved', repaired: true });
    });

    it('keeps the file: the next Save asks nothing', async () => {
        const file = fakeFile('New.docx');
        const r = rig({ place: async () => file });
        await r.flow.save();
        r.type(' two');
        await r.flow.save();
        expect(r.place).toHaveBeenCalledTimes(1);
        expect(r.place).toHaveBeenCalledWith('Report.docx', undefined);
        expect(file.disk.history).toEqual(['one', 'one two']);
    });
});

describe('nothing was saved, and the user is told', () => {
    const outcomes: [string, Parameters<typeof fakeFile>[1], RegExp][] = [
        ['the browser is not allowed to', { permission: 'prompt', asked: 'denied' }, /may not change it/],
        ['the permission is gone at the write', { open: failure('NotAllowedError') }, /may not change it/],
        ['the disk is full', { write: failure('QuotaExceededError') }, /the disk is full/],
        ['the disk is full at the end', { close: failure('QuotaExceededError') }, /the disk is full/],
        ['the file is gone', { open: failure('NotFoundError') }, /is gone/],
        ['another program has the file', { close: failure('NoModificationAllowedError') }, /another program/],
        ['anything else', { write: new Error('?') }, /could not be saved\. Try again/],
    ];
    for (const [when, over, says] of outcomes) {
        it(`${when}: the file is as it was, the document unsaved`, async () => {
            const file = fakeFile('Report.docx', over);
            const r = rig();
            r.flow.replaced(file);
            const outcome = await r.flow.save();
            expect(why(outcome)).toMatch(says);
            expect(why(outcome)).toContain('“Report.docx”');
            expect(file.disk.content).toBe('what was there');
            expect(r.doc.unsaved).toBe(true);
            expect(r.downloads, 'and no copy is dropped somewhere else').toEqual([]);
        });
    }

    it('the box is cancelled', async () => {
        const r = rig();
        expect(why(await r.flow.save())).toBe(
            'The document is not saved: you chose no place for it.',
        );
        expect(r.forFile).not.toHaveBeenCalled();
        expect(r.doc.unsaved).toBe(true);
    });

    it('the engine refuses', async () => {
        const file = fakeFile('Report.docx');
        const r = rig();
        r.flow.replaced(file);
        r.engineRefuses({ type: 'ERROR', message: 'SaveDocument: too large' } as Event);
        expect(why(await r.flow.save())).toBe('The document could not be saved: too large');
        expect(file.disk.history).toEqual([]);
    });

    it('the editor restarts', async () => {
        const file = fakeFile('Report.docx');
        const r = rig();
        r.flow.replaced(file);
        r.forFile.mockRejectedValueOnce(new Error('worker trapped'));
        expect(why(await r.flow.save())).toMatch(/the editor restarted/);
        expect(file.disk.history).toEqual([]);
    });

    it('an unfinished write is taken back', async () => {
        const file = fakeFile('Report.docx', { write: failure('QuotaExceededError') });
        const r = rig();
        r.flow.replaced(file);
        await r.flow.save();
        expect(file.disk.aborted).toBe(1);
    });

    it('a file that is gone is not tried again: the next Save asks for a place', async () => {
        const next = fakeFile('Report 2.docx');
        const r = rig({ place: async () => next });
        r.flow.replaced(fakeFile('Report.docx', { open: failure('NotFoundError') }));
        await r.flow.save();
        expect(r.place).not.toHaveBeenCalled();
        expect((await r.flow.save()).kind).toBe('saved');
        expect(next.disk.content).toBe('one');
    });
});

describe('Save as', () => {
    it('goes to the chosen file, and Save stays with it', async () => {
        const first = fakeFile('Report.docx');
        const copy = fakeFile('Copy.docx');
        const r = rig({ place: async () => copy });
        r.flow.replaced(first);
        expect(await r.flow.saveAs()).toMatchObject({ kind: 'saved', file: 'Copy.docx' });
        expect(r.names, 'the window says which file it shows').toEqual(['Copy.docx']);
        r.type(' two');
        await r.flow.save();
        expect(copy.disk.history).toEqual(['one', 'one two']);
        expect(first.disk.history).toEqual([]);
        expect(r.held.slice(0, 2), 'the other tabs are told which file is open here').toEqual([
            'Report.docx',
            'Copy.docx',
        ]);
        r.flow.replaced();
        expect(r.held.at(-1)).toBeUndefined();
    });

    it('of a template: the engine is asked for what the file is (#1193)', async () => {
        const r = rig({ place: async () => fakeFile('Letter.docx') });
        r.flow.replaced(fakeFile('Letter.dotx'));
        await r.flow.save();
        await r.flow.saveAs();
        await r.flow.save();
        expect(r.forFile.mock.calls).toEqual([['Letter.dotx'], ['Letter.docx'], ['Letter.docx']]);
    });

    it('that does not work leaves the document with its own file', async () => {
        const first = fakeFile('Report.docx');
        const r = rig({
            place: async () => fakeFile('Copy.docx', { write: failure('QuotaExceededError') }),
        });
        r.flow.replaced(first);
        expect(why(await r.flow.saveAs())).toContain('“Copy.docx” could not be saved');
        expect(r.names).toEqual([]);
        expect((await r.flow.save()).kind).toBe('saved');
        expect(first.disk.content).toBe('one');
    });
});

describe('two saves at once', () => {
    /** A file whose first write waits. */
    function slowFile() {
        const waits: (() => void)[] = [];
        let first = true;
        const file = fakeFile('Report.docx', {
            hold: () => {
                if (!first) return Promise.resolve();
                first = false;
                return new Promise((done) => waits.push(done));
            },
        });
        return { file, waits };
    }

    it('Ctrl+S twice in one go is one save', async () => {
        const file = fakeFile('Report.docx');
        const r = rig();
        r.flow.replaced(file);
        const both = await Promise.all([r.flow.save(), r.flow.save()]);
        expect(both.map((o) => o.kind)).toEqual(['saved', 'saved']);
        expect(file.disk.history).toEqual(['one']);
    });

    it('one asked for during a write goes behind it, with what was typed meanwhile', async () => {
        const { file, waits } = slowFile();
        const r = rig();
        r.flow.replaced(file);
        const first = r.flow.save();
        await vi.waitFor(() => expect(waits).toHaveLength(1));
        r.type(' two');
        const second = r.flow.save();
        r.type(' three');
        const third = r.flow.save();
        waits[0]!();
        expect((await first).kind).toBe('saved');
        expect((await second).kind).toBe('saved');
        expect((await third).kind).toBe('saved');
        expect(file.disk.history, 'never two writers on one file').toEqual([
            'one',
            'one two three',
        ]);
        expect(r.doc.unsaved).toBe(false);
    });

    it('two on a document without a file ask once', async () => {
        const file = fakeFile('New.docx');
        const r = rig({ place: async () => file });
        await Promise.all([r.flow.save(), r.flow.save()]);
        expect(r.place).toHaveBeenCalledTimes(1);
        expect(file.disk.history).toEqual(['one']);
    });
});

describe('a save belongs to the document it was asked for', () => {
    it('one that waits for the permission does not write the next document', async () => {
        const file = fakeFile('Report.docx', { permission: 'prompt' });
        const r = rig();
        r.flow.replaced(file);
        file.request.mockImplementation(async () => {
            r.flow.replaced(fakeFile('Other.docx'));
            r.doc.text = 'the other document';
            return 'granted' as const;
        });
        expect(why(await r.flow.save())).toMatch(/another one was opened/);
        expect(file.disk.history).toEqual([]);
    });

    it('nor does one whose answer comes after the other document', async () => {
        const file = fakeFile('Report.docx');
        const r = rig();
        r.flow.replaced(file);
        r.engineTakes(async () => r.flow.replaced());
        expect(why(await r.flow.save())).toMatch(/another one was opened/);
        expect(file.disk.history).toEqual([]);
    });

    it('one that was handed out in time is written, and names nothing in the next document', async () => {
        let landed!: () => void;
        const file = fakeFile('Report.docx', { hold: () => new Promise((r) => (landed = r)) });
        const r = rig({ place: async () => file });
        const save = r.flow.save();
        await vi.waitFor(() => expect(landed).toBeDefined());
        r.flow.replaced();
        landed();
        expect((await save).kind).toBe('saved');
        expect(file.disk.content).toBe('one');
        expect(r.names).toEqual([]);
        void r.flow.save();
        expect(r.place, 'the next document asks for its own place').toHaveBeenCalledTimes(2);
    });

    it('a new document has no file of its own', async () => {
        const file = fakeFile('Report.docx');
        const r = rig();
        r.flow.replaced(file);
        r.flow.replaced();
        await r.flow.save();
        expect(r.place, 'it asks').toHaveBeenCalledTimes(1);
        expect(file.disk.history).toEqual([]);
    });
});

describe('a file that somebody else changed (#1058)', () => {
    /** A document that was opened from `file`. */
    function opened(over: Parameters<typeof fakeFile>[1] = {}, rigged: Parameters<typeof rig>[0] = {}) {
        const file = fakeFile('Report.docx', over);
        const r = rig(rigged);
        r.flow.replaced(file, versionOfBytes(bytes(file.disk.content), file.disk.stamp));
        const changed = (content: string) => Object.assign(file.disk, { content, stamp: Date.now() });
        /** Save, up to the question. */
        const asked = async () => {
            const before = r.questions.length;
            const outcome = r.flow.save();
            await vi.waitFor(() => expect(r.questions.length).toBe(before + 1));
            return { outcome };
        };
        return { ...r, file, changed, asked };
    }

    it('nobody did: no question, however often', async () => {
        const r = opened();
        for (const more of [' two', ' three', ' four']) {
            expect((await r.flow.save()).kind).toBe('saved');
            r.type(more);
        }
        /* A sync client that only touches it. */
        r.file.disk.stamp = Date.now() + 5000;
        expect((await r.flow.save()).kind).toBe('saved');
        expect(r.questions).toEqual([]);
        expect(r.file.disk.history).toHaveLength(4);
    });

    it('asks before anything is written; Cancel leaves the file and the document alone', async () => {
        const r = opened();
        r.changed('from Word');
        const { outcome } = await r.asked();
        expect(r.conflict()?.name).toBe('Report.docx');
        expect(r.forFile, 'nor is the engine asked').not.toHaveBeenCalled();
        r.flow.answer('cancel');
        expect(await outcome).toEqual({
            kind: 'not-saved',
            why: 'The document is not saved: “Report.docx” stays as it was changed elsewhere.',
            elsewhere: true,
        });
        expect(r.conflict(), 'the question is closed').toBeUndefined();
        expect(r.file.disk.content).toBe('from Word');
        expect(r.doc.unsaved).toBe(true);
    });

    it('Replace writes, and the same change is not asked about again', async () => {
        const r = opened();
        r.changed('from Word');
        const { outcome } = await r.asked();
        r.flow.answer('replace');
        expect((await outcome).kind).toBe('saved');
        expect(r.file.disk.content).toBe('one');
        r.type(' two');
        await Promise.all([r.flow.save(), r.flow.save()]);
        expect(r.file.disk.content).toBe('one two');
        expect(r.questions).toHaveLength(1);
    });

    it('Replace is about the version that was there, also when the write fails', async () => {
        const over: { close?: Error } = { close: failure('QuotaExceededError') };
        const r = opened(over);
        r.changed('from Word');
        const { outcome } = await r.asked();
        r.flow.answer('replace');
        expect(why(await outcome)).toMatch(/the disk is full/);
        expect(r.file.disk.content).toBe('from Word');
        expect(why(await r.flow.save()), 'tried again without a question').toMatch(/disk is full/);
        expect(r.questions).toHaveLength(1);

        r.changed('from Word, once more');
        delete over.close;
        const again = await r.asked();
        r.flow.answer('cancel');
        expect((await again.outcome).kind).toBe('not-saved');
        expect(r.file.disk.content).toBe('from Word, once more');
    });

    it('a copy goes beside it and is the document’s file from then on', async () => {
        const copy = fakeFile('Report (2).docx');
        const r = opened({}, { place: async () => copy });
        r.changed('from Word');
        const { outcome } = await r.asked();
        r.flow.answer('copy');
        expect(await outcome).toMatchObject({ kind: 'saved', file: 'Report (2).docx' });
        expect(r.place).toHaveBeenCalledWith('Report (2).docx', r.file);
        r.type(' two');
        await r.flow.save();
        expect(copy.disk.history).toEqual(['one', 'one two']);
        expect(r.file.disk.content).toBe('from Word');
        expect(r.questions).toHaveLength(1);
    });

    it('a file that is gone is asked about too, once', async () => {
        const over: { open?: Error } = { open: failure('QuotaExceededError') };
        const r = opened(over);
        r.file.disk.stamp = undefined;
        const { outcome } = await r.asked();
        expect(r.conflict()?.now).toBe('gone');
        r.flow.answer('replace');
        expect((await outcome).kind).toBe('not-saved');
        delete over.open;
        expect((await r.flow.save()).kind, 'the answer still holds').toBe('saved');
        expect(r.questions).toHaveLength(1);
        expect(r.file.disk.content).toBe('one');
    });

    it('a change that comes while the engine is at work is not replaced either', async () => {
        const r = opened();
        r.engineTakes(async () => void r.changed('from Word'));
        expect(why(await r.flow.save())).toMatch(/changed elsewhere just now/);
        expect(r.file.disk).toMatchObject({ content: 'from Word', history: [], aborted: 1 });
        expect(r.doc.unsaved).toBe(true);
        r.engineTakes(() => Promise.resolve());
        const { outcome } = await r.asked();
        r.flow.answer('replace');
        expect((await outcome).kind).toBe('saved');
    });

    it('our own write is no change, not even while this window still takes note of it', async () => {
        const r = opened();
        const look = r.file.getFile!;
        let noted: (() => void) | undefined;
        /* The first look behind the write: the file is ours already. */
        r.file.getFile = async () => {
            const wait = r.file.disk.history.length === 1 && noted === undefined;
            if (wait) await new Promise<void>((done) => (noted = done));
            return look();
        };
        const first = r.flow.save();
        await vi.waitFor(() => expect(noted).toBeDefined());
        r.type(' two');
        const second = r.flow.save();
        await new Promise((soon) => setTimeout(soon, 20));
        expect(r.questions).toEqual([]);
        noted!();
        expect((await Promise.all([first, second])).map((o) => o.kind)).toEqual(['saved', 'saved']);
        expect(r.file.disk.history).toEqual(['one', 'one two']);
        expect(r.questions).toEqual([]);
    });

    it('Ctrl+S while the question is open is the same save', async () => {
        const r = opened();
        r.changed('from Word');
        const { outcome } = await r.asked();
        const again = r.flow.save();
        r.flow.answer('replace');
        expect((await Promise.all([outcome, again])).map((o) => o.kind)).toEqual(['saved', 'saved']);
        expect(r.questions).toHaveLength(1);
        expect(r.file.disk.history).toEqual(['one']);
    });

    it('another document closes the question', async () => {
        const r = opened();
        r.changed('from Word');
        const { outcome } = await r.asked();
        r.flow.replaced();
        expect(r.conflict()).toBeUndefined();
        expect(why(await outcome)).toMatch(/another one was opened/);
        expect(r.file.disk.content).toBe('from Word');
    });

    it('a file the browser will not show is not written', async () => {
        const r = opened();
        r.file.getFile = () => Promise.reject(failure('NotAllowedError'));
        expect(why(await r.flow.save())).toMatch(/may not change it/);
        expect(r.file.disk.history).toEqual([]);
    });
});

describe('a file that could not be read as it is (#1209)', () => {
    const half = (now: 'in-part' | 'nothing' = 'nothing') => {
        const file = fakeFile('Report.docx');
        const copy = fakeFile('Report (2).docx');
        const page = rig({ place: async () => copy });
        page.flow.replacedInPart({ name: file.name, now, beside: file });
        return { file, copy, ...page };
    };

    it.each(['in-part', 'nothing'] as const)('%s: the first Save says why, before the box', async (now) => {
        const { flow, conflict, place, forFile, file } = half(now);
        const saved = flow.save();
        await vi.waitFor(() => expect(conflict()).toMatchObject({ name: 'Report.docx', now }));
        expect(place).not.toHaveBeenCalled();
        expect(forFile).not.toHaveBeenCalled();
        flow.answer('copy');
        expect(await saved).toEqual({ kind: 'saved', file: 'Report (2).docx', repaired: false });
        expect(conflict()).toBeUndefined();
        expect(place, 'another name, in the same folder').toHaveBeenCalledWith('Report (2).docx', file);
        expect(file.disk.history, 'the file is never written').toEqual([]);
    });

    it('the new file is the document’s own: no question any more', async () => {
        const { flow, questions, copy, type, place } = half();
        const saved = flow.save();
        await vi.waitFor(() => expect(questions).toHaveLength(1));
        flow.answer('copy');
        await saved;
        type(' two');
        expect(await flow.save()).toMatchObject({ kind: 'saved', file: 'Report (2).docx' });
        expect(copy.disk.history).toEqual(['one', 'one two']);
        expect(questions).toHaveLength(1);
        expect(place).toHaveBeenCalledTimes(1);
    });

    it('Cancel saves nothing, and the next Save asks again', async () => {
        const { flow, questions, doc, place } = half();
        for (const asked of [1, 2]) {
            const saved = flow.save();
            await vi.waitFor(() => expect(questions).toHaveLength(asked));
            flow.answer('cancel');
            expect(await saved).toEqual({
                kind: 'not-saved',
                why: 'The document is not saved, and “Report.docx” is as it was.',
                elsewhere: true,
            });
        }
        expect(doc.unsaved).toBe(true);
        expect(place).not.toHaveBeenCalled();
    });

    it('Save as goes to the box at once, with another name', async () => {
        const { flow, questions, place, file } = half();
        await flow.saveAs();
        expect(questions).toEqual([]);
        expect(place).toHaveBeenCalledWith('Report (2).docx', file);
    });

    it('a crash that lost something forgets the file, not what it was', async () => {
        const { flow, questions } = half();
        flow.forgetFile();
        const saved = flow.save();
        await vi.waitFor(() => expect(questions).toHaveLength(1));
        flow.answer('cancel');
        await saved;
        /* A document that was all there has nothing to say. */
        const { flow: other, questions: none, place } = rig();
        other.replaced(fakeFile('Whole.docx'));
        other.forgetFile();
        await other.save();
        expect(none).toEqual([]);
        expect(place).toHaveBeenCalledWith('Report.docx', undefined);
    });

    it('another document closes the question and knows nothing of the file', async () => {
        const { flow, questions, conflict, place } = half();
        const saved = flow.save();
        await vi.waitFor(() => expect(questions).toHaveLength(1));
        flow.replaced();
        expect(conflict()).toBeUndefined();
        expect(await saved).toMatchObject({ kind: 'not-saved' });
        await flow.save();
        expect(questions).toHaveLength(1);
        expect(place).toHaveBeenCalledWith('Report.docx', undefined);
    });

    it('where there are no boxes, the download has another name, once asked', async () => {
        const { flow, questions, calledFor } = rig({ pickers: false });
        flow.replacedInPart({ name: 'REPORT.docx', now: 'in-part' });
        const saved = flow.save();
        await vi.waitFor(() => expect(questions).toHaveLength(1));
        expect(calledFor).toEqual([]);
        flow.answer('copy');
        expect(await saved).toEqual({ kind: 'saved', repaired: false });
        await flow.save();
        expect(calledFor).toEqual(['Report (2).docx', undefined]);
        expect(questions).toHaveLength(1);
    });
});

describe('a browser without the boxes', () => {
    it('makes a download, for Save as too', async () => {
        const r = rig({ pickers: false });
        expect(await r.flow.save()).toEqual({ kind: 'saved', repaired: false });
        expect(await r.flow.saveAs()).toEqual({ kind: 'saved', repaired: false });
        expect(r.downloads).toEqual(['one', 'one']);
        expect(r.names).toEqual([]);
    });

    it('a page that may not show them does the same', async () => {
        const r = rig({ place: () => Promise.reject(failure('SecurityError')) });
        expect((await r.flow.save()).kind).toBe('saved');
        expect(r.downloads).toEqual(['one']);
    });
});

describe('a slow write', () => {
    beforeEach(() => vi.useFakeTimers());
    afterEach(() => vi.useRealTimers());

    it('says which file it is about, a quick one nothing', async () => {
        const quick = rig();
        quick.flow.replaced(fakeFile('Report.docx'));
        await quick.flow.save();
        await vi.advanceTimersByTimeAsync(SLOW_SAVE_MS * 2);
        expect(quick.slow).not.toHaveBeenCalledWith('Report.docx');

        let landed!: () => void;
        const r = rig();
        r.flow.replaced(
            fakeFile('Report.docx', { hold: () => new Promise((done) => (landed = done)) }),
        );
        const save = r.flow.save();
        await vi.advanceTimersByTimeAsync(SLOW_SAVE_MS);
        expect(r.slow).toHaveBeenLastCalledWith('Report.docx');
        landed();
        await save;
        expect(r.slow).toHaveBeenLastCalledWith(undefined);
    });
});
