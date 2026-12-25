/**
 * RecoveryBanner — issue #315: the visible half of a DEGRADED crash
 * recovery.
 *
 * #241 / #268 report every way a recovery can degrade on the engine's
 * recovery report, but until now only the console said so: a document
 * restored from an earlier snapshot (later edits lost), a source package
 * that could not be re-attached (saving drops the original file's sibling
 * parts), a log too truncated to rebuild anything, or a crash-loop switch
 * to the compatibility renderer all looked like a normal recovery. This
 * dismissible `role="alert"` banner names what was lost and what to do.
 *
 * Normal recoveries stay silent: the notices come from `@nge/core`'s
 * `recoveryNotices()`, which returns nothing for a recovery that lost
 * nothing (an older-snapshot fallback that still replayed its full tail
 * included — the Dev HUD shows those). A newer recovery replaces a
 * dismissed banner's content and shows it again.
 *
 * Issue #331 - and a page that started on the compatibility renderer because
 * the chosen one had failed again and again. Both notices about it (`data-kind=
 * "renderer-downgrade"`) have the button that tries it again.
 *
 * Issue #485 - the same banner carries the writer's save report: a save
 * that replaced characters (or clamped markup) says so, one line per note
 * kind (`data-kind="save-notes"`), until dismissed or the next save.
 *
 * Issue #616 - and a paste that left pictures behind (over the clipboard
 * budget, an unsupported format, only a web address or a linked file -
 * #614 - or a clipboard picture the editor cannot insert, #613): one line
 * per reason (`data-kind="paste-notes"`), until dismissed or the next such
 * paste.
 *
 * Issue #861 - and text in a script no font here has (`data-kind=
 * "missing-font"`): it is drawn as boxes, the notice says it is safe. Until
 * dismissed, another script appears, or another document opens. Issue #1135 -
 * and a font of the start that did not come (`awaited-font`), until it does.
 * Issue #1306 - and the fonts inside the document that are not used
 * (`document-fonts`). Issue #907 - and the ones it names and others stand in
 * for (`replaced-fonts`). This bar and the one about text without a font take a
 * font file, in every browser, and ask for the fonts of the computer where the
 * browser can. What became of that file is said (`font-files`) where it did not
 * simply help.
 *
 * Issue #190 - and a PDF export or a print that left something out (pictures
 * a PDF cannot carry, characters no font draws): one line per kind
 * (`data-kind="export-notes"`), until dismissed or the next export.
 *
 * Issue #1058 - and a file that another tab has open too (`data-kind=
 * "open-elsewhere"`), while it has.
 */
import {
    createEffect,
    createMemo,
    createSignal,
    createUniqueId,
    For,
    on,
    Show,
    type Component,
} from 'solid-js';
import {
    awaitedFontNotice,
    checkpointNotices,
    createEditorCommands,
    createEditorState,
    missingFontNotice,
    exportNotices,
    interfaceLocale,
    openElsewhereNotice,
    pasteNotices,
    previousSessionNotice,
    recoveryNotices,
    refusedFontNotice,
    rendererNotice,
    replacedFontNotice,
    saveNotices,
    useEngine,
    useFontRegistry,
    type AddedFont,
    type ExportNote,
    type PictureLeftOut,
    type RecoveryNotice,
    type RecoveryNoticeOptions,
    type RecoveryReport,
    type RefusedFont,
    type RendererChoice,
    type SaveNote,
} from '@nge/core';
import { AddFontFiles } from './AddFontFiles';
import { focusEditorInput } from './focus';
import { KeptDocument } from './KeptDocument';
import { t } from './language';
import { openFilesFor } from './openFiles';
import { fontFilesNotice, type StillLacking } from './ownFontWords';
import './RecoveryBanner.css';

function localTime(ms: number): string {
    return new Date(ms).toLocaleTimeString(interfaceLocale(), {
        hour: '2-digit',
        minute: '2-digit',
    });
}

export interface RecoveryBannerProps {
    /** Wall-clock formatter for "changes after HH:MM" (default: the
     *  locale's hour + minute). */
    formatTime?: (ms: number) => string;
}

