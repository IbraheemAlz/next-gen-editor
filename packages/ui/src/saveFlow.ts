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
 * Issue #1058 - Save writes back into a file only while that file is as this
 * window left it. When Word, a sync client or another tab changed it, or it is
 * gone, the user says what happens (`fileConflict.ts`); the same change is
 * asked about once. A change that comes while the engine is still at work is
 * noticed before the file is replaced.
 *
 * Issue #1209 - no save goes into a file that could not be read as it is: what
 * is missing in the document would be gone. The first save says so and makes a
 * new file, under a name of its own.
 *
 * Every other browser makes a download. Nobody can say how that ended: it
 * counts as saved, and the client remembers the doubt
 * (`EngineClientLike.savedAsDownload`).
 *
 * Without a DOM or an engine, so that it is unit-tested with a file that is not
 * there.
 */
import { isSaveRepair, type Event, type FileSave } from '@nge/core';
import { copyName, type ConflictAnswer, type FileConflict } from './fileConflict';
import {
    isSameVersion,
    onDiskNow,
    versionOfBytes,
    type DiskContent,
    type FileVersion,
    type OnDisk,
} from './fileVersion';
import { stripCommandPrefix } from './openErrorCopy';
import { tEngine } from '@nge/core';
import { t } from './language';

/** What a save needs of the browser's `FileSystemFileHandle`. */
export interface DiskFile {
    readonly name: string;
    /** The file as it is now. */
    getFile?(): Promise<DiskContent>;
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
    /** The engine's document as the kind of file `name` says (issue #1193),
     *  for one still to be written. Rejects when the editor restarts under
     *  it. */
    forFile(name: string): Promise<FileSave>;
    /** The browser's own "save as" box, in the folder of `beside`; absent
     *  where there is none. */
    askPlace?: ((suggestedName: string, beside?: DiskFile) => Promise<DiskFile>) | undefined;
    /** Save as a download: the engine's answer, downloaded on its way. `name`:
     *  what the document is called from then on, when it needs another one. */
    download(name?: string): Promise<Event>;
    /** What a document without a file would be called. */
    suggestedName(): string;
    /** The document in the window is in this file from now on. */
    onFile(name: string): void;
    /** The file Save goes to from now on, if any. */
    onHold(file: DiskFile | undefined): void;
    /** The file being written while that takes long enough to say so. */
    onSlow(name: string | undefined): void;
    /** The document's file is not as this window left it: the question to show
     *  until `answer` closes it (`undefined`). */
    onConflict(conflict: FileConflict | undefined): void;
}

/** Issue #1209 - a file that could not be read as it is. */
export interface PartlyRead extends FileConflict {
    readonly now: 'in-part' | 'nothing';
    /** Its handle: the new file goes beside it. */
    readonly beside?: DiskFile | undefined;
}

