/**
 * Issue #895 - the user's own files, where the browser hands them out: the
 * File System Access API (Chrome and Edge; not in a frame of another site). A
 * file from it can be written back, one from a file input or a drop elsewhere
 * only read.
 *
 * The DOM library of TypeScript knows the file handle, but neither the two
 * boxes nor what a drop gives, so both are described here. Every function
 * takes the object it reads them from: unit-tested without a browser.
 */
import { WORD_FILES, wordFormatOf, type WordFormat } from '@nge/core';
import { t } from './language';
import type { DiskFile } from './saveFlow';

const WORD_FORMATS = Object.keys(WORD_FILES) as WordFormat[];

/** Every format `OpenDocument` reads (issue #339, `docFormatForFileName` in
 *  `@nge/core`; #567: a legacy `.doc` too), as the browser's boxes want it. */
const DOCUMENTS: Record<string, readonly string[]> = {
    ...Object.fromEntries(WORD_FORMATS.map((f) => [WORD_FILES[f].mime, [`.${f}`]])),
    'application/msword': ['.doc'],
    'text/plain': ['.txt'],
    'text/html': ['.html', '.htm'],
};

/** The same list for an `<input type="file">`. */
export const OPEN_ACCEPT = Object.entries(DOCUMENTS)
    .flatMap(([mime, extensions]) => [...extensions, mime])
    .join(',');

/** Whether a file of this name opens as a document. */
export function isOpenable(name: string): boolean {
    const extension = /\.[^.]+$/.exec(name.toLowerCase())?.[0];
    return Object.values(DOCUMENTS).some((all) => extension !== undefined && all.includes(extension));
}

/** A file the user chose or dropped. */
export interface PickedFile {
    readonly file: File;
    /** The file itself, where a save may write into it. */
    readonly onDisk?: DiskFile;
    /** Issue #496 - it is damaged: open what can be read, as a new document. */
    readonly repair?: boolean;
}

type FileHandle = { readonly kind?: string; getFile(): Promise<File> } & DiskFile;

interface BoxOptions {
    types: { description: string; accept: Record<string, readonly string[]> }[];
}

export interface BoxHost {
    showOpenFilePicker?(options: BoxOptions & { multiple: false }): Promise<FileHandle[]>;
    showSaveFilePicker?(
        options: BoxOptions & {
            suggestedName: string;
            excludeAcceptAllOption: true;
            startIn?: DiskFile;
        },
    ): Promise<DiskFile>;
}

/** The browser's own boxes; a missing one is `undefined`. Both reject with an
 *  `AbortError` when the user cancels, and with a `SecurityError` when this
 *  page may not show them. */
export interface FileBoxes {
    askFile?: () => Promise<PickedFile>;
    /** Opens in the folder of `beside`, else where the last box was. */
    askPlace?: (suggestedName: string, beside?: DiskFile) => Promise<DiskFile>;
}

export function fileBoxes(host: BoxHost): FileBoxes {
    const boxes: FileBoxes = {};
    if (typeof host.showOpenFilePicker === 'function') {
        boxes.askFile = async () => {
            const [chosen] = await host.showOpenFilePicker!({
                types: [{ description: t('Documents'), accept: DOCUMENTS }],
                multiple: false,
            });
            return { file: await chosen!.getFile(), onDisk: chosen! };
        };
    }
    if (typeof host.showSaveFilePicker === 'function') {
        /* Issue #1193 - Word's kinds, the one the document has first: the box
         * starts with it. Without "All files" the browser adds the extension
         * to a typed name. */
        boxes.askPlace = (suggestedName, beside) =>
            host.showSaveFilePicker!({
                suggestedName,
                types: [...new Set([wordFormatOf(suggestedName) ?? 'docx', ...WORD_FORMATS])].map(
                    (f) => ({
                        description: t(WORD_FILES[f].label),
                        accept: { [WORD_FILES[f].mime]: [`.${f}`] },
                    }),
                ),
                excludeAcceptAllOption: true,
                ...(beside === undefined ? {} : { startIn: beside }),
            });
    }
    return boxes;
}

/** The same file as it is now: the question about unsaved changes may have been
 *  answered by a save into this very one, and what was read before is void. */
export async function asItIsNow(picked: PickedFile): Promise<PickedFile> {
    if (picked.onDisk === undefined) return picked;
    try {
        /* The rest of it stays: a damaged file is still one to repair (#496). */
        return { ...picked, file: await (picked.onDisk as FileHandle).getFile() };
    } catch {
        return picked;
    }
}

type DropItem = Pick<DataTransferItem, 'kind'> & {
    getAsFileSystemHandle?(): Promise<FileHandle | null>;
};

/** The file that was dropped, or the one at `index` of several. Call it inside
 *  the `drop` event: afterwards the browser has forgotten what was dropped. */
export function droppedFile(
    data: Pick<DataTransfer, 'files' | 'items'> | null,
    index = 0,
): Promise<PickedFile> | undefined {
    const file = data?.files[index];
    if (!data || file === undefined) return undefined;
    const files = Array.from(data.items as ArrayLike<DropItem>).filter((i) => i.kind === 'file');
    const item = files[index];
    const handle = item?.getAsFileSystemHandle?.() ?? Promise.resolve(null);
    return handle
        .catch(() => null)
        .then((found) => (found?.kind === 'file' ? { file, onDisk: found } : { file }));
}

/** The file a save may write back into: one of Word's by its name and by its
 *  bytes, with a password or without one. Anything else (a `.doc`, a text or
 *  web page) is saved as a new file. */
export function mayWriteBack(name: string, bytes: Uint8Array): boolean {
    return wordFormatOf(name) !== undefined && (isZip(bytes) || isProtectedPackage(bytes));
}

const ZIP_SIGNATURE = [0x50, 0x4b, 0x03, 0x04];

const startsWith = (bytes: Uint8Array, signature: readonly number[]): boolean =>
    signature.every((byte, i) => bytes[i] === byte);

function isZip(bytes: Uint8Array): boolean {
    return startsWith(bytes, ZIP_SIGNATURE);
}

const COMPOUND_SIGNATURE = [0xd0, 0xcf, 0x11, 0xe0, 0xa1, 0xb1, 0x1a, 0xe1];
/** A directory of a compound file is rows of this size behind a header of 512
 *  bytes, each with its name first, in UTF-16. */
const DIRECTORY_ROW = 128;
const ENCRYPTED_PACKAGE = [...'EncryptedPackage\0'].flatMap((c) => [c.charCodeAt(0), 0]);

/** Issue #445 - a `.docx` with a password (MS-OFFCRYPTO): a compound file that
 *  holds the encrypted package. An old `.doc` is a compound file too, whatever
 *  its name says. */
function isProtectedPackage(bytes: Uint8Array): boolean {
    if (!startsWith(bytes, COMPOUND_SIGNATURE)) return false;
    for (let at = 512; at + DIRECTORY_ROW <= bytes.length; at += DIRECTORY_ROW) {
        if (ENCRYPTED_PACKAGE.every((byte, i) => bytes[at + i] === byte)) return true;
    }
    return false;
}
