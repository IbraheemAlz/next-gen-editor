import { describe, expect, it, vi } from 'vitest';
import {
    droppedFile,
    fileBoxes,
    isOpenable,
    mayWriteBack,
    OPEN_ACCEPT,
    type BoxHost,
} from './fileAccess';

/* Issue #895 - which files a save may write back into, and what the browser is
 * asked for. */

const file = { name: 'Report.docx' } as File;
const handle = (over: object = {}) => ({
    kind: 'file',
    name: 'Report.docx',
    createWritable: () => Promise.reject(new Error('not here')),
    getFile: () => Promise.resolve(file),
    ...over,
});
const bytes = (text: string) => new TextEncoder().encode(text);

describe('fileBoxes', () => {
    it('is empty in a browser that has none', () => {
        expect(fileBoxes({})).toEqual({});
    });

    it('Open asks for one document of the kinds that open, and keeps the file itself', async () => {
        const chosen = handle();
        const show = vi.fn(async () => [chosen]);
        const picked = await fileBoxes({ showOpenFilePicker: show }).askFile!();
        expect(picked).toEqual({ file, onDisk: chosen });
        const [options] = show.mock.calls[0] as unknown as [
            Parameters<NonNullable<BoxHost['showOpenFilePicker']>>[0],
        ];
        expect(options.multiple).toBe(false);
        expect(Object.values(options.types[0]!.accept).flat()).toEqual([
            '.docx',
            '.docm',
            '.dotx',
            '.dotm',
            '.doc',
            '.txt',
            '.html',
            '.htm',
        ]);
    });

    it('Save as proposes a name and only writes Word files, its own kind first (#1193)', async () => {
        const place = handle();
        const show = vi.fn(async () => place);
        const { askPlace } = fileBoxes({ showSaveFilePicker: show });
        const kinds = async (name: string) => {
            expect(await askPlace!(name)).toBe(place);
            const [options] = show.mock.lastCall as unknown as [
                Parameters<NonNullable<BoxHost['showSaveFilePicker']>>[0],
            ];
            expect(options.suggestedName).toBe(name);
            expect(options.excludeAcceptAllOption).toBe(true);
            return options.types.flatMap((t) => Object.values(t.accept)).flat();
        };
        expect(await kinds('Report.docx')).toEqual(['.docx', '.docm', '.dotx', '.dotm']);
        expect(await kinds('Letter.dotx')).toEqual(['.dotx', '.docx', '.docm', '.dotm']);
    });

    it('a cancelled box is the caller’s to hear', async () => {
        const cancelled = Object.assign(new Error(), { name: 'AbortError' });
        const boxes = fileBoxes({ showOpenFilePicker: () => Promise.reject(cancelled) });
        await expect(boxes.askFile!()).rejects.toBe(cancelled);
    });
});

describe('droppedFile', () => {
    const drop = (item: object) =>
        ({ files: [file], items: [{ kind: 'string' }, { kind: 'file', ...item }] }) as unknown as DataTransfer;

    it('takes the file itself along, asked for inside the event', async () => {
        const found = handle();
        const ask = vi.fn(async () => found);
        const dropped = droppedFile(drop({ getAsFileSystemHandle: ask }));
        expect(ask, 'later the browser has forgotten it').toHaveBeenCalledTimes(1);
        expect(await dropped).toEqual({ file, onDisk: found });
    });

    it('is only a copy where the browser gives no more, and for a folder', async () => {
        expect(await droppedFile(drop({}))).toEqual({ file });
        for (const answer of [
            () => Promise.resolve(null),
            () => Promise.reject(new Error('no')),
            () => Promise.resolve(handle({ kind: 'directory' })),
        ]) {
            expect(await droppedFile(drop({ getAsFileSystemHandle: answer }))).toEqual({ file });
        }
    });

    it('is the one asked for, of several', async () => {
        const [first, second] = [handle(), handle()];
        const data = {
            files: [new File([], 'a.png'), file],
            items: [
                { kind: 'file', getAsFileSystemHandle: async () => first },
                { kind: 'string' },
                { kind: 'file', getAsFileSystemHandle: async () => second },
            ],
        } as unknown as DataTransfer;
        expect(await droppedFile(data, 1)).toEqual({ file, onDisk: second });
        expect(droppedFile(data, 2)).toBeUndefined();
    });

    it('is nothing when no file was dropped', () => {
        expect(droppedFile(null)).toBeUndefined();
        expect(droppedFile({ files: [], items: [] } as unknown as DataTransfer)).toBeUndefined();
    });
});

