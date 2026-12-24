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
 *   - **Open** → hidden file input → `Command::OpenDocument`. Issue #339 —
 *     `.docx`, `.txt` and `.html` / `.htm` are all engine-real; the format
 *     comes from the file name (`docFormatForFileName`), so no entry here
 *     needs an "Engine pending" badge. Issue #567 — so is a legacy `.doc`
 *     (a read-only import; what it does not carry over is listed by the
 *     open-warnings banner, and the save names the download `.docx`).
 *   - **Save** → `Command::SaveDocument { format: Docx }`. Bound to
 *     `Ctrl/Cmd+S` globally.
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
 *     serializers (`crates/format-html` + `DocumentTree::to_plain_text`);
 *     bytes flow back through `DOCUMENT_SAVED` and the auto-download
 *     subscriber picks the right MIME + extension.
 *
 * Issue #345 — an encrypted (password-protected) `.docx` picked here
 * answers `ERROR { kind: 'EncryptedDocument' }`; the menu then asks for
 * the password in a dialog and re-opens the file with it
 * (`openDocument(…, { password })`), saying so on a wrong one. The
 * password is never stored, and the dialog says that a save writes the
 * document WITHOUT one (writing encrypted packages is not supported).
 *
 * Issue #399 — New, Close and Open replace the document in the window. When
 * it holds changes nobody saved (`leaveDocument.ts`, on the client's
 * `hasUnsavedChanges`) the user is asked first: Save / Don't save / Cancel.
 * Open asks at the menu click, before the file picker, so that Cancel costs
 * nothing. A file dropped on the page (`acceptDrops`) is an Open too: the same
 * question, the same password prompt, the same words for a refusal.
 *
 * Issue #682 — File / Export / PDF are three `createMenu` controllers (a
 * submenu opens on the forward arrow, leaves on the back arrow): the
 * keyboard model, focus hand-off and outside-press dismissal are the shared
 * primitive's, not this file's.
 *
 * Downloads (`download.ts`): every `DOCUMENT_SAVED` event is saved as a
 * file, whoever dispatched the save. A PDF is not: it belongs to the request
 * it answers - an export downloads its own reply, a print shows its own
 * (issue #849). The active document name (set by the last successful Open)
 * drives the default filename.
 *
 * What an export or a print left out of the PDF (issue #190) is said by the
 * `RecoveryBanner`, from `createEditorState().lastExportNotes()`.
 */
import {
    createEffect,
    createSignal,
    onCleanup,
    Show,
    type Component,
} from 'solid-js';
import {
    createEditorCommands,
    createEditorState,
    useEngine,
    useFontRegistry,
    type Event,
    type PdfConformance,
} from '@nge/core';
import { createMenu } from './createMenu';
import { Dialog } from './Dialog';
import { downloadBlob, triggerDownload } from './download';
import { isShownByItsControl } from './errorOwners';
import { fileShortcut } from './fileShortcuts';
import { focusEditorInput } from './focus';
import { mustAskBeforeLeaving, type LeaveReason } from './leaveDocument';
import { openErrorMessage, stripCommandPrefix } from './openErrorCopy';
import { createPrintFlow, type PrintState } from './printFlow';
import { PrintMessage } from './PrintMessage';
import { createPrintSurface } from './printSurface';
import { UnsavedChangesDialog } from './UnsavedChangesDialog';
import './FileMenu.css';

/** Issue #339 — every format `OpenDocument` implements (see
 *  `docFormatForFileName` in @nge/core for the extension mapping). Issue
 *  #567 — a legacy Word 97-2003 `.doc` is engine-real too (read-only
 *  import; the engine routes it by its compound-file signature, a save
 *  writes `.docx`). */
const OPEN_ACCEPT = [
    '.docx',
    'application/vnd.openxmlformats-officedocument.wordprocessingml.document',
    '.doc',
    'application/msword',
    '.txt',
    'text/plain',
    '.html',
    '.htm',
    'text/html',
].join(',');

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
    /** Whether to bind `Ctrl/Cmd+S` to Save and `Ctrl/Cmd+P` to Print.
     *  Default true. */
    bindShortcuts?: boolean;
    /** Whether a document file dropped anywhere on the page opens, as from
     *  Open. Default false: the page belongs to the host. */
    acceptDrops?: boolean;
}

/** What a dropped file must end in to be opened (`OPEN_ACCEPT`). */
const OPENABLE = /\.(docx?|txt|html?)$/i;

/** How long a message at the bottom of the window stays. */
const MESSAGE_MS = 6000;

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
    const [docName, setDocName] = createSignal<string | undefined>(undefined);
    const [error, setError] = createSignal<string | null>(null);
    let fileInput: HTMLInputElement | undefined;
    /* The banner's own clock: a newer message gets its full time. */
    let errorTimer: ReturnType<typeof setTimeout> | undefined;
    const showError = (message: string) => {
        setError(message);
        clearTimeout(errorTimer);
        errorTimer = setTimeout(() => setError(null), MESSAGE_MS);
    };
    onCleanup(() => clearTimeout(errorTimer));
    /* Issue #345 — the encrypted file waiting for its password. The File
     * itself is kept: `openDocument` TRANSFERS its bytes, so each attempt
     * re-reads them. */
    const [locked, setLocked] = createSignal<File | null>(null);
    const [password, setPassword] = createSignal('');
    const [passwordError, setPasswordError] = createSignal<string | null>(null);
    const [unlocking, setUnlocking] = createSignal(false);
    /* While an open from the picker / the password dialog is in flight,
     * its encryption errors belong to the dialog, not the banner. */
    let dialogOwnsErrors = false;
    /* Issue #399 — what is about to replace the document, while the user is
     * asked about its unsaved changes; and the save that answer started. */
    const [leaving, setLeaving] = createSignal<LeaveReason | undefined>(undefined);
    /* The file a drop brought: opening it needs no file picker. */
    let dropped: File | undefined;
    const [leaveSaving, setLeaveSaving] = createSignal(false);
    const [leaveError, setLeaveError] = createSignal<string | undefined>(undefined);

    const stem = () => {
        const name = docName() ?? props.defaultFilename ?? 'document';
        return name.replace(/\.[^.]+$/, '');
    };

    /* Subscribe to engine events so saves auto-download (a PDF is
     * downloaded by the export that asked for it). `Event::Error` from any
     * DocFormat path bubbles into the error banner. Sprint 9 —
     * DocFormat::Html / PlainText share the same DOCUMENT_SAVED reply;
     * `pendingExportFormat` (set by the export handler) tells us which MIME
     * + extension to pick. */
    createEffect(() => {
        const unsub = engine.subscribe((evt) => {
            switch (evt.type) {
                case 'DOCUMENT_SAVED': {
                    const pending = pendingExportFormat();
                    if (pending === 'html') {
                        triggerDownload(evt.bytes, 'text/html;charset=utf-8', `${stem()}.html`);
                    } else if (pending === 'plain_text') {
                        triggerDownload(evt.bytes, 'text/plain;charset=utf-8', `${stem()}.txt`);
                    } else {
                        triggerDownload(
                            evt.bytes,
                            'application/vnd.openxmlformats-officedocument.wordprocessingml.document',
                            `${stem()}.docx`,
                        );
                    }
                    setPendingExportFormat(null);
                    break;
                }
                case 'ERROR':
                    /* Issue #348 — a refused open (the package exceeded
                       the reader's resource limits) says so plainly; the
                       previous document stays open. Issue #345 — so does
                       an encrypted package opened through the API (an
                       open from File → Open prompts for the password
                       instead, and its errors belong to that dialog); a
                       protection refusal is toasted by the ErrorToast
                       (engine copy), not here. */
                    if (evt.kind === 'Protected') break;
                    if (isShownByItsControl(evt)) break;
                    if (
                        dialogOwnsErrors &&
                        (evt.kind === 'EncryptedDocument' || evt.kind === 'WrongPassword')
                    ) {
                        break;
                    }
                    setPendingExportFormat(null);
                    /* Issue #399 — the unsaved-changes box is asking, and says
                       itself why its save failed. */
                    if (leaveSaving()) break;
                    showError(openErrorMessage(evt.kind, evt.message));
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
    /* Issues #763 / #858 - a face still on its way belongs in the file and on
     * the paper too: without it both would hold boxes, or formulas set in the
     * text face. With none on its way the command goes out in this very task:
     * the PDF is of the page as it was when it was asked for (#849), and a
     * command sent a moment later would take the next keystrokes along. The
     * export lays out every page, so it may itself find that a face is
     * missing: then the file is made again with it. */
    const exportPdf = async (conformance: PdfConformance) => {
        if (fonts.loading()) await fonts.settled();
        const reply = await cmd.exportPdf(conformance);
        return fonts.loading() && (await fonts.settled()) ? cmd.exportPdf(conformance) : reply;
    };
    const printing = createPrintFlow({
        exportPdf: () => exportPdf('Plain'),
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
        const count = state.pageCount();
        return count?.complete && count.laid > 1
            ? `Preparing ${count.laid} pages for printing…`
            : 'Preparing the document for printing…';
    };

    const onPrint = () => {
        closeAll();
        void printing.request();
    };

    /* Ctrl/Cmd+S and Ctrl/Cmd+P. In the CAPTURE phase, before anything that
     * could stop the event: the browser's own answer to both keys (save /
     * print this web page) is never what the user meant. */
    createEffect(() => {
        if (props.bindShortcuts === false) return;
        const handler = (e: KeyboardEvent) => {
            const shortcut = fileShortcut(e);
            if (shortcut === undefined) return;
            e.preventDefault();
            if (shortcut === 'save') void cmd.saveDocument('docx');
            /* A key held down is one request. */
            else if (!e.repeat) onPrint();
        };
        window.addEventListener('keydown', handler, true);
        onCleanup(() => window.removeEventListener('keydown', handler, true));
    });

    /** Open `file` (with `pw` when given); the reply. */
    const openFile = async (file: File, pw?: string): Promise<Event> => {
        const bytes = new Uint8Array(await file.arrayBuffer());
        dialogOwnsErrors = true;
        try {
            return await cmd.openDocument(
                bytes,
                file.name,
                pw === undefined ? undefined : { password: pw },
            );
        } finally {
            dialogOwnsErrors = false;
        }
    };

    const onPickFile = async (file: File) => {
        const evt = await openFile(file);
        closeAll();
        if (fileInput) fileInput.value = '';
        /* Issue #399 — a refused open leaves the document that is open, and
         * its name, alone. */
        if (evt.type !== 'ERROR') {
            setDocName(file.name);
            return;
        }
        /* Issue #345 — encrypted: ask for the password. */
        if (evt.kind === 'EncryptedDocument') {
            setPassword('');
            setPasswordError(null);
            setLocked(file);
        }
    };

    const unlock = async () => {
        const file = locked();
        if (!file || unlocking() || password() === '') return;
        setUnlocking(true);
        let evt: Event;
        try {
            evt = await openFile(file, password());
        } finally {
            setUnlocking(false);
        }
        if (evt.type === 'ERROR') {
            setPasswordError(
                evt.kind === 'WrongPassword'
                    ? 'That password is incorrect. Try again.'
                    : evt.message,
            );
            return;
        }
        setDocName(file.name);
        setPassword('');
        setLocked(null);
    };

    /* Issue #399 — New / Close / Open: the document goes once its unsaved
     * changes are saved or given up. */
    const replaceDocument = async (reason: LeaveReason) => {
        setLeaving(undefined);
        if (reason === 'open') {
            const file = dropped;
            dropped = undefined;
            if (file === undefined) fileInput?.click();
            else await onPickFile(file);
            return;
        }
        const evt = await cmd.closeDocument();
        /* A refusal is in the banner, and the document is still here. */
        if (evt.type === 'ERROR') return;
        setDocName(undefined);
        focusEditorInput();
    };

    const leaveDocument = async (reason: LeaveReason, file?: File) => {
        closeAll();
        dropped = file;
        setLeaveError(undefined);
        if (await mustAskBeforeLeaving(engine, () => cmd.requestStats())) setLeaving(reason);
        else await replaceDocument(reason);
    };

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
            const file = e.dataTransfer?.files[0];
            /* One question at a time. */
            if (leaving() !== undefined || locked()) return;
            if (file && OPENABLE.test(file.name)) void leaveDocument('open', file);
        };
        document.addEventListener('dragover', onDragOver);
        document.addEventListener('drop', onDrop);
        onCleanup(() => {
            document.removeEventListener('dragover', onDragOver);
            document.removeEventListener('drop', onDrop);
        });
    });

    const saveAndLeave = async () => {
        const reason = leaving();
        if (reason === undefined || leaveSaving()) return;
        setLeaveError(undefined);
        setLeaveSaving(true);
        let evt: Event;
        try {
            evt = await cmd.saveDocument('docx');
        } catch {
            setLeaveError(
                'The document could not be saved because the editor restarted. Try again.',
            );
            return;
        } finally {
            setLeaveSaving(false);
        }
        if (evt.type !== 'DOCUMENT_SAVED') {
            const why = evt.type === 'ERROR' ? stripCommandPrefix(evt.message) : '';
            setLeaveError(
                why
                    ? `The document could not be saved: ${why}`
                    : 'The document could not be saved. Try again.',
            );
            return;
        }
        /* The user went back to the document meanwhile. */
        if (leaving() !== reason) return;
        /* Issue #485 — the save had to repair something, so the file is not
         * quite the document: stay, so that the banner saying so is read. The
         * next New / Close / Open does not ask again, it is saved. */
        if (evt.notes !== undefined && evt.notes.length > 0) {
            setLeaving(undefined);
            return;
        }
        await replaceDocument(reason);
    };

    const onSave = async () => {
        closeAll();
        await cmd.saveDocument('docx');
    };

    /* The PDF is this request's: its bytes are downloaded here, its refusal
     * is shown here. */
    const onExportPdf = async (conformance: PdfConformance) => {
        closeAll();
        const name = `${stem()}.pdf`;
        const evt = await exportPdf(conformance);
        if (evt.type === 'PDF_EXPORTED') triggerDownload(evt.bytes, 'application/pdf', name);
        else if (evt.type === 'ERROR') showError(openErrorMessage(evt.kind, evt.message));
    };

    /* Sprint 9 — HTML / Plain Text exports go through the same
     * Command::SaveDocument path; the DOCUMENT_SAVED subscriber above
     * triggers the download. Track which format is in flight so the
     * download wrapper picks the right MIME + extension. */
    const [pendingExportFormat, setPendingExportFormat] = createSignal<
        'html' | 'plain_text' | null
    >(null);

    const onExportHtml = async () => {
        closeAll();
        setPendingExportFormat('html');
        await cmd.saveDocument('html');
    };

    const onExportPlainText = async () => {
        closeAll();
        setPendingExportFormat('plain_text');
        await cmd.saveDocument('plain_text');
    };

    return (
        <>
            <div class="nge-fm">
                <button
                    class="nge-btn nge-fm__trigger"
                    type="button"
                    {...fileMenu.trigger}
                >
                    <span>File</span>
                    <span class="nge-fm__chevron" aria-hidden="true">▾</span>
                </button>

                <Show when={fileMenu.open()}>
                    <ul class="nge-fm__menu" {...fileMenu.list}>
                        <li role="none">
                            <button
                                class="nge-fm__item"
                                type="button"
                                role="menuitem"
                                data-nge-command="CLOSE_DOCUMENT"
                                onClick={() => void leaveDocument('new')}
                            >
                                <span>New</span>
                            </button>
                        </li>
                        <li role="none">
                            <button
                                class="nge-fm__item"
                                type="button"
                                role="menuitem"
                                data-nge-command="OPEN_DOCUMENT"
                                onClick={() => void leaveDocument('open')}
                            >
                                <span>Open…</span>
                                <span class="nge-fm__shortcut">.docx · .doc · .txt · .html</span>
                            </button>
                        </li>
                        <li role="none">
                            <button
                                class="nge-fm__item"
                                type="button"
                                role="menuitem"
                                data-nge-command="SAVE_DOCUMENT"
                                onClick={() => void onSave()}
                            >
                                <span>Save</span>
                                <span class="nge-fm__shortcut">Ctrl+S</span>
                            </button>
                        </li>
                        <li class="nge-fm__separator" role="separator" />
                        <li role="none">
                            <button
                                class="nge-fm__item"
                                type="button"
                                role="menuitem"
                                data-nge-command="EXPORT_PDF"
                                onClick={onPrint}
                            >
                                <span>Print…</span>
                                <span class="nge-fm__shortcut">Ctrl+P</span>
                            </button>
                        </li>
                        <li role="none" class="nge-fm__submenu-anchor">
                            <button
                                class="nge-fm__item"
                                type="button"
                                role="menuitem"
                                {...exportMenu.trigger}
                            >
                                <span>Export</span>
                                <span class="nge-fm__submenu-arrow" aria-hidden="true">▸</span>
                            </button>
                            <Show when={exportMenu.open()}>
                                <ul class="nge-fm__menu nge-fm__submenu" {...exportMenu.list}>
                                    <li role="none">
                                        <button
                                            class="nge-fm__item"
                                            type="button"
                                            role="menuitem"
                                            {...pdfMenu.trigger}
                                        >
                                            <span>PDF…</span>
                                            <span class="nge-fm__submenu-arrow" aria-hidden="true">▸</span>
                                        </button>
                                        <Show when={pdfMenu.open()}>
                                            <ul class="nge-fm__menu nge-fm__submenu" {...pdfMenu.list}>
                                                {PDF_CONFORMANCES.map((c) => (
                                                    <li role="none">
                                                        <button
                                                            class="nge-fm__item nge-fm__item--stacked"
                                                            type="button"
                                                            role="menuitem"
                                                            data-nge-command="EXPORT_PDF"
                                                            title={c.hint}
                                                            onClick={() => void onExportPdf(c.value)}
                                                        >
                                                            <span class="nge-fm__label">{c.label}</span>
                                                            <span class="nge-fm__hint">{c.hint}</span>
                                                        </button>
                                                    </li>
                                                ))}
                                            </ul>
                                        </Show>
                                    </li>
                                    <li role="none">
                                        <button
                                            class="nge-fm__item"
                                            type="button"
                                            role="menuitem"
                                            data-nge-command="SAVE_DOCUMENT"
                                            onClick={() => void onExportHtml()}
                                        >
                                            <span>HTML</span>
                                            <span class="nge-fm__shortcut">.html</span>
                                        </button>
                                    </li>
                                    <li role="none">
                                        <button
                                            class="nge-fm__item"
                                            type="button"
                                            role="menuitem"
                                            data-nge-command="SAVE_DOCUMENT"
                                            onClick={() => void onExportPlainText()}
                                        >
                                            <span>Plain Text</span>
                                            <span class="nge-fm__shortcut">.txt</span>
                                        </button>
                                    </li>
                                </ul>
                            </Show>
                        </li>
                        <li class="nge-fm__separator" role="separator" />
                        <li role="none">
                            <button
                                class="nge-fm__item"
                                type="button"
                                role="menuitem"
                                data-nge-command="CLOSE_DOCUMENT"
                                onClick={() => void leaveDocument('close')}
                            >
                                <span>Close</span>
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
                        if (file) void onPickFile(file);
                    }}
                />
            </div>

            <div class="nge-fm__messages">
                {/* Issue #849 — what the print is doing. The live region is
                    always there; only its text comes and goes. */}
                <div class="nge-fm__print" role="status" data-phase={print().phase}>
                    <PrintMessage
                        state={print()}
                        preparing={preparingText()}
                        onOpen={() => printing.openBlocked()}
                        onDismiss={() => printing.dismiss()}
                    />
                </div>
                <Show when={error()}>
                    <div class="nge-fm__error" role="alert">{error()}</div>
                </Show>
            </div>

            {/* Issue #399 — Save / Don't save / Cancel. */}
            <UnsavedChangesDialog
                reason={leaving()}
                documentName={docName()}
                known={engine.hasUnsavedChanges !== undefined}
                saving={leaveSaving()}
                error={leaveError()}
                onSave={() => void saveAndLeave()}
                onDiscard={() => {
                    const reason = leaving();
                    if (reason !== undefined) void replaceDocument(reason);
                }}
                onCancel={() => setLeaving(undefined)}
            />

            {/* Issue #345 — the password prompt for an encrypted file. */}
            <Dialog
                open={locked() !== null}
                title="Password required"
                size="sm"
                onClose={() => setLocked(null)}
                footer={
                    <>
                        <button class="nge-btn" type="button" onClick={() => setLocked(null)}>
                            Cancel
                        </button>
                        <button
                            class="nge-btn nge-btn--primary nge-fm__unlock"
                            type="button"
                            disabled={unlocking() || password() === ''}
                            onClick={() => void unlock()}
                        >
                            Open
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
                        “{locked()?.name}” is encrypted. Enter its password to open it.
                    </p>
                    <input
                        class="nge-fm__pw-input"
                        type="password"
                        autofocus
                        autocomplete="off"
                        aria-label="Document password"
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
                        The password is not stored. Saving writes this document without a
                        password.
                    </p>
                </form>
            </Dialog>
        </>
    );
};
