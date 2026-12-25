/**
 * FileMenu — Document I/O ribbon entry.
 *
 * New / Open / Save / Print / Export / Close for the active document. Live
 * capabilities track the engine surface:
 *
 *   - **New**, **Close** (issue #399) → `cmd.closeDocument()`: a blank
 *     document with the host's page defaults (`<EngineProvider
 *     documentDefaults>`, else A4), without undo history and unprotected;
 *     for the event log and the unload guard it is a new, clean session.
 *     There is no Ctrl+N: the browser keeps that key for a new window.
 *   - **Open** → the browser's box (`fileAccess.ts`; a hidden file input
 *     where it has none) → `Command::OpenDocument`. Issue #339 —
 *     `.docx`, `.txt` and `.html` / `.htm` are all engine-real; the format
 *     comes from the file name (`docFormatForFileName`), so no entry here
 *     needs an "Engine pending" badge. Issue #567 — so is a legacy `.doc`
 *     (a read-only import; what it does not carry over is listed by the
 *     open-warnings banner, and a save writes a new `.docx`).
 *     **Recent files** (issue #1188, `RecentFilesMenu.tsx`): the last ten
 *     files, where the browser hands out handles to them.
 *   - **Save** (`Ctrl/Cmd+S`) → `Command::SaveDocument`, as the kind of
 *     Word's the file is (issue #1193: a template, a file with macros),
 *     into the file the document came from (issue #895, `saveFlow.ts`): in
 *     Chrome and Edge the document counts as saved once that file is
 *     written. A file somebody else changed meanwhile is never replaced
 *     without a question (issue #1058, `FileConflictDialog.tsx`). **Save
 *     as…** (`Ctrl/Cmd+Shift+S`, F12) asks for a place. A browser without
 *     the File System Access API makes a download of both, and has no "Save
 *     as…" item.
 *   - **Print** (issue #849) → the plain PDF export (`PdfConformance`
 *     `Plain`, all pages) and the browser's print dialog on THAT PDF
 *     (`printFlow.ts` / `printSurface.ts`). `Ctrl/Cmd+P` is taken in the
 *     capture phase and its default always prevented, so the browser never
 *     prints this web page - not while a print is running, not when the
 *     export fails.
 *   - **Export PDF** → `Command::ExportPdf { conformance }`. All four
 *     conformance targets are engine-real: `A1b` → PDF/A-1b, `A2u` →
 *     PDF/A-2u, `X3` → PDF/X-3:2003 (issue #28 closed the former
 *     `PdfProfile::Plain` fallback that kept A2u / X3 gated), `Ua1` →
 *     PDF/UA-1 (issue #360): the tagged, accessible export — structure
 *     tree, reading order, `/Lang`, figure alt text — on a PDF/A-2u base.
 *     `A2u` itself stays untagged.
 *   - **Export HTML / Plain Text** → `Command::SaveDocument { format }`
 *     with `html` / `plain_text`. Sprint 9 wired the engine
 *     serializers (`crates/format-html` + `DocumentTree::to_plain_text`).
 *
 * Issue #345 — an encrypted (password-protected) file picked here, an old
 * `.doc` too (issue #582), answers `ERROR { kind: 'EncryptedDocument' }`; the
 * menu then asks for the password in a dialog and re-opens the file with it
 * (`openDocument(…, { password })`), saying so on a wrong one. The
 * document keeps it: every save is encrypted with it (issue #445). "Encrypt
 * with password" sets, changes and removes it. The browser's storage never
 * gets it (issue #446), so the first save after the page was loaded again asks
 * for it (`filePassword.ts`).
 *
 * Issue #399 — New, Close and Open replace the document in the window. When
 * it holds changes nobody saved (`leaveDocument.ts`, on the client's
 * `hasUnsavedChanges`) the user is asked first: Save / Don't save / Cancel.
 * Open asks at the menu click, before the file picker, so that Cancel costs
 * nothing. A file dropped on the page (`acceptDrops`) is an Open too: the same
 * question, the same password prompt, the same words for a refusal. Dropped
 * pictures are the host's to put in (`onDropPictures`, issue #897); a file that
 * is neither is refused in words. A drop while a dialog is open does nothing
 * (issue #1000).
 *
 * Issue #682 — File / Export / PDF are three `createMenu` controllers (a
 * submenu opens on the forward arrow, leaves on the back arrow): the
 * keyboard model, focus hand-off and outside-press dismissal are the shared
 * primitive's, not this file's.
 *
 * Downloads (`download.ts`): every saved Word file is handed to the user,
 * whoever dispatched the save, unless its bytes go into a file of theirs. A
 * PDF, an HTML and a plain-text export are not: they belong to the request
 * they answer - an export downloads its own reply, a print shows its own
 * (issue #849; `documentSaves.ts`, issue #976). The active document name (its
 * file's) drives the default filename.
 *
 * Issue #1022 - nobody can say how a download ended. A document that was saved
 * by one is therefore set aside before another takes its place, and the
 * `RecoveryBanner` offers it once.
 *
 * What an export or a print left out of the PDF (issue #190) is said by the
 * `RecoveryBanner`, from `createEditorState().lastExportNotes()`.
 */