export const RecoveryBanner: Component<RecoveryBannerProps> = (props) => {
    const state = createEditorState();
    const cmd = createEditorCommands();
    const engine = useEngine();
    /* Issue #388 - "Recover previous document?" is dismissed per offer
       (the session stays archived: the next boot offers it again). Issue
       #1022 - a document set aside after that is a new offer. */
    const [previousDismissed, setPreviousDismissed] = createSignal(0);
    const newestPrevious = () =>
        Math.max(0, ...state.previousSessions().map((entry) => entry.archivedAt));
    const uid = createUniqueId();
    const [busy, setBusy] = createSignal(false);
    /* Issue #649 - a Recover / Discard that failed says why (Recover refuses
       when the current session's unsaved edits cannot be set aside). */
    const [decisionError, setDecisionError] = createSignal<string | undefined>(undefined);
    const decide = async (action: 'recover' | 'discard', id?: string): Promise<void> => {
        if (busy()) return;
        /* A discarded offer is gone at once; the others can be decided while
           the browser still deletes it. */
        setBusy(action === 'recover');
        /* Issue #1464 - the button is out of use from here on, and would keep the keys:
           what is typed next is for the document that comes back. */
        if (action === 'recover') focusEditorInput();
        setDecisionError(undefined);
        try {
            if (action === 'recover') await engine.recoverPreviousSession?.(id);
            else await engine.discardPreviousSession?.(id);
        } catch (e: unknown) {
            console.error(`[recovery] previous session ${action} failed`, e);
            setDecisionError(
                e instanceof Error && e.message
                    ? t(e.message)
                    : t(
                          action === 'recover'
                              ? 'The previous session could not be recovered.'
                              : 'The previous session could not be discarded.',
                      ),
            );
        } finally {
            setBusy(false);
        }
    };
    /* The report the user dismissed; a newer report shows again. */
    const [dismissed, setDismissed] = createSignal<RecoveryReport | undefined>(undefined);
    const [rendererDismissed, setRendererDismissed] = createSignal<RendererChoice>();
    /* Issue #333 - the checkpoint warning is dismissed per failure run:
       a recovery to "ok" and a later failure shows it again. */
    const [checkpointDismissed, setCheckpointDismissed] = createSignal(false);
    createEffect(() => {
        if (state.checkpointState().ok) setCheckpointDismissed(false);
    });
    /* Issue #485 - a repaired save is dismissed per save: the notes array
       is replaced by every save, so the next repaired save shows again. */
    const [saveDismissed, setSaveDismissed] = createSignal<SaveNote[] | undefined>(undefined);
    /* Issues #1190 / #1193 / #1197 - what the file cannot keep (macros, a
       signature) is so again at every save: news once, until another document
       is open. A repair asks for something and comes back. */
    const [heard, setHeard] = createSignal<readonly string[]>([]);
    createEffect(on(state.openWarnings, () => setHeard([]), { defer: true }));
    const saveNews = () =>
        saveNotices(state.lastSaveNotes()).filter(
            (n) => n.lines !== undefined || !heard().includes(n.title),
        );
    /* Issue #616 - dismissed per paste report (every report is a new
       array, so the next paste that leaves pictures behind shows again). */
    const [pasteDismissed, setPasteDismissed] = createSignal<PictureLeftOut[] | undefined>(
        undefined,
    );
    /* Issue #861 - one notice per set of scripts, not per character typed. */
    const fonts = useFontRegistry();
    const perTitle = (word: () => RecoveryNotice | undefined) => {
        const notice = createMemo(word, undefined, { equals: (a, b) => a?.title === b?.title });
        const [dismissedTitle, setDismissedTitle] = createSignal<string | undefined>();
        createEffect(() => {
            if (notice() === undefined) setDismissedTitle(undefined);
        });
        return {
            shown: () => [notice()].flatMap((n) => (n && n.title !== dismissedTitle() ? n : [])),
            dismiss: () => setDismissedTitle(notice()?.title),
        };
    };
    /* Issue #907 - the text a font file is being read for: its notice stays
       meanwhile, and the button in it. */
    const [adding, setAdding] = createSignal<string>();
    const missingFont = perTitle(() => missingFontNotice(adding() ?? fonts.unavailable()));
    const [fontFiles, setFontFiles] = createSignal<AddedFont[]>([]);
    /* What they were chosen for and did not bring. */
    const [wanted, setWanted] = createSignal<StillLacking>();
    createEffect(on(state.openWarnings, () => setFontFiles([]), { defer: true }));
    const addFonts = async (files: File[], kind: RecoveryNotice['kind']): Promise<void> => {
        const before = fonts.replaced().length;
        setAdding(fonts.unavailable());
        setFontFiles([]);
        const added = await fonts.own.add(files);
        await fonts.settled();
        const named = fonts.replaced().length < before ? undefined : 'name';
        setWanted(kind === 'missing-font' ? 'letters' : named);
        setFontFiles(added);
        setAdding(undefined);
        /* The button that had the focus is gone with its notice. */
        if (document.activeElement === document.body) focusEditorInput();
    };
    const lacking = () =>
        wanted() === 'letters' && fonts.unavailable() === '' ? undefined : wanted();
    const awaitedFont = perTitle(() => awaitedFontNotice(fonts.awaited()));
    /* Issue #907 - a question put aside is not asked again for the same fonts,
       in the next document either. */
    const { askable, use: useComputerFonts } = fonts.computer;
    const [putAside, setPutAside] = createSignal<readonly string[]>([]);
    const replacedFonts = createMemo(
        () => {
            const names = fonts.replaced().filter((name) => !putAside().includes(name));
            return replacedFontNotice(names, askable());
        },
        undefined,
        { equals: (a, b) => a?.title === b?.title && a?.detail === b?.detail },
    );
    /* Issue #1306 - dismissed per document. */
    const [refusedDismissed, setRefusedDismissed] = createSignal<RefusedFont[]>();
    const refusedFont = () => {
        const { refused } = fonts.documentFonts();
        const notice = refused === refusedDismissed() ? undefined : refusedFontNotice(refused);
        return notice ? [notice] : [];
    };
    /* Issue #190 - dismissed per export: the next incomplete one shows
       again. */
    const [exportDismissed, setExportDismissed] = createSignal<ExportNote[] | undefined>(
        undefined,
    );
    /* Issue #1058 - dismissed until the other tab lets go of the file. */
    const { elsewhere } = openFilesFor(engine);
    const [elsewhereDismissed, setElsewhereDismissed] = createSignal(false);
    createEffect(() => {
        if (elsewhere() === undefined) setElsewhereDismissed(false);
    });
    const notices = createMemo(() => {
        const options: RecoveryNoticeOptions = {};
        if (props.formatTime) options.formatTime = props.formatTime;
        const recovery =
            dismissed() === state.lastRecovery() && state.lastRecovery() !== undefined
                ? []
                : recoveryNotices(state.lastRecovery(), options);
        const renderer =
            rendererDismissed() === state.rendererChoice()
                ? []
                : rendererNotice(state.rendererChoice(), state.rendererDowngrade());
        /* Issue #390 - the typed `CheckpointState`: a failed checkpoint, or
           (worse) a failed command journal. */
        const health = state.checkpointState();
        const checkpoint = checkpointDismissed()
            ? []
            : checkpointNotices(!health.ok, health.journalFailing);
        const previous =
            newestPrevious() > previousDismissed()
                ? previousSessionNotice(state.previousSessions(), options)
                : [];
        const saved = saveDismissed() === state.lastSaveNotes() ? [] : saveNews();
        const pasted =
            pasteDismissed() === state.lastPasteNotes() ? [] : pasteNotices(state.lastPasteNotes());
        const exported =
            exportDismissed() === state.lastExportNotes()
                ? []
                : exportNotices(state.lastExportNotes());
        return [
            ...previous,
            ...recovery,
            ...renderer,
            ...checkpoint,
            ...(elsewhereDismissed() ? [] : openElsewhereNotice(elsewhere())),
            ...saved,
            ...exported,
            ...pasted,
            ...awaitedFont.shown(),
            ...missingFont.shown(),
            ...[replacedFonts(), fontFilesNotice(fontFiles(), lacking())].flatMap(
                (notice) => notice ?? [],
            ),
            ...refusedFont(),
        ];
    });
    const visible = createMemo(() => notices().length > 0);

    return (
        <Show when={visible()}>
            <div
                class="nge-recovery-banner"
                role="alert"
                data-kinds={notices()
                    .map((n) => n.kind)
                    .join(' ')}
            >
                <span class="nge-recovery-banner__icon" aria-hidden="true">
                    !
                </span>
                <div class="nge-recovery-banner__body">
                    <For each={notices()}>
                        {(notice) => (
                            <section
                                class="nge-recovery-banner__notice"
                                data-kind={notice.kind}
                            >
                                <strong class="nge-recovery-banner__title">
                                    {notice.title}
                                </strong>
                                <p class="nge-recovery-banner__detail">{notice.detail}</p>
                                <Show when={notice.lines}>
                                    {(lines) => (
                                        <ul class="nge-recovery-banner__lines">
                                            <For each={lines()}>{(l) => <li>{l}</li>}</For>
                                        </ul>
                                    )}
                                </Show>
                                <Show when={notice.action}>
                                    {(action) => (
                                        <p class="nge-recovery-banner__action">{action()}</p>
                                    )}
                                </Show>
                                <Show
                                    when={
                                        notice.kind === 'renderer-downgrade' &&
                                        cmd.canRetryGpuRenderer
                                    }
                                >
                                    <div class="nge-recovery-banner__choices">
                                        <button
                                            class="nge-btn nge-recovery-banner__retry"
                                            type="button"
                                            onClick={() => void cmd.retryGpuRenderer()}
                                        >
                                            {t('Retry')}
                                        </button>
                                    </div>
                                </Show>
                                <Show
                                    when={
                                        notice.kind === 'missing-font' ||
                                        notice.kind === 'replaced-fonts'
                                    }
                                >
                                    <div class="nge-recovery-banner__choices">
                                        <Show when={askable()}>
                                            <button
                                                class="nge-btn nge-recovery-banner__use-fonts"
                                                type="button"
                                                onClick={() => void useComputerFonts()}
                                            >
                                                {t("Use this computer's fonts")}
                                            </button>
                                        </Show>
                                        <AddFontFiles
                                            label={
                                                adding() === undefined
                                                    ? t('Choose a font file…')
                                                    : t('Adding…')
                                            }
                                            busy={adding() !== undefined}
                                            onFiles={(files) => void addFonts(files, notice.kind)}
                                        />
                                    </div>
                                </Show>
                                <Show when={notice.kind === 'previous-session'}>
                                    <For each={state.previousSessions()}>
                                        {(entry) => (
                                            <div
                                                class="nge-recovery-banner__choices"
                                                role="group"
                                                aria-labelledby={`${uid}-${entry.id}`}
                                                data-session-id={entry.id}
                                            >
                                                <KeptDocument
                                                    id={`${uid}-${entry.id}`}
                                                    entry={entry}
                                                    lastEdit={
                                                        state.previousSessions().length > 1
                                                            ? (props.formatTime ?? localTime)(
                                                                  entry.lastEditAt ??
                                                                      entry.archivedAt,
                                                              )
                                                            : undefined
                                                    }
                                                />
                                                <button
                                                    class="nge-btn nge-recovery-banner__recover"
                                                    type="button"
                                                    disabled={busy()}
                                                    onClick={() => void decide('recover', entry.id)}
                                                >
                                                    {t('Recover')}
                                                </button>
                                                <button
                                                    class="nge-btn nge-recovery-banner__discard"
                                                    type="button"
                                                    disabled={busy()}
                                                    onClick={() => void decide('discard', entry.id)}
                                                >
                                                    {t('Discard')}
                                                </button>
                                            </div>
                                        )}
                                    </For>
                                    <Show when={decisionError()}>
                                        {(message) => (
                                            <p class="nge-recovery-banner__error" role="status">
                                                {message()}
                                            </p>
                                        )}
                                    </Show>
                                </Show>
                            </section>
                        )}
                    </For>
                </div>
                <button
                    class="nge-btn nge-recovery-banner__dismiss"
                    type="button"
                    aria-label={t('Dismiss recovery notice')}
                    onClick={() => {
                        setDismissed(() => state.lastRecovery());
                        setRendererDismissed(() => state.rendererChoice());
                        setCheckpointDismissed(true);
                        setHeard((all) => [...all, ...saveNews().map((n) => n.title)]);
                        setSaveDismissed(() => state.lastSaveNotes());
                        setPasteDismissed(() => state.lastPasteNotes());
                        awaitedFont.dismiss();
                        missingFont.dismiss();
                        setFontFiles([]);
                        setPutAside((names) => [...names, ...fonts.replaced()]);
                        setRefusedDismissed(fonts.documentFonts().refused);
                        setExportDismissed(() => state.lastExportNotes());
                        setElsewhereDismissed(true);
                        setPreviousDismissed(newestPrevious());
                        void engine.dismissPreviousSessions?.();
                    }}
                >
                    {t('Dismiss')}
                </button>
            </div>
        </Show>
    );
};
