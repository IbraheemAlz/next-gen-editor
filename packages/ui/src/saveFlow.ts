/**
 * Issues #895 / #1022 - where a save goes, and when the document counts as
 * saved: when the FILE is on the disk, not when the engine has answered.
 *
 * Chrome and Edge give the page a handle to the user's own file (the File
 * System Access API). Open keeps it, Save writes back into it, Save as... asks
 * for a place:
 *
 *     Save ──► the document's file ──► may this page change it? ──┐
 *       └────► it has none ─┐                                      ├─► the engine's
 *     Save as... ───────────┴─► the browser's own box ────────────┘    bytes ─► the file
 *
 * Whatever does not work ends in `not-saved` with a sentence for the user, and
 * the document stays unsaved; it is marked as saved in one place, behind the
 * writer's `close()`. The box and the question come first, the engine second:
 * the browser allows both only for a few seconds after a click or a key, and a
 * long document takes a while.
 *
 * Every other browser makes a download. Nobody can say how that ended: it
 * counts as saved, and the client remembers the doubt
 * (`EngineClientLike.savedAsDownload`).
 *
 * Without a DOM or an engine, so that it is unit-tested with a file that is not
 * there.
 */
import type { Event, FileSave } from '@nge/core';
import { stripCommandPrefix } from './openErrorCopy';
import { tEngine } from '@nge/core';
import { t } from './language';

/** What a save needs of the browser's `FileSystemFileHandle`. */
export interface DiskFile {
    readonly name: string;
    /** Writes beside the file; the file changes only when it is closed. */
    createWritable(): Promise<DiskWriter>;
    queryPermission?(wanted: { mode: 'readwrite' }): Promise<PermissionState>;
    requestPermission?(wanted: { mode: 'readwrite' }): Promise<PermissionState>;
}

export interface DiskWriter {
    write(data: BufferSource): Promise<void>;
    close(): Promise<void>;
    abort?(reason?: unknown): Promise<void>;
}

export type SaveOutcome =
    | {
          readonly kind: 'saved';
          /** The file it is in; none: it went out as a download. */
          readonly file?: string;
          /** The writer had to repair something (issue #485): the file is not
           *  quite the document. */
          readonly repaired: boolean;
      }
    | {
          readonly kind: 'not-saved';
          readonly why: string;
          /** Another place may take it: offer "Save as...". */
          readonly elsewhere?: true;
      };

export interface SaveFlowDeps {
    /** The engine's document as .docx, for a file still to be written.
     *  Rejects when the editor restarts under it. */
    forFile(): Promise<FileSave>;
    /** The browser's own "save as" box; absent where there is none. */
    askPlace?: ((suggestedName: string) => Promise<DiskFile>) | undefined;
    /** Save as a download: the engine's answer, downloaded on its way. */
    download(): Promise<Event>;
    /** What a document without a file would be called. */
    suggestedName(): string;
    /** The document in the window is in this file from now on. */
    onFile(name: string): void;
    /** The file being written while that takes long enough to say so. */
    onSlow(name: string | undefined): void;
}

export interface SaveFlow {
    /** Ctrl+S, File > Save. */
    save(): Promise<SaveOutcome>;
    /** Ctrl+Shift+S, F12, File > Save as... */
    saveAs(): Promise<SaveOutcome>;
    /** Another document is in the window. `file`: the one it came from, when
     *  a save may write back into it. */
    replaced(file?: DiskFile): void;
}

/** A write that takes longer than this says that it is under way. */
export const SLOW_SAVE_MS = 400;

const notSaved = (why: string): SaveOutcome => ({ kind: 'not-saved', why });

/* What is always the same is said in the language of the moment it is read. */
const RESTARTED: SaveOutcome = {
    kind: 'not-saved',
    get why() {
        return t('The document could not be saved because the editor restarted. Try again.');
    },
};
const REPLACED: SaveOutcome = {
    kind: 'not-saved',
    get why() {
        return t('The document was not saved: another one was opened before the save could begin.');
    },
};
const NO_PLACE: SaveOutcome = {
    kind: 'not-saved',
    get why() {
        return t('The document is not saved: you chose no place for it.');
    },
};

const errorName = (e: unknown): string =>
    typeof e === 'object' && e !== null && 'name' in e ? String(e.name) : '';

const refused = (file: string): SaveOutcome => ({
    kind: 'not-saved',
    why: t(
        '“{file}” is not saved: the browser may not change it. Save again and allow that, or save the document in another place.',
        { file },
    ),
    elsewhere: true,
});

/** Why the browser did not write `file` (the names are the API's). */
function writeFailure(file: string, e: unknown): SaveOutcome {
    const failed = (why: string): SaveOutcome => ({
        kind: 'not-saved',
        why,
        elsewhere: true,
    });
    switch (errorName(e)) {
        case 'NotAllowedError':
        case 'SecurityError':
            return refused(file);
        case 'QuotaExceededError':
            return failed(
                t(
                    '“{file}” could not be saved: the disk is full. Free some space, or save the document in another place.',
                    { file },
                ),
            );
        case 'NotFoundError':
            return notSaved(
                t(
                    '“{file}” could not be saved: the file or its folder is gone. Save again to choose a new place.',
                    { file },
                ),
            );
        case 'NoModificationAllowedError':
        case 'InvalidModificationError':
        case 'InvalidStateError':
            return failed(
                t(
                    '“{file}” could not be saved: another program may be using it. Close it there, or save the document in another place.',
                    { file },
                ),
            );
        default:
            return failed(
                t(
                    '“{file}” could not be saved. Try again, or save the document in another place.',
                    { file },
                ),
            );
    }
}