import {
    createEffect,
    createMemo,
    createSignal,
    on,
    onCleanup,
    Show,
    type Component,
} from 'solid-js';
import {
    createEditorCommands,
    createEditorState,
    documentPages,
    fileRead,
    looksLikePicture,
    nextDocumentFor,
    recoveredWhole,
    tError,
    useEngine,
    useFontRegistry,
    wordFormatOf,
    type Event,
    type PdfConformance,
} from '@nge/core';
import { createMenu } from './createMenu';
import { Dialog } from './Dialog';
import { documentNameFor, stemOf } from './documentName';
import { createDocumentSaves, type ExportFormat } from './documentSaves';
import { downloadBlob, triggerDownload } from './download';
import { unlessSaid } from './errorOwners';
import { toastMessageFor } from './ErrorToast';
import {
    asItIsNow,
    droppedFile,
    fileBoxes,
    isOpenable,
    mayWriteBack,
    OPEN_ACCEPT,
    type BoxHost,
    type FileBoxes,
    type PickedFile,
} from './fileAccess';
import { copyName, type FileConflict } from './fileConflict';
import { FileConflictDialog } from './FileConflictDialog';
import { FontWaitMessage, OneMoreClick, SaveMessage } from './FileMessages';
import { createPasswordFlow, type PasswordBox } from './filePassword';
import { FilePasswordDialog } from './FilePasswordDialog';
import { fileShortcut } from './fileShortcuts';
import { versionOfBytes } from './fileVersion';
import { focusEditorInput } from './focus';
import {
    createLeaveFlow,
    mustAskBeforeLeaving,
    type LeaveQuestion,
    type LeaveReason,
} from './leaveDocument';
import { Chevron } from './icons';
import { t, tn } from './language';
import { openErrorMessage } from './openErrorCopy';
import { openPickedFile } from './openFile';
import { openFilesFor } from './openFiles';
import { createPdfMaker } from './pdfMaker';
import { choosePrintBackground, printsBackground } from './printBackground';
import { createPrintFlow, type PrintState } from './printFlow';
import { PrintMessage } from './PrintMessage';
import { createPrintSurface } from './printSurface';
import { browserRecentStore, createRecentFiles, readRecent, type RecentFile } from './recentFiles';
import { RecentFilesMenu } from './RecentFilesMenu';
import { mayBeReadInPart, repairedName } from './repairOffer';
import { createSaveFlow, type DiskFile, type SaveOutcome } from './saveFlow';
import { UnsavedChangesDialog } from './UnsavedChangesDialog';
import './FileMenu.css';

const PDF_CONFORMANCES: {
    value: PdfConformance;
    label: string;
    hint: string;
}[] = [
    { value: 'A1b', label: 'PDF/A-1b', hint: 'Archival (default)' },
    { value: 'A2u', label: 'PDF/A-2u', hint: 'Archival, Unicode' },
    { value: 'X3', label: 'PDF/X-3', hint: 'Print-ready' },
    { value: 'Ua1', label: 'PDF/UA-1', hint: 'Accessible (tagged), archival' },
];

export interface FileMenuProps {
    /** Default filename stem when the active document has no name. */
    defaultFilename?: string;
    /** Whether to bind `Ctrl/Cmd+S` to Save, `Ctrl/Cmd+Shift+S` and F12 to
     *  Save as, `Ctrl/Cmd+P` to Print. Default true. */
    bindShortcuts?: boolean;
    /** Whether a document file dropped anywhere on the page opens, as from
     *  Open. Default false: the page belongs to the host. */
    acceptDrops?: boolean;
    /** Issue #897 — files dropped with a picture among them and no document,
     *  and where. Without it such a drop is refused like any other file. */
    onDropPictures?: (files: File[], drop: DragEvent) => void;
}

/** What is said of dropped files the editor can do nothing with. */
const neitherMessage = (files: readonly File[]): string =>
    files.length === 1
        ? t('{file} is neither a document nor a picture the editor can open.', {
              file: `\u2068${files[0]!.name}\u2069`,
          })
        : t('None of these files is a document or a picture the editor can open.');

/** What is said when the editor restarted instead of answering. */
const RESTARTED = {
    closed: 'The document could not be closed because the editor restarted. Try again.',
    exported: 'The document could not be exported because the editor restarted. Try again.',
} as const;

/** How long a message at the bottom of the window stays. */
const MESSAGE_MS = 6000;

/** The alert at the bottom of the window. One that `stays` waits for the
 *  user: a document that is not saved is not said in passing. */
interface Banner {
    readonly text: string;
    readonly stays: boolean;
    /** What can be done about it. */
    readonly offer?: { readonly label: string; readonly run: () => void };
}

/* The banner text for an engine `ERROR` lives in `openErrorCopy.ts`
 * (`openErrorMessage`, issue #491: pure, unit-tested). */