export interface SaveFlow {
    /** Ctrl+S, File > Save. */
    save(): Promise<SaveOutcome>;
    /** Ctrl+Shift+S, F12, File > Save as... */
    saveAs(): Promise<SaveOutcome>;
    /** Another document is in the window. `file`: the one it came from, when
     *  a save may write back into it, and how it was when it was read. */
    replaced(file?: DiskFile, known?: FileVersion): void;
    /** Another document is in the window, and it does not hold all of the file
     *  it came from. */
    replacedInPart(source: PartlyRead): void;
    /** A crash left less of the document than its file holds. */
    forgetFile(): void;
    /** What the user says to the open question about the file. */
    answer(answer: ConflictAnswer): void;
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

const whyLeftAlone = ({ name, now }: FileConflict): string => {
    switch (now) {
        case 'in-part':
        case 'nothing':
            return t('The document is not saved, and “{file}” is as it was.', { file: name });
        case 'gone':
            return t('The document is not saved: “{file}” is gone, and you chose no other place.', {
                file: name,
            });
        default:
            return t('The document is not saved: “{file}” stays as it was changed elsewhere.', {
                file: name,
            });
    }
};

const leftAlone = (conflict: FileConflict): SaveOutcome => ({
    kind: 'not-saved',
    why: whyLeftAlone(conflict),
    elsewhere: true,
});

const changedMeanwhile = (file: string): SaveOutcome => ({
    kind: 'not-saved',
    why: t(
        '“{file}” is not saved: it was changed elsewhere just now. Save again to choose ' +
            'what happens to it.',
        { file },
    ),
    elsewhere: true,
});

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

/** Replace what is in `file`, unless `mayReplace` says no at the last moment. */
async function writeInto(
    file: DiskFile,
    bytes: Uint8Array,
    mayReplace: () => Promise<boolean>,
): Promise<boolean> {
    const out = await file.createWritable();
    /* Leaves the file as it was. */
    const leave = () => out.abort?.().catch(() => undefined);
    try {
        await out.write(bytes as Uint8Array<ArrayBuffer>);
        if (!(await mayReplace())) {
            await leave();
            return false;
        }
        await out.close();
        return true;
    } catch (e) {
        await leave();
        throw e;
    }
}

export function createSaveFlow(deps: SaveFlowDeps): SaveFlow {
    /* The document in the window, by identity: a save belongs to the one it was
     * asked for. Its bytes must never end up in the next one's file, nor the
     * next one's in its. */
    interface Doc {
        file?: DiskFile | undefined;
        /** That file as this window last read or wrote it, or as the user said
         *  it may be replaced. None: nothing to compare it with. */
        known?: OnDisk | undefined;
        /** The file it came from, which holds more than it does. None: there
         *  is no such file, or the document has one of its own since. */
        source?: PartlyRead | undefined;
    }
    let doc: Doc = {};

    type Choice =
        | { readonly to: 'file'; readonly file: DiskFile }
        | { readonly to: 'download'; readonly as?: string }
        | { readonly to: 'nowhere'; readonly outcome: SaveOutcome };

    /** The question that is open: a second Ctrl+S is about the same one. */
    let asking: { readonly doc: Doc; readonly choice: Promise<Choice> } | undefined;
    /** One write after the other. */
    let last: Promise<unknown> = Promise.resolve();
    let waiting: { doc: Doc; file: DiskFile; outcome: Promise<SaveOutcome> } | undefined;
    /** Closes the question about the file, while one is open. */
    let answer: ((answer: ConflictAnswer) => void) | undefined;

    const ask = (conflict: FileConflict): Promise<ConflictAnswer> =>
        new Promise((resolve) => {
            answer = (given) => {
                answer = undefined;
                deps.onConflict(undefined);
                resolve(given);
            };
            deps.onConflict(conflict);
        });

    /** What is on the disk when it is not what this window knows. */
    const changedOnDisk = async (forDoc: Doc, file: DiskFile): Promise<OnDisk | undefined> => {
        const { known } = forDoc;
        if (known === undefined || file.getFile === undefined) return undefined;
        const now = await onDiskNow(file as { getFile(): Promise<DiskContent> });
        if (!(await isSameVersion(known, now))) return now;
        /* Seen again: from now on its stamp says more. */
        if (known !== 'gone' && now !== 'gone') forDoc.known = { ...now, hash: known.hash };
        return undefined;
    };

    const choosePlace = async (name: string, beside: DiskFile | undefined): Promise<Choice> => {
        try {
            return { to: 'file', file: await deps.askPlace!(name, beside) };
        } catch (e) {
            /* A page inside another site's frame may not show the box. */
            if (errorName(e) === 'SecurityError') return { to: 'download' };
            return { to: 'nowhere', outcome: NO_PLACE };
        }
    };

    /** A name for a new file: not the one of the file that holds more. */
    const newName = (source: PartlyRead | undefined): string => {
        const name = deps.suggestedName();
        const taken = name.toLowerCase() === source?.name.toLowerCase();
        return taken ? copyName(name) : name;
    };

    const choose = async (as: boolean): Promise<Choice> => {
        const forDoc = doc;
        const { file, source } = forDoc;
        const nowhere = (outcome: SaveOutcome): Choice => ({ to: 'nowhere', outcome });
        /* The browser's box cannot say why it is there. */
        if (source !== undefined && !as) {
            const given = await ask(source);
            if (doc !== forDoc) return nowhere(REPLACED);
            if (given !== 'copy') return nowhere(leftAlone(source));
        }
        if (deps.askPlace === undefined) {
            return source === undefined ? { to: 'download' } : { to: 'download', as: newName(source) };
        }
        if (file === undefined || as) return choosePlace(newName(source), source?.beside ?? file);
        if (!(await mayWrite(file))) return nowhere(refused(file.name));
        /* A write of our own that is under way changes the file too. */
        await last;
        let now: OnDisk | undefined;
        try {
            now = await changedOnDisk(forDoc, file);
        } catch (e) {
            return nowhere(writeFailure(file.name, e));
        }
        if (now === undefined) return { to: 'file', file };
        const conflict = { name: file.name, now };
        const given = doc === forDoc ? await ask(conflict) : 'cancel';
        if (doc !== forDoc) return nowhere(REPLACED);
        switch (given) {
            case 'copy':
                return choosePlace(now === 'gone' ? file.name : copyName(file.name), file);
            case 'replace':
                /* This version, and no later one. */
                forDoc.known = now;
                return { to: 'file', file };
            case 'cancel':
                return nowhere(leftAlone(conflict));
        }
    };

    const hold = (forDoc: Doc, file: DiskFile | undefined) => {
        forDoc.file = file;
        if (doc === forDoc) deps.onHold(file);
    };

    const download = async (forDoc: Doc, name: string | undefined): Promise<SaveOutcome> => {
        let evt: Event;
        try {
            evt = await deps.download(name);
        } catch {
            return RESTARTED;
        }
        const failure = answered(evt);
        if (failure !== undefined) return failure;
        forDoc.source = undefined;
        return { kind: 'saved', repaired: repaired(evt) };
    };

    const write = async (forDoc: Doc, file: DiskFile): Promise<SaveOutcome> => {
        if (doc !== forDoc) return REPLACED;
        const slow = setTimeout(() => deps.onSlow(file.name), SLOW_SAVE_MS);
        try {
            let save: FileSave;
            try {
                save = await deps.forFile(file.name);
            } catch {
                return RESTARTED;
            }
            const { evt } = save;
            const failure = answered(evt);
            if (failure !== undefined || evt.type !== 'DOCUMENT_SAVED') return failure ?? RESTARTED;
            /* The engine answers in the order it was asked: when the other
             * document was there first, these bytes are its. */
            if (doc !== forDoc) return REPLACED;
            /* Of a file chosen in the browser's box the user has just said that
             * it may be replaced. */
            const mayReplace = async () =>
                forDoc.file !== file || (await changedOnDisk(forDoc, file)) === undefined;
            try {
                if (!(await writeInto(file, evt.bytes, mayReplace))) {
                    return changedMeanwhile(file.name);
                }
            } catch (e) {
                if (errorName(e) === 'NotFoundError' && forDoc.file === file) {
                    hold(forDoc, undefined);
                }
                return writeFailure(file.name, e);
            }
            save.written();
            hold(forDoc, file);
            forDoc.source = undefined;
            const written = await file.getFile?.().catch(() => undefined);
            forDoc.known = versionOfBytes(evt.bytes, written?.lastModified);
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
                return doc === forDoc ? download(forDoc, choice.as) : REPLACED;
            case 'file':
                return enqueue(forDoc, choice.file);
        }
    };

    const another = (next: Doc) => {
        doc = next;
        hold(doc, next.file);
        answer?.('cancel');
    };

    return {
        save: () => request(false),
        saveAs: () => request(true),
        replaced: (file, known) => another({ file, known }),
        replacedInPart: (source) => another({ source }),
        forgetFile: () => another({ source: doc.source }),
        answer: (given) => answer?.(given),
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
    evt.type === 'DOCUMENT_SAVED' && (evt.notes ?? []).some(isSaveRepair);