describe('mayWriteBack', () => {
    it('only a Word file, by its name and by what is in it', () => {
        expect(mayWriteBack('Report.docx', bytes('PK\u0003\u0004...'))).toBe(true);
        expect(mayWriteBack('REPORT.DOCX', bytes('PK\u0003\u0004...'))).toBe(true);
        for (const name of ['Letter.dotx', 'Orders.docm', 'Company.dotm']) {
            expect(mayWriteBack(name, bytes('PK\u0003\u0004...')), name).toBe(true);
        }
        /* A `.doc`, a text or web page: the save is a `.docx` and must not take
         * their place. */
        expect(mayWriteBack('Report.doc', bytes('\u00d0\u00cf\u0011\u00e0'))).toBe(false);
        expect(mayWriteBack('Report.doc', bytes('PK\u0003\u0004...'))).toBe(false);
        expect(mayWriteBack('notes.txt', bytes('notes'))).toBe(false);
        expect(mayWriteBack('page.html', bytes('<p>'))).toBe(false);
        expect(mayWriteBack('Empty.docx', new Uint8Array())).toBe(false);
    });

    /** A compound file whose directory names `streams`. */
    const compound = (...streams: string[]): Uint8Array => {
        const file = new Uint8Array(512 + 512 * 2);
        file.set([0xd0, 0xcf, 0x11, 0xe0, 0xa1, 0xb1, 0x1a, 0xe1]);
        streams.forEach((name, i) => {
            const row = 512 + 512 + 128 * i;
            [...name].forEach((c, at) => file.set([c.charCodeAt(0), 0], row + at * 2));
        });
        return file;
    };

    it('and one with a password: it is written with it (#445)', () => {
        const secret = compound('Root Entry', 'EncryptionInfo', 'EncryptedPackage');
        expect(mayWriteBack('Secret.docx', secret)).toBe(true);
        expect(mayWriteBack('Secret.doc', secret)).toBe(false);
        /* An old .doc by another name, protected or not, is still a .doc. */
        expect(mayWriteBack('Old.docx', compound('Root Entry', '1Table', 'WordDocument'))).toBe(false);
        expect(mayWriteBack('Cut.docx', secret.subarray(0, 600))).toBe(false);
        /* A stream that only begins like it is another one. */
        expect(mayWriteBack('Odd.docx', compound('Root Entry', 'EncryptedPackages'))).toBe(false);
    });
});

describe('the kinds of files that open', () => {
    it('are the same for the box, the file input and a drop', () => {
        expect(OPEN_ACCEPT).toBe(
            '.docx,application/vnd.openxmlformats-officedocument.wordprocessingml.document,' +
                '.docm,application/vnd.ms-word.document.macroEnabled.12,' +
                '.dotx,application/vnd.openxmlformats-officedocument.wordprocessingml.template,' +
                '.dotm,application/vnd.ms-word.template.macroEnabled.12,' +
                '.doc,application/msword,.txt,text/plain,.html,.htm,text/html',
        );
        for (const name of ['a.docx', 'a.DOC', 'b.txt', 'c.html', 'c.HTM', 'd.dotx', 'e.docm', 'f.DOTM']) {
            expect(isOpenable(name), name).toBe(true);
        }
        for (const name of ['a.pdf', 'docx', 'a.docx.zip', '.']) {
            expect(isOpenable(name), name).toBe(false);
        }
    });
});