export const FileMenu: Component<FileMenuProps> = (props) => {
    const cmd = createEditorCommands();
    const fonts = useFontRegistry();
    const state = createEditorState();
    const engine = useEngine();
    /* Issue #682 - the shared menu primitive, one controller per level:
     * File -> Export -> PDF. A submenu opens on the forward arrow, leaves
     * on the back arrow and closes with its parent. */
    const fileMenu = createMenu();
    const exportMenu = createMenu({ parent: fileMenu });
    const pdfMenu = createMenu({ parent: exportMenu });
    /* Issue #1186 - shown, and changed, in the line above the ribbon. */
    const names = documentNameFor(engine);
    const { name: docName, settle: setDocName } = names;
    const [error, setError] = createSignal<Banner | undefined>(undefined);
    /* Issue #895 - the file being written, and the one just written. */
    const [slowSave, setSlowSave] = createSignal<string | undefined>(undefined);
    const [saved, setSaved] = createSignal<string | undefined>(undefined);
    let fileInput: HTMLInputElement | undefined;
    /* One clock for the banner and "Saved": the newer message replaces the
     * older one, and gets its full time. */
    let messageTimer: ReturnType<typeof setTimeout> | undefined;
    const say = (message: { error?: Banner; saved?: string }) => {
        setError(message.error);
        setSaved(message.saved);
        clearTimeout(messageTimer);
        const passes = message.saved !== undefined || message.error?.stays === false;
        if (passes) messageTimer = setTimeout(() => say({}), MESSAGE_MS);
    };
    const showError = (text: string, stays = false) => say({ error: { text, stays } });
    onCleanup(() => clearTimeout(messageTimer));
    /* Issue #345 — the encrypted file waiting for its password. The File
     * itself is kept: `openDocument` TRANSFERS its bytes, so each attempt
     * re-reads them. */
    const [locked, setLocked] = createSignal<PickedFile | null>(null);
    const [password, setPassword] = createSignal('');
    const [passwordError, setPasswordError] = createSignal<string | null>(null);
    const [unlocking, setUnlocking] = createSignal(false);
    /* While an open from the picker / the password dialog is in flight,
     * its encryption errors belong to the dialog, not the banner. */
    let dialogOwnsErrors = false;
    /* Issue #399 — the question about unsaved changes, while it is open. */
    const [leaving, setLeaving] = createSignal<LeaveQuestion | undefined>(undefined);
    /* Issue #1058 — the document's file was changed elsewhere. A save asked
     * for by the box above waits for this answer: one question at a time. */
    const [conflict, setConflict] = createSignal<FileConflict | undefined>(undefined);
    /* By value: the box is one box from the question to its answer, and must
     * not open again (and take the focus) when only `saving` changes. */
    const leaveReason = createMemo(() => (conflict() ? undefined : leaving()?.reason));

    const stem = () => stemOf(docName() ?? props.defaultFilename ?? 'document');
    /* Issue #1193 - which of Word's files the document is. */
    const wordFormat = () => wordFormatOf(docName()) ?? 'docx';

    const saves = createDocumentSaves({
        save: (format) => cmd.saveDocument(format),
        download: triggerDownload,
        stem,
    });

    /* Issue #895 - the user's own files, where the browser hands them out and
     * the client can tell when one is written. */
    const boxes: FileBoxes =
        engine.saveForFile === undefined ? {} : fileBoxes(window as BoxHost);
    /* Issue #1188 - the last files of this browser. */
    const recent = createRecentFiles(browserRecentStore());
    if (boxes.askFile) void recent.refresh();
    /** The document's own file, if it has one. */
    let own: DiskFile | undefined;
    const askPlace: FileBoxes['askPlace'] = async (...asked) => {
        const place = await boxes.askPlace!(...asked);
        names.choose(place.name);
        return place;
    };
    const saving = createSaveFlow({
        forFile: (name) => engine.saveForFile!(wordFormatOf(name)),
        askPlace: boxes.askPlace && askPlace,
        download: (name) => {
            const format = wordFormat();
            if (name !== undefined) names.rename(stemOf(name));
            return cmd.saveDocument(format);
        },
        suggestedName: () => `${stem()}.${wordFormat()}`,
        onFile: (name) => {
            setDocName(name);
            /* That there is a file with a password is for nobody else to read. */
            const listed = state.filePassword() === 'None';
            if (own) void (listed ? recent.add(own) : recent.forget(own));
        },
        onHold: (file) => {
            own = file;
            openFilesFor(engine).hold(file);
        },
        onSlow: setSlowSave,
        onConflict: setConflict,
    });
    /* Issue #445 - the password the document is saved with. */
    const [passwordBox, setPasswordBox] = createSignal<PasswordBox | undefined>(undefined);
    const filePassword = createPasswordFlow({
        set: (next) => cmd.setDocumentPassword(next),
        onBox: setPasswordBox,
    });
    /** Another document is in the window: nothing of the last one's file. */
    const anotherDocument = () => {
        filePassword.cancel();
        saving.replaced();
        setDocName(undefined);
        if (error()?.stays) say({});
    };
    /* A save must never write into the user's file what a crash left of the
     * document, let alone another one: it asks for a place again. */
    createEffect(
        on(
            state.lastRecovery,
            (report) => {
                if (report === undefined) return;
                if (report.cause === 'session-restore') anotherDocument();
                else if (!recoveredWhole(report)) saving.forgetFile();
                /* Issue #1258 - this page has never seen it. */
                if (!docName() && report.documentName) setDocName(report.documentName);
            },
            { defer: true },
        ),
    );

    /** No answer came: the editor restarted under the request, and what it
     *  says about that does not name the request. */
    const sayRestarted = (what: keyof typeof RESTARTED) => showError(t(RESTARTED[what]));

    /* Subscribe to engine events so saves auto-download (an export is
     * downloaded by the request it answers, a save into a file is written by
     * its own). `Event::Error` of an open bubbles into the error banner. */
    createEffect(() => {
        const unsub = engine.subscribe((evt) => {
            switch (evt.type) {
                case 'DOCUMENT_SAVED':
                    if (engine.isForFile?.(evt)) break;
                    if (!saves.onSaved(evt)) break;
                    engine.savedAsDownload?.();
                    /* The download has the name it was offered under. */
                    names.choose(`${stem()}.${evt.format ?? 'docx'}`);
                    setDocName(`${stem()}.${evt.format ?? 'docx'}`);
                    break;
                /* An open or a close, this menu's or the host's. What this
                   menu opened gets its name back in `openFile`. */
                case 'DOCUMENT_LOADED':
                case 'DOCUMENT_CLOSED':
                    anotherDocument();
                    break;
                case 'ERROR':
                    /* Said in one place (issue #960): by the control that
                       asked, by the toast when it has words for the kind,
                       else here. Issue #348 — a refused open (the package
                       exceeded the reader's resource limits) says so
                       plainly; the previous document stays open. Issue #345
                       — so does an encrypted package opened through the API
                       (an open from File → Open prompts for the password
                       instead, and its errors belong to that dialog). */
                    if (toastMessageFor(evt) !== undefined) break;
                    if (
                        dialogOwnsErrors &&
                        (evt.kind === 'EncryptedDocument' || evt.kind === 'WrongPassword')
                    ) {
                        break;
                    }
                    unlessSaid(evt, () => showError(openErrorMessage(evt.kind, evt.message)));
                    break;
            }
        });
        onCleanup(unsub);
    });

    /* Closing the root closes the submenus with it; the click-away
     * dismissal is the primitive's. */
    const closeAll = () => fileMenu.close();

    /* Issue #849 — print. The PDF is the engine's plain export of the whole
     * document; `printFlow.ts` owns the states, `printSurface.ts` the frame. */
    const [print, setPrint] = createSignal<PrintState>({ phase: 'idle' });
    /* Issue #1025 - a PDF waits for the fonts its document still needs. An
     * export and a print can wait at once, each with its own answer. */
    const [printWaits, setPrintWaits] = createSignal(false);
    const [exportWaits, setExportWaits] = createSignal(false);
    const printPdf = createPdfMaker({
        /* Issue #937 - white paper, unless the user wants the page colour. */
        exportPdf: (conformance) =>
            cmd.exportPdf(conformance, { pageBackground: printsBackground() }),
        fonts,
        onWait: setPrintWaits,
    });
    const exportedPdf = createPdfMaker({
        exportPdf: (conformance) => cmd.exportPdf(conformance),
        fonts,
        onWait: setExportWaits,
    });
    const printing = createPrintFlow({
        exportPdf: () => printPdf.make('Plain'),
        surface: createPrintSurface({
            download: (pdf) => downloadBlob(pdf, `${stem()}.pdf`),
        }),
        onState: (next) => {
            setPrint(next);
            if (next.phase === 'failed') {
                showError(next.message);
                printing.dismiss();
            }
        },
    });
    onCleanup(() => printing.dispose());
    const preparingText = () => {
        const count = documentPages(state.pageCount());
        return count?.complete && count.laid > 1
            ? tn(
                  count.laid,
                  'Preparing the document for printing…',
                  'Preparing {n} pages for printing…',
              )
            : t('Preparing the document for printing…');
    };

    const onPrint = () => {
        closeAll();
        void printing.request();
    };

    /* Ctrl/Cmd+S, Ctrl/Cmd+Shift+S, F12 and Ctrl/Cmd+P. In the CAPTURE phase,
     * before anything that could stop the event: the browser's own answer to
     * these keys (save / print this web page) is never what the user meant. */
    createEffect(() => {
        if (props.bindShortcuts === false) return;
        const handler = (e: KeyboardEvent) => {
            const shortcut = fileShortcut(e);
            if (shortcut === undefined) return;
            e.preventDefault();
            /* A key held down is one request. */
            if (e.repeat) return;
            if (shortcut === 'print') onPrint();
            else void save(shortcut === 'save-as');
        };
        window.addEventListener('keydown', handler, true);
        onCleanup(() => window.removeEventListener('keydown', handler, true));
    });

    /** Issue #259 - until `work` is done, what is typed is for the document it
     *  brings (or for this one, when none comes). */
    const bringing = async <T,>(work: () => Promise<T>): Promise<T> => {
        const over = nextDocumentFor(engine).announce();
        try {
            return await work();
        } finally {
            over();
        }
    };

    /** Send the command that puts another document in this one's place. */
    const replacing = async (send: () => Promise<Event>): Promise<Event> => {
        const aside = await engine.setSessionAside?.();
        let evt: Event | undefined;
        try {
            evt = await send();
            return evt;
        } finally {
            /* Not awaited: whoever asked goes on in the reply's own task. */
            if (evt !== undefined && evt.type !== 'ERROR') void aside?.offer();
            else void aside?.drop();
        }
    };

    /** Open a file (with `pw` when given); the reply, or what to tell the
     *  user when there is none. `undefined`: `mayGo` said, once the file was
     *  read, that the document stays (issue #1436). */
    const openFile = (
        { file, onDisk, repair = false }: PickedFile,
        pw?: string,
        mayGo?: () => Promise<boolean>,
    ): Promise<Event | string | undefined> =>
        openPickedFile(file, async (bytes) => {
            if (mayGo !== undefined && !(await mayGo())) return undefined;
            /* Issue #496 - what is read of a damaged file is a new document. */
            const name = repair ? repairedName(file.name) : file.name;
            /* Now: the open takes the bytes away. */
            const ours = !repair && mayWriteBack(name, bytes) ? onDisk : undefined;
            const known = ours && versionOfBytes(bytes, file.lastModified);
            dialogOwnsErrors = true;
            try {
                const evt = await replacing(() =>
                    cmd.openDocument(bytes, name, {
                        repair,
                        ...(pw === undefined ? {} : { password: pw }),
                    }),
                );
                /* Issue #399 — a refused open leaves the document that is
                 * open, its name and its file alone. Still in the reply's own
                 * task: no other document can be in the window yet. */
                if (evt.type !== 'ERROR') {
                    const read = fileRead(evt);
                    /* Issue #496 - what was read of a damaged file is in no
                     * file yet: "Not saved", and asked about before it goes. */
                    if (repair) {
                        setDocName(undefined);
                        names.rename(name);
                        saving.replaced();
                    } else if (read === 'whole') {
                        setDocName(name);
                        saving.replaced(ours, known);
                    } else {
                        /* Issue #1209 - a save must not take the place of a
                         * file that is not all here. */
                        setDocName(name, copyName(name));
                        saving.replacedInPart({ name, now: read, beside: onDisk });
                    }
                    /* Issue #1188 - that there is a file with a password is
                     * for nobody else to read. */
                    if (onDisk) void (pw === undefined ? recent.add(onDisk) : recent.forget(onDisk));
                }
                return evt;
            } finally {
                dialogOwnsErrors = false;
            }
        });

    const onPickFile = async (picked: PickedFile) => {
        /* First, like every other entry (issue #1044): a large file takes a
         * while, and a menu opened meanwhile is not this one's to close. */
        closeAll();
        const mayGo = leave.turn(picked);
        const evt = await bringing(() => openFile(picked, undefined, mayGo));
        /* Else picking the same file again would be no change. */
        if (fileInput) fileInput.value = '';
        if (evt === undefined) return;
        if (typeof evt === 'string') {
            showError(evt);
            return;
        }
        /* Issue #345 — encrypted: ask for the password. */
        if (evt.type === 'ERROR' && evt.kind === 'EncryptedDocument') {
            setPassword('');
            setPasswordError(null);
            setLocked(picked);
        }
        if (evt.type === 'ERROR' && evt.kind === 'DocumentUnreadable' && !picked.repair) {
            const text = openErrorMessage(evt.kind, evt.message);
            const bytes = await picked.file.arrayBuffer().catch(() => new ArrayBuffer(0));
            /* The message is still this one's: nothing else was opened or said. */
            if (error()?.text === text && mayBeReadInPart(new Uint8Array(bytes))) {
                const offer = {
                    label: t('Open what can be read'),
                    run: () => void leaveDocument('open', { ...picked, repair: true }),
                };
                say({ error: { text, stays: true, offer } });
            }
        }
        /* What is typed next is for the document, also when the file was chosen
         * with the keys. */
        if (evt.type !== 'ERROR') focusEditorInput();
    };

    const [oneMoreClick, setOneMoreClick] = createSignal(false);
    /** The browser's own box for a file. */
    const chooseFile = async () => {
        /* A save before this Open may have taken longer than a click counts:
         * then no browser shows the box, and most say nothing about it. */
        const forgotten = navigator.userActivation?.isActive === false;
        setOneMoreClick(forgotten);
        if (forgotten) return;
        if (boxes.askFile === undefined) {
            fileInput?.click();
            return;
        }
        try {
            await onPickFile(await boxes.askFile());
        } catch (e) {
            const name = e instanceof Error ? e.name : '';
            if (name === 'AbortError') return;
            /* Inside another site's frame there is only the plain box. */
            if (name === 'SecurityError') fileInput?.click();
            else showError(t('The file could not be read. It may have been moved or deleted.'));
        }
    };

    const unlock = async () => {
        const picked = locked();
        if (!picked || unlocking() || password() === '') return;
        setUnlocking(true);
        const evt = await bringing(() => openFile(picked, password()));
        setUnlocking(false);
        if (evt === undefined) return;
        if (typeof evt === 'string') {
            setPasswordError(evt);
            return;
        }
        if (evt.type === 'ERROR') {
            setPasswordError(
                evt.kind === 'WrongPassword'
                    ? t('That password is incorrect. Try again.')
                    : tError(evt.message),
            );
            return;
        }
        setPassword('');
        setLocked(null);
    };

    /* Issue #399 — New / Close / Open: the document goes once its unsaved
     * changes are saved or given up. */
    const replaceDocument = async (reason: LeaveReason, file: PickedFile | undefined) => {
        if (reason === 'open') {
            await (file === undefined ? chooseFile() : onPickFile(await asItIsNow(file)));
            return;
        }
        let evt: Event;
        try {
            evt = await bringing(() => replacing(() => cmd.closeDocument()));
        } catch {
            sayRestarted('closed');
            return;
        }
        /* A refusal is in the banner, and the document is still here. */
        if (evt.type === 'ERROR') return;
        focusEditorInput();
    };

    /** Save, and say so when the browser does not. */
    const saveDocument = async (as: boolean): Promise<SaveOutcome> => {
        names.commit();
        /* Nothing else may wait here: the click is good for the browser's own
         * box for a few seconds only. The answer to this one is a new click. */
        if (state.filePassword() === 'Forgotten' && !(await filePassword.ask('save'))) {
            return {
                kind: 'not-saved',
                why: t('The document is not saved: it needs its password.'),
            };
        }
        /* A new name is a new file. */
        const outcome = await (as || names.renamed() ? saving.saveAs() : saving.save());
        if (outcome.kind === 'saved') {
            say(outcome.file === undefined ? {} : { saved: outcome.file });
        }
        return outcome;
    };

    const leave = createLeaveFlow({
        mustAsk: async () =>
            names.renamed() || (await mustAskBeforeLeaving(engine, () => cmd.requestStats())),
        save: saveDocument,
        replace: replaceDocument,
        say: (message) => showError(message, true),
        onQuestion: (question) => setLeaving(question),
    });

    const leaveDocument = async (reason: LeaveReason, file?: PickedFile) => {
        closeAll();
        /* Chosen with the keys, the menu gives them back to its button, and a
         * space typed for the new document opened the menu again (#259). A
         * question asked now takes them, and gives them back here. */
        focusEditorInput();
        setOneMoreClick(false);
        await leave.request(reason, file);
    };

    /* Issue #1188 - the browser's question first: it is asked only right behind
     * a click or a key, and one about unsaved changes may take long. */
    const openRecent = async (asked: RecentFile) => {
        closeAll();
        const file = await readRecent(asked.handle);
        if (typeof file !== 'string') {
            await leaveDocument('open', { file, onDisk: asked.handle });
            return;
        }
        const { name } = asked;
        const text =
            file === 'gone'
                ? t('“{name}” is not there any more. It was moved, renamed or deleted.', { name })
                : file === 'refused'
                  ? t(
                        '“{name}” was not opened: the browser may not read it. Choose it again and allow that.',
                        { name },
                    )
                  : t('“{name}” could not be read. Another program may be using it.', { name });
        const offer = { label: t('Remove from the list'), run: () => void recent.remove(asked) };
        say({ error: { text, stays: true, ...(file === 'refused' ? {} : { offer }) } });
    };
    createEffect(() => {
        if (boxes.askFile && fileMenu.open()) void recent.refresh();
    });

    /* The whole page takes a dropped file: without the `preventDefault` the
     * browser would leave the editor and show the file itself. */
    createEffect(() => {
        if (props.acceptDrops !== true) return;
        const onDragOver = (e: DragEvent) => {
            e.preventDefault();
            if (e.dataTransfer) e.dataTransfer.dropEffect = 'copy';
        };
        const onDrop = (e: DragEvent) => {
            e.preventDefault();
            const files = [...(e.dataTransfer?.files ?? [])];
            /* Issue #1000 — an open dialog is about the document it was
             * opened on, and one question is asked at a time. */
            if (files.length === 0 || document.querySelector('[aria-modal="true"]')) return;
            const at = files.findIndex((f) => isOpenable(f.name));
            if (at >= 0) {
                void droppedFile(e.dataTransfer, at)?.then((file) => leaveDocument('open', file));
            } else if (props.onDropPictures && files.some(looksLikePicture)) {
                props.onDropPictures(files, e);
            } else showError(neitherMessage(files));
        };
        document.addEventListener('dragover', onDragOver);
        document.addEventListener('drop', onDrop);
        onCleanup(() => {
            document.removeEventListener('dragover', onDragOver);
            document.removeEventListener('drop', onDrop);
        });
    });

    const save = async (as: boolean) => {
        const outcome = await saveDocument(as);
        if (outcome.kind === 'not-saved') showError(outcome.why, true);
    };

    const onSave = (as: boolean) => {
        closeAll();
        void save(as);
    };

    /* The PDF is this request's: its bytes are downloaded here, its refusal
     * is shown here. */
    const onExportPdf = async (conformance: PdfConformance) => {
        closeAll();
        const name = `${stem()}.pdf`;
        let evt: Event | undefined;
        try {
            evt = await exportedPdf.make(conformance);
        } catch {
            sayRestarted('exported');
            return;
        }
        if (evt?.type === 'PDF_EXPORTED') triggerDownload(evt.bytes, 'application/pdf', name);
        else if (evt?.type === 'ERROR') showError(openErrorMessage(evt.kind, evt.message));
    };

    const onExport = async (format: ExportFormat) => {
        closeAll();
        try {
            const evt = await saves.exportAs(format);
            if (evt.type === 'ERROR') showError(openErrorMessage(evt.kind, evt.message));
        } catch {
            sayRestarted('exported');
        }
    };

    return (
        <>
            <div class="nge-fm">
                <button
                    class="nge-btn nge-fm__trigger"
                    type="button"
                    {...fileMenu.trigger}
                >
                    {t('File')}
                    <Chevron />
                </button>

                <Show when={fileMenu.open()}>
                    <ul class="nge-menu nge-fm__menu" {...fileMenu.list}>
                        <li role="none">
                            <button
                                class="nge-menu__item nge-fm__item"
                                type="button"
                                role="menuitem"
                                data-nge-command="CLOSE_DOCUMENT"
                                onClick={() => void leaveDocument('new')}
                            >
                                <span>{t('New')}</span>
                            </button>
                        </li>
                        <li role="none">
                            <button
                                class="nge-menu__item nge-fm__item"
                                type="button"
                                role="menuitem"
                                data-nge-command="OPEN_DOCUMENT"
                                onClick={() => void leaveDocument('open')}
                            >
                                <span>{t('Open…')}</span>
                                <span class="nge-menu__aside" dir="ltr">
                                    .docx · .doc · .txt · .html
                                </span>
                            </button>
                        </li>
                        <Show when={boxes.askFile}>
                            <RecentFilesMenu
                                parent={fileMenu}
                                recent={recent}
                                onOpen={(file) => void openRecent(file)}
                            />
                        </Show>
                        <li role="none">
                            <button
                                class="nge-menu__item nge-fm__item"
                                type="button"
                                role="menuitem"
                                data-nge-command="SAVE_DOCUMENT"
                                onClick={() => onSave(false)}
                            >
                                <span>{t('Save')}</span>
                                <kbd class="nge-menu__aside">Ctrl+S</kbd>
                            </button>
                        </li>
                        <Show when={boxes.askPlace}>
                            <li role="none">
                                <button
                                    class="nge-menu__item nge-fm__item"
                                    type="button"
                                    role="menuitem"
                                    data-nge-command="SAVE_DOCUMENT"
                                    onClick={() => onSave(true)}
                                >
                                    <span>{t('Save as…')}</span>
                                    <kbd class="nge-menu__aside">Ctrl+Shift+S</kbd>
                                </button>
                            </li>
                        </Show>
                        <li role="none">
                            <button
                                class="nge-menu__item nge-fm__item"
                                type="button"
                                role="menuitem"
                                data-nge-command="SET_DOCUMENT_PASSWORD"
                                onClick={() => {
                                    closeAll();
                                    void filePassword.ask('change');
                                }}
                            >
                                <span>{t('Encrypt with password…')}</span>
                                <Show when={state.filePassword() !== 'None'}>
                                    <span class="nge-menu__aside">{t('On')}</span>
                                </Show>
                            </button>
                        </li>
                        <li class="nge-menu__separator" role="separator" />
                        <li role="none">
                            <button
                                class="nge-menu__item nge-fm__item"
                                type="button"
                                role="menuitem"
                                data-nge-command="EXPORT_PDF"
                                onClick={onPrint}
                            >
                                <span>{t('Print…')}</span>
                                <kbd class="nge-menu__aside">Ctrl+P</kbd>
                            </button>
                        </li>
                        <li role="none">
                            <button
                                class="nge-menu__item nge-fm__item"
                                type="button"
                                role="menuitemcheckbox"
                                aria-checked={printsBackground()}
                                title={t('Print the page color too')}
                                onClick={() => choosePrintBackground(!printsBackground())}
                            >
                                <span>{t('Print background colors')}</span>
                            </button>
                        </li>
                        <li role="none" class="nge-menu__anchor">
                            <button
                                class="nge-menu__item nge-fm__item"
                                type="button"
                                role="menuitem"
                                {...exportMenu.trigger}
                            >
                                <span>{t('Export')}</span>
                                <span class="nge-menu__more" aria-hidden="true" />
                            </button>
                            <Show when={exportMenu.open()}>
                                <ul class="nge-menu nge-menu--sub nge-fm__menu nge-fm__submenu" {...exportMenu.list}>
                                    <li role="none">
                                        <button
                                            class="nge-menu__item nge-fm__item"
                                            type="button"
                                            role="menuitem"
                                            {...pdfMenu.trigger}
                                        >
                                            <span>{t('PDF…')}</span>
                                            <span class="nge-menu__more" aria-hidden="true" />
                                        </button>
                                        <Show when={pdfMenu.open()}>
                                            <ul class="nge-menu nge-menu--sub nge-fm__menu nge-fm__submenu" {...pdfMenu.list}>
                                                {PDF_CONFORMANCES.map((c) => (
                                                    <li role="none">
                                                        <button
                                                            class="nge-menu__item nge-fm__item nge-fm__item--stacked"
                                                            type="button"
                                                            role="menuitem"
                                                            data-nge-command="EXPORT_PDF"
                                                            title={t(c.hint)}
                                                            onClick={() => void onExportPdf(c.value)}
                                                        >
                                                            <span class="nge-fm__label">{c.label}</span>
                                                            <span class="nge-menu__hint">{t(c.hint)}</span>
                                                        </button>
                                                    </li>
                                                ))}
                                            </ul>
                                        </Show>
                                    </li>
                                    <li role="none">
                                        <button
                                            class="nge-menu__item nge-fm__item"
                                            type="button"
                                            role="menuitem"
                                            data-nge-command="SAVE_DOCUMENT"
                                            onClick={() => void onExport('html')}
                                        >
                                            <span>{t('HTML')}</span>
                                            <span class="nge-menu__aside" dir="ltr">
                                                .html
                                            </span>
                                        </button>
                                    </li>
                                    <li role="none">
                                        <button
                                            class="nge-menu__item nge-fm__item"
                                            type="button"
                                            role="menuitem"
                                            data-nge-command="SAVE_DOCUMENT"
                                            onClick={() => void onExport('plain_text')}
                                        >
                                            <span>{t('Plain Text')}</span>
                                            <span class="nge-menu__aside" dir="ltr">
                                                .txt
                                            </span>
                                        </button>
                                    </li>
                                </ul>
                            </Show>
                        </li>
                        <li class="nge-menu__separator" role="separator" />
                        <li role="none">
                            <button
                                class="nge-menu__item nge-fm__item"
                                type="button"
                                role="menuitem"
                                data-nge-command="CLOSE_DOCUMENT"
                                onClick={() => void leaveDocument('close')}
                            >
                                <span>{t('Close')}</span>
                            </button>
                        </li>
                    </ul>
                </Show>

                <input
                    ref={(el) => (fileInput = el)}
                    type="file"
                    accept={OPEN_ACCEPT}
                    style={{ display: 'none' }}
                    onChange={(e) => {
                        const file = e.currentTarget.files?.[0];
                        if (file) void onPickFile({ file });
                    }}
                />
            </div>

            <div class="nge-fm__messages">
                {/* Issue #849 — what the print is doing. The live region is
                    always there; only its text comes and goes. */}
                <div class="nge-fm__print" role="status" data-phase={print().phase}>
                    <Show
                        when={printWaits()}
                        fallback={
                            <PrintMessage
                                state={print()}
                                preparing={preparingText()}
                                onOpen={() => printing.openBlocked()}
                                onDismiss={() => printing.dismiss()}
                            />
                        }
                    >
                        <FontWaitMessage
                            what="print"
                            onNow={() => printPdf.now()}
                            onCancel={() => printPdf.cancel()}
                        />
                    </Show>
                </div>
                <div class="nge-fm__export" role="status">
                    <Show when={exportWaits()}>
                        <FontWaitMessage
                            what="export"
                            onNow={() => exportedPdf.now()}
                            onCancel={() => exportedPdf.cancel()}
                        />
                    </Show>
                </div>
                <div class="nge-fm__save" role="status">
                    <SaveMessage saving={slowSave()} saved={saved()} />
                    <Show when={oneMoreClick()}>
                        <OneMoreClick
                            /* Issue #1127 - an Open like any other: it asks about
                             * what was typed beside the note. */
                            onChoose={() => void leaveDocument('open')}
                            onDismiss={() => setOneMoreClick(false)}
                        />
                    </Show>
                </div>
                <Show when={error()}>
                    {(shown) => (
                        <div class="nge-fm__error" role="alert">
                            <span>{shown().text}</span>
                            <Show when={shown().offer}>
                                {(offer) => (
                                    <button
                                        class="nge-btn"
                                        type="button"
                                        onClick={() => {
                                            offer().run();
                                            say({});
                                        }}
                                    >
                                        {offer().label}
                                    </button>
                                )}
                            </Show>
                            <Show when={shown().stays}>
                                <button class="nge-btn" type="button" onClick={() => say({})}>
                                    {t('Dismiss')}
                                </button>
                            </Show>
                        </div>
                    )}
                </Show>
            </div>

            {/* Issue #399 — Save / Don't save / Cancel. Its Save may have to ask
                for the password first: one box at a time. */}
            <UnsavedChangesDialog
                reason={passwordBox() === undefined ? leaveReason() : undefined}
                documentName={docName()}
                known={engine.hasUnsavedChanges !== undefined}
                saving={leaving()?.saving === true}
                error={leaving()?.error}
                onSave={() => void leave.save()}
                onSaveAs={leaving()?.elsewhere ? () => void leave.save(true) : undefined}
                onDiscard={() => void leave.discard()}
                onCancel={() => leave.cancel()}
            />

            <FilePasswordDialog
                box={passwordBox()}
                flow={filePassword}
                documentName={docName()}
                protectedNow={state.filePassword() !== 'None'}
            />
            <FileConflictDialog conflict={conflict()} onAnswer={saving.answer} />

            {/* Issue #345 — the password prompt for an encrypted file. */}
            <Dialog
                open={locked() !== null}
                title={t('Password required')}
                size="sm"
                onClose={() => setLocked(null)}
                footer={
                    <>
                        <button class="nge-btn" type="button" onClick={() => setLocked(null)}>
                            {t('Cancel')}
                        </button>
                        <button
                            class="nge-btn nge-btn--primary nge-fm__unlock"
                            type="button"
                            disabled={unlocking() || password() === ''}
                            onClick={() => void unlock()}
                        >
                            {t('Open')}
                        </button>
                    </>
                }
            >
                <form
                    class="nge-fm__pw"
                    onSubmit={(e) => {
                        e.preventDefault();
                        void unlock();
                    }}
                >
                    <p class="nge-fm__pw-text">
                        {t('“{file}” is encrypted. Enter its password to open it.', {
                            file: locked()?.file.name ?? '',
                        })}
                    </p>
                    <input
                        class="nge-fm__pw-input"
                        type="password"
                        autofocus
                        autocomplete="off"
                        aria-label={t('Document password')}
                        value={password()}
                        onInput={(e) => {
                            setPassword(e.currentTarget.value);
                            setPasswordError(null);
                        }}
                    />
                    <Show when={passwordError()}>
                        <p class="nge-fm__pw-error" role="alert">
                            {passwordError()}
                        </p>
                    </Show>
                    <p class="nge-fm__pw-note">
                        {t(
                            'The document keeps this password when you save it. It is never stored in the browser.',
                        )}
                    </p>
                </form>
            </Dialog>
        </>
    );
};