async function mayWrite(file: DiskFile): Promise<boolean> {
    const wanted = { mode: 'readwrite' } as const;
    try {
        /* No such question in this browser: the write itself is the answer. */
        if (file.queryPermission === undefined) return true;
        if ((await file.queryPermission(wanted)) === 'granted') return true;
        return (await file.requestPermission?.(wanted)) === 'granted';
    } catch {
        return false;
    }
}

async function writeInto(file: DiskFile, bytes: Uint8Array): Promise<void> {
    const out = await file.createWritable();
    try {
        await out.write(bytes as Uint8Array<ArrayBuffer>);
        await out.close();
    } catch (e) {
        /* Leaves the file as it was. */
        await out.abort?.().catch(() => undefined);
        throw e;
    }
}

export function createSaveFlow(deps: SaveFlowDeps): SaveFlow {
    /* The document in the window, by identity: a save belongs to the one it was
     * asked for. Its bytes must never end up in the next one's file, nor the
     * next one's in its. */
    interface Doc {
        file?: DiskFile | undefined;
    }
    let doc: Doc = {};

    type Choice =
        | { readonly to: 'file'; readonly file: DiskFile }
        | { readonly to: 'download' }
        | { readonly to: 'nowhere'; readonly outcome: SaveOutcome };

    /** The question that is open: a second Ctrl+S is about the same one. */
    let asking: { readonly doc: Doc; readonly choice: Promise<Choice> } | undefined;
    /** One write after the other. */
    let last: Promise<unknown> = Promise.resolve();
    let waiting: { doc: Doc; file: DiskFile; outcome: Promise<SaveOutcome> } | undefined;

    const choose = async (as: boolean): Promise<Choice> => {
        if (deps.askPlace === undefined) return { to: 'download' };
        const { file } = doc;
        if (file !== undefined && !as) {
            return (await mayWrite(file))
                ? { to: 'file', file }
                : { to: 'nowhere', outcome: refused(file.name) };
        }
        try {
            return { to: 'file', file: await deps.askPlace(deps.suggestedName()) };
        } catch (e) {
            /* A page inside another site's frame may not show the box. */
            if (errorName(e) === 'SecurityError') return { to: 'download' };
            return { to: 'nowhere', outcome: NO_PLACE };
        }
    };

    const download = async (): Promise<SaveOutcome> => {
        let evt: Event;
        try {
            evt = await deps.download();
        } catch {
            return RESTARTED;
        }
        return answered(evt) ?? { kind: 'saved', repaired: repaired(evt) };
    };

    const write = async (forDoc: Doc, file: DiskFile): Promise<SaveOutcome> => {
        if (doc !== forDoc) return REPLACED;
        const slow = setTimeout(() => deps.onSlow(file.name), SLOW_SAVE_MS);
        try {
            let save: FileSave;
            try {
                save = await deps.forFile();
            } catch {
                return RESTARTED;
            }
            const { evt } = save;
            const failure = answered(evt);
            if (failure !== undefined || evt.type !== 'DOCUMENT_SAVED') return failure ?? RESTARTED;
            /* The engine answers in the order it was asked: when the other
             * document was there first, these bytes are its. */
            if (doc !== forDoc) return REPLACED;
            try {
                await writeInto(file, evt.bytes);
            } catch (e) {
                if (errorName(e) === 'NotFoundError' && forDoc.file === file) {
                    forDoc.file = undefined;
                }
                return writeFailure(file.name, e);
            }
            save.written();
            forDoc.file = file;
            if (doc === forDoc) deps.onFile(file.name);
            return { kind: 'saved', file: file.name, repaired: repaired(evt) };
        } finally {
            clearTimeout(slow);
            deps.onSlow(undefined);
        }
    };

    /** Write into `file` once the write before it is done. A save that still
     *  waits has asked the engine for nothing yet, so it holds what is typed
     *  until then: one more request for it is the same save. */
    const enqueue = (forDoc: Doc, file: DiskFile): Promise<SaveOutcome> => {
        if (waiting?.doc === forDoc && waiting.file === file) return waiting.outcome;
        const entry = {
            doc: forDoc,
            file,
            outcome: last.then(() => {
                if (waiting === entry) waiting = undefined;
                return write(forDoc, file);
            }),
        };
        waiting = entry;
        last = entry.outcome;
        return entry.outcome;
    };

    const request = async (as: boolean): Promise<SaveOutcome> => {
        const forDoc = doc;
        if (asking?.doc !== forDoc) {
            const mine = { doc: forDoc, choice: choose(as) };
            asking = mine;
            void mine.choice.then(() => {
                if (asking === mine) asking = undefined;
            });
        }
        const choice = await asking.choice;
        switch (choice.to) {
            case 'nowhere':
                return choice.outcome;
            case 'download':
                return doc === forDoc ? download() : REPLACED;
            case 'file':
                return enqueue(forDoc, choice.file);
        }
    };

    return {
        save: () => request(false),
        saveAs: () => request(true),
        replaced: (file) => {
            doc = { file };
        },
    };
}

/** What the engine's answer says about the save; `undefined`: here it is. */
function answered(evt: Event): SaveOutcome | undefined {
    if (evt.type === 'DOCUMENT_SAVED') return undefined;
    const why = evt.type === 'ERROR' ? stripCommandPrefix(evt.message) : '';
    return notSaved(
        why
            ? t('The document could not be saved: {why}', { why: tEngine(why) })
            : t('The document could not be saved. Try again.'),
    );
}

const repaired = (evt: Event): boolean =>
    evt.type === 'DOCUMENT_SAVED' && (evt.notes?.length ?? 0) > 0;
