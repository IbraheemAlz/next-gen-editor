import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import type { Event, FileSave } from '@nge/core';
import { createSaveFlow, SLOW_SAVE_MS, type DiskFile, type SaveOutcome } from './saveFlow';

/* Issues #895 / #1022 - a save is done when the file is on the disk. The file
 * is a fake; what the browser does to it is what the API's errors are named
 * after. */

const failure = (name: string) => Object.assign(new Error(name), { name });
const text = (bytes: Uint8Array) => new TextDecoder().decode(bytes);

interface Disk {
    /** What is in the file. */
    content: string;
    /** Every content it had, in order. */
    history: string[];
    aborted: number;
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
    const disk: Disk = { content: 'what was there', history: [], aborted: 0 };
    const request = vi.fn(async () => over.asked ?? 'granted');
    return {
        /* The browser's own handle has one: it must not be taken for an outcome. */
        ...({ kind: 'file' } as object),
        name,
        disk,
        request,
        queryPermission: async () => over.permission ?? 'granted',
        requestPermission: request,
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
    let answer: (() => Promise<void>) | undefined;
    let refuse: Event | undefined;
    const place = vi.fn(over.place ?? (() => Promise.reject(failure('AbortError'))));
    const slow = vi.fn();
    const names: string[] = [];
    const forFile = vi.fn(async (): Promise<FileSave> => {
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
        download: async () => {
            const evt = refuse ?? ({ type: 'DOCUMENT_SAVED', bytes: new Uint8Array(4) } as Event);
            if (evt.type === 'DOCUMENT_SAVED') {
                downloads.push(doc.text);
                doc.unsaved = false;
            }
            return evt;
        },
        suggestedName: () => 'Report.docx',
        onFile: (name) => names.push(name),
        onSlow: slow,
    });
    return {
        doc,
        downloads,
        names,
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

    it('keeps the file: the next Save asks nothing', async () => {
        const file = fakeFile('New.docx');
        const r = rig({ place: async () => file });
        await r.flow.save();
        r.type(' two');
        await r.flow.save();
        expect(r.place).toHaveBeenCalledTimes(1);
        expect(r.place).toHaveBeenCalledWith('Report.docx');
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
