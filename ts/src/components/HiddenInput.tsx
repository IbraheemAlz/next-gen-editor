/* Phase 4 §6 — hidden textarea: the OS text-input surface.
 *
 * The textarea owns IME composition, keyboard repeat, and OS shortcuts. It is
 * positioned at the caret (so IME popups anchor correctly), kept invisible
 * (opacity 0.01 — not 0; Safari drops events on opacity:0) and click-through
 * (pointer-events:none). `beforeinput` is captured and mapped to engine
 * commands; the textarea itself never accumulates text. */
import { createEffect, onCleanup, onMount } from 'solid-js';
import {
    DirectionKeys,
    forMenu,
    formatPainterFor,
    headingShortcut,
    nextDocumentFor,
    onApple,
    onUiRequest,
    requestUi,
    shortcutChord,
    t,
    writesFromTheRight,
    type EngineHandle,
} from '@nge/core';
import { linkDialogFor, pictureToolsFor, switchCaretReading } from '@nge/ui';
import { nudgedOffset } from '@nge/ui/picture-model';
import type { EngineClient } from '../engine/engine-client';
import type { Command, Event, MoveDirection } from '../engine/types';
import type { EngineStore } from '../state/engine-store';
import {
    activeStoryForKeys,
    editingStoryForPointer,
    equationForKeys,
    fieldCodeViewForKeys,
    sameImageAddr,
    selectImage,
    selectedImageForKeys,
    type SelectedImageForKeys,
} from '../state/engine-store';
import { followLinkAtCaret } from '../input/link-follow';
import { editShortcut } from '../input/edit-shortcuts';
import { planInput } from '../input/input-types';
import { createPostOrder, type PastePlace } from '../input/post-order';
import {
    pictureSelection,
    planImageKey,
    runImageKey,
    type PictureView,
} from '../input/image-keys';
import {
    ClipboardReadError,
    PasteTooLargeError,
    ClipboardWriteError,
    CutNotDeletedError,
    asCut,
    copy,
    cut,
    isEmptyPayload,
    paste,
    writeSync,
    type PasteClient,
    type PasteOptions,
} from '../input/clipboard';
import { createClipboardPrefetch } from '../input/clipboard-cache';
import { devHooksEnabled, installDevHook } from '../dev-hooks';

/** Issue #789 — a page of scrolling keeps this much of the old view, CSS px
 *  (about two lines). */
const PAGE_SCROLL_OVERLAP_PX = 40;

/** Issue #675 — how long Ctrl+Shift+V waits for the browser's `paste` event.
 *  Chrome on a Mac sends it by way of its menu; Safari sends none. */
const PASTE_EVENT_MS = 300;

/** Keys that lead from one control to the next, or say nothing alone. */
const MOVES_FOCUS: ReadonlySet<string> = new Set(['Tab', 'Shift', 'Alt', 'AltGraph', 'Escape']);

export function HiddenInput(props: {
    client: EngineClient;
    store: EngineStore;
    /** There is an engine, and it has its fonts and pages. */
    engineReady: boolean;
    /** Whether a key that is nobody's belongs to the document (#1155). */
    takesStrayKeys: () => boolean;
}) {
    let ref: HTMLTextAreaElement | undefined;

    /* Issue #675 — every command of a key goes through here, so that none
       overtakes a paste that is still reading its data. */
    const order = createPostOrder();
    const post = (cmd: Command): Promise<Event> =>
        order.run(() => props.client.dispatch(cmd), cmd);
    /* Issue #259 — another document is on its way: what is typed from now on is
       for that one, however long its file takes to read. */
    const next = nextDocumentFor(props.client);
    createEffect(() => {
        if (next.coming()) onCleanup(order.patientPlace().leave);
    });
    /* Issue #98 — nobody stops typing because the engine crashed: the keys wait
       for the next one, and its caret stands where the last one's stood. */
    createEffect(() => (props.engineReady ? order.release() : order.hold()));
    props.client.typedAhead = () => order.ahead;
    props.client.typedForNext = () => order.forNext;
    onCleanup(() => {
        props.client.typedAhead = () => [];
        props.client.typedForNext = () => 0;
    });

    const linkDialog = linkDialogFor(props.client as unknown as EngineHandle);
    /* Issue #789 — Tab / Shift+Tab and PageUp / PageDown with a picture
       selected go to the next one / move the view, never the caret; the
       arrows move a floating one (issue #853). */
    const pictureTools = pictureToolsFor(props.client);
    const viewport = (): HTMLElement | null | undefined =>
        ref?.closest<HTMLElement>('.editor-viewport');
    const pictureView: PictureView = {
        step: (forward) => {
            void props.store
                .stepSelectedImage(forward, () => {
                    viewport()
                        ?.querySelector('.image-handles')
                        ?.scrollIntoView({ block: 'nearest', inline: 'nearest' });
                })
                .catch((err: unknown) => console.error('select picture failed', err));
        },
        scrollPage: (forward) => {
            const v = viewport();
            if (!v) return;
            const page = Math.max(v.clientHeight - PAGE_SCROLL_OVERLAP_PX, v.clientHeight / 2);
            v.scrollTop += forward ? page : -page;
        },
        nudge: (dx, dy, fine) => {
            const p = pictureTools.picture();
            if (!p?.floating) return;
            void pictureTools.change({ offset: nudgedOffset(p.offset, dx, dy, fine) });
        },
    };

    /* Track the textarea to the caret so OS IME popups anchor at the caret. */
    createEffect(() => {
        const c = props.store.caret();
        if (ref && c) {
            ref.style.left = `${c.x}px`;
            ref.style.top = `${c.y}px`;
            ref.style.height = `${c.h}px`;
        }
    });

    /* Issue #510 — `preventScroll`: the textarea sits at the CARET, so a
       plain `focus()` scrolled `.editor-viewport` back to the caret on
       every refocus. A double-click in the footer band of a page scrolled
       to its bottom lost its second half that way: the first press was
       swallowed by the band gate, its pointerup re-grabbed focus and
       jumped the view to the caret at the top of the page, and the second
       press + `dblclick` landed on the body under the pointer (a word
       selection instead of entering the footer). Keeping the caret in
       view is the caret reveal's job (`CaretReveal`, issue #387), which
       knows when the user asked for it. */
    const focus = (): void => ref?.focus({ preventScroll: true });
    const behindDialog = (): boolean => document.querySelector('[aria-modal="true"]') !== null;

    /* Focus stewardship (issues #35/#49). A canvas click blurs focus to
       <body> via the mousedown default, so the textarea re-grabs it on
       pointerup — but it must never steal focus from a control the user
       is actually interacting with. Skip the re-grab when the pointerup
       lands on (or inside) a focus-owning surface: form controls, their
       labels, editable regions, and open dialogs/popovers. Plain buttons
       are deliberately NOT exempt — after a toolbar button click (Bold,
       alignment, …) typing must continue into the document, which is
       exactly the re-grab; buttons inside dialogs are covered by the
       [role="dialog"] ancestor test. */
    const FOCUS_SINK =
        'input, textarea, select, option, label, ' +
        '[contenteditable="true"], [role="dialog"], .nge-dialog-overlay, ' +
        /* Issue #845 — a click in the Navigation pane keeps the focus there. */
        '.nge-navigation';
    const inSink = (at: EventTarget | null): boolean =>
        at instanceof Element && at.closest(FOCUS_SINK) !== null;
    /* Issue #1136 — the pointers whose press began in such a surface: the
       text of a box is marked by dragging, and the button comes up over the
       page or outside the window. The box still has the keys then. */
    const fromSink = new Set<number>();
    const onPointerDown = (e: PointerEvent): void => {
        loseDirectionKeys();
        if (inSink(e.target)) fromSink.add(e.pointerId);
        else fromSink.delete(e.pointerId);
    };
    const onPointerCancel = (e: PointerEvent): void => {
        fromSink.delete(e.pointerId);
    };
    const onPointerUp = (e: PointerEvent): void => {
        const began = fromSink.delete(e.pointerId);
        const ended = inSink(e.target);
        if (began && ended) return;
        /* Only one end of the drag lies there: whoever has the focus decides. */
        if ((began || ended) && inSink(document.activeElement)) return;
        /* A right click opens a menu while the button is still down (Linux,
           macOS): the keys are the menu's now. */
        if (forMenu(e) && document.activeElement?.closest('[role="menu"]')) return;
        focus();
    };
    /* On window re-focus the browser restores the pre-blur activeElement
       (possibly a dialog field) — only re-grab when nothing else holds
       focus, otherwise the restore is immediately undone. */
    const onWindowFocus = (): void => {
        const a = document.activeElement;
        if ((!a || a === document.body || a === ref) && !behindDialog()) focus();
    };
    /* Issue #1155 — the button that had the focus went with its notice, its card
       or its row: a key that is nobody's belongs to the document. What moves the
       focus on from there stays the browser's. */
    const onStrayKey = (e: KeyboardEvent): void => {
        if (e.target !== document.body || MOVES_FOCUS.has(e.key)) return;
        if (props.takesStrayKeys() && !behindDialog()) focus();
    };
    onMount(() => {
        focus();
        document.addEventListener('keydown', onStrayKey, true);
        /* In the capture phase: a box may stop a press at itself. */
        document.addEventListener('pointerdown', onPointerDown, true);
        document.addEventListener('pointercancel', onPointerCancel);
        document.addEventListener('pointerup', onPointerUp);
        window.addEventListener('focus', onWindowFocus);
    });
    onCleanup(() => {
        document.removeEventListener('keydown', onStrayKey, true);
        document.removeEventListener('pointerdown', onPointerDown, true);
        document.removeEventListener('pointercancel', onPointerCancel);
        document.removeEventListener('pointerup', onPointerUp);
        window.removeEventListener('focus', onWindowFocus);
    });

    /* The composed text the engine last saw (`UPDATE_COMPOSITION`). */
    let composed = '';
    const onCompositionStart = (): void => {
        composed = '';
        /* Issue #64 — anchor at the engine's live caret (`at:
           undefined`); the UI mirror may still hold the pre-click
           position. Always, as the update and the end are (issue #673). */
        void post({ type: 'BEGIN_COMPOSITION', at: undefined });
    };
    const onCompositionUpdate = (e: CompositionEvent): void => {
        composed = e.data;
        void post({
            type: 'UPDATE_COMPOSITION',
            text: e.data,
            target_range: undefined,
        });
    };
    const onCompositionEnd = (e: CompositionEvent): void => {
        /* Epic #555 row 37 (memo §10) — `compositionend.data` IS the
           commit. A cancelled composition (Escape in the IME) ends with
           empty data and no final `compositionupdate`, so committing the
           last UPDATE's text inserted what the user had just thrown away
           (and replaced the selection with it). Hand the engine the final
           text first; an empty commit leaves the document and the
           selection as they were before the composition. */
        if (e.data !== composed) {
            composed = e.data;
            void post({
                type: 'UPDATE_COMPOSITION',
                text: e.data,
                target_range: undefined,
            });
        }
        void post({ type: 'END_COMPOSITION', commit: true });
        if (ref) ref.value = '';
    };

    const onBeforeInput = (e: InputEvent): void => {
        if (e.isComposing) return; /* the composition handlers own this */
        e.preventDefault();
        /* Every mapped command is caret-relative and resolves against the
           engine's LIVE selection (#53/#64). So none waits until this page has
           heard of a caret: what is typed first counts too (#259). */
        const { start, end } = props.store.selection().range;
        const plan = planInput(e, JSON.stringify(start) !== JSON.stringify(end));
        if (plan.kind === 'post') for (const cmd of plan.commands) void post(cmd);
        else if (plan.kind === 'refuse') props.store.setUiError(plan.why);
        if (ref) ref.value = '';
    };

    /* Issue #1267 — Ctrl and a Shift key alone. */
    const directionKeys = new DirectionKeys();
    const loseDirectionKeys = (): void => directionKeys.forget();
    const onKeyUp = (e: KeyboardEvent): void => {
        const direction = directionKeys.up(e);
        if (!direction || onApple()) return;
        const bothWays =
            writesFromTheRight() ||
            document.querySelector('.a11y-mirror [dir="rtl"]') !== null;
        if (bothWays) {
            void post({ type: 'SET_PARAGRAPH_DIRECTION', direction });
        }
    };

    const onKeyDown = (e: KeyboardEvent): void => {
        if (e.isComposing) return loseDirectionKeys();
        directionKeys.down(e);

        /* Issue #847 — Escape puts an armed Format Painter down, before it
           means anything else (leave the picture, leave the header). */
        if (e.key === 'Escape' && formatPainterFor(props.client).cancel()) {
            e.preventDefault();
            return;
        }

        const shortcut = editShortcut(e);
        if (shortcut === 'link') {
            e.preventDefault();
            linkDialog.show();
            return;
        }
        if (shortcut === 'screen-reader') {
            e.preventDefault();
            switchCaretReading();
            return;
        }
        if (shortcut === 'follow-link') {
            e.preventDefault();
            const explain = (): void => requestUi(props.client, 'link-card');
            void followLinkAtCaret(props.client, explain).catch((err: unknown) =>
                console.error('follow link failed', err),
            );
            return;
        }

        /* Issues #554 / #789 / #1024 — with a picture selected, the keys that
           move mean something of their own (`input/image-keys.ts`). Every
           other key goes its ordinary way, and the engine applies it to the
           picture. The commands are posted synchronously, ahead of whatever
           the key causes further down, so the engine takes them in key order.
           The story is the one the next command runs in: a click that is
           still entering the picture's story counts as entered. */
        const picture = selectedImageForKeys();
        if (picture) {
            const outcome = runImageKey(
                planImageKey(e, picture),
                picture,
                { dispatch: post },
                activeStoryForKeys(),
                (what, err) => console.error(`${what} failed`, err),
                pictureView,
            );
            if (outcome === 'consumed') {
                e.preventDefault();
                return;
            }
        }

        /* Escape goes one step out of what the caret is in: an equation (issue
           #898), the text of a text box and then the box (#167), a note, back to
           its reference (#133), a header or footer (#39). The engine says which:
           the page may not have heard yet that the note is there. Lives HERE,
           not on a second window-level listener: Dialog.tsx's own Escape handler
           doesn't stopPropagation, so a global one would leave the header, too,
           when a dialog closes. */
        if (e.key === 'Escape' && (equationForKeys() !== false || editingStoryForPointer())) {
            e.preventDefault();
            void post({ type: 'STEP_OUT' });
            return;
        }

        /* Issue #133 — Ctrl+F8 as in Word for the web: from a reference to
           its note, and back. */
        if (e.key === 'F8' && (e.ctrlKey || e.metaKey) && !e.shiftKey && !e.altKey) {
            e.preventDefault();
            void post({ type: 'GO_TO_NOTE' });
            return;
        }

        /* Issue #77 — F9 updates every field; Alt+F9 toggles the
           field-code view (Word parity). Both are engine state: the
           toggle flips the last broadcast flag, and the reply's
           `SelectionChanged.field_code_view` re-syncs every mirror. */
        if (e.key === 'F9' && !e.ctrlKey && !e.metaKey && !e.shiftKey) {
            e.preventDefault();
            if (e.altKey) {
                void post({
                    type: 'SET_FIELD_CODE_VIEW',
                    enabled: !fieldCodeViewForKeys(),
                });
            } else {
                void post({ type: 'UPDATE_FIELDS' });
            }
            return;
        }

        /* Issue #678 - Ctrl / Cmd as a shortcut chord. AltGr reaches the
           page as Ctrl+Alt on Windows and types a character, so no branch
           below reads `ctrlKey` for a shortcut on its own. */
        const chord = shortcutChord(e);

        /* Arrow keys: caret motion. Shift extends the selection
           (anchor stays put); Ctrl/Cmd promotes ArrowLeft/Right to
           word-jump (`WordLeft`/`WordRight`) and ArrowUp/Down to the
           paragraph jump (`ParagraphUp` = this paragraph's start, else
           the previous one's; `ParagraphDown` = the next paragraph's
           start — issue #739, Word for the web). preventDefault stops
           the textarea from scrolling its own (empty) viewport. An arrow
           that is a shortcut of its own (issue #1240, Alt+Shift+Up) waits
           for its branch below. */
        const wordJump = chord === 'ctrl';
        const arrow: MoveDirection | undefined =
            e.key === 'ArrowUp'
                ? wordJump
                    ? 'ParagraphUp'
                    : 'Up'
                : e.key === 'ArrowDown'
                  ? wordJump
                      ? 'ParagraphDown'
                      : 'Down'
                  : e.key === 'ArrowLeft'
                    ? wordJump
                        ? 'WordLeft'
                        : 'Left'
                    : e.key === 'ArrowRight'
                      ? wordJump
                          ? 'WordRight'
                          : 'Right'
                      : undefined;
        if (arrow && shortcut === undefined) {
            e.preventDefault();
            void post({
                type: 'MOVE_CARET',
                direction: arrow,
                extend: e.shiftKey,
            });
            return;
        }

        /* Home / End. Ctrl/Cmd promotes line-bounded motion to document
           bounds (`DocHome` / `DocEnd`). Shift extends as with arrows.
           Issue #462 — PageDown / PageUp move one viewport height; the
           engine lays out past the lazy band itself before resolving any
           of these, so a burst never stops at the band's edge. */
        const docJump = chord === 'ctrl';
        const lineMotion: MoveDirection | undefined =
            e.key === 'Home'
                ? docJump
                    ? 'DocHome'
                    : 'LineHome'
                : e.key === 'End'
                  ? docJump
                      ? 'DocEnd'
                      : 'LineEnd'
                  : e.key === 'PageDown' && !docJump
                    ? 'PageDown'
                    : e.key === 'PageUp' && !docJump
                      ? 'PageUp'
                      : undefined;
        if (lineMotion) {
            e.preventDefault();
            void post({
                type: 'MOVE_CARET',
                direction: lineMotion,
                extend: e.shiftKey,
            });
            return;
        }

        /* Tab — context-sensitive (Ctrl+Tab still falls through to the
           textarea default), decided by the ENGINE (issue #664): one
           `TAB_KEY`, resolved against the engine's live selection — at a
           list item's START it demotes / promotes (issue #42; on a list's
           first item the whole list moves, issue #768), also in a table
           cell; elsewhere in a cell it moves to the next / previous cell;
           otherwise Tab inserts a real `\t` that layout aligns to the
           ruler tab stops (inside a list item's text too, issue #768;
           Shift+Tab promotes a list item and does nothing in body text).
           The shell reads no state for it: its mirror of
           the last SELECTION_CHANGED lags the queue, so Enter then Tab
           used to demote the PREVIOUS list item. preventDefault stops the
           browser stealing Tab for focus navigation. */
        if (e.key === 'Tab' && !e.ctrlKey && !e.metaKey) {
            e.preventDefault();
            void post({ type: 'TAB_KEY', shift: e.shiftKey });
            return;
        }

        /* Shift+Enter — SOFT break. A <textarea> fires `insertLineBreak`
           for both Enter and Shift+Enter, so the two are indistinguishable
           at `beforeinput`; catch the soft break here (where `shiftKey` is
           visible), insert a U+2028 LINE SEPARATOR into the run (no
           paragraph split — the layout engine forces a new line on it),
           and preventDefault so the textarea's `insertLineBreak` does NOT
           also fire and split the paragraph. Plain Enter falls through to
           `onBeforeInput` → SPLIT_PARAGRAPH. Modifier+Enter (Ctrl/Alt) is
           left to its existing path. */
        if (
            e.key === 'Enter' &&
            e.shiftKey &&
            !e.ctrlKey &&
            !e.metaKey &&
            !e.altKey
        ) {
            e.preventDefault();
            /* Issue #53 — engine-live caret, not the async mirror. */
            void post({
                type: 'INSERT_TEXT',
                at: undefined,
                text: '\u2028',
            });
            return;
        }

        /* Issue #748 — Ctrl+Alt+1 / 2 / 3 (Cmd+Option on a Mac) apply
           Heading 1 / 2 / 3 (Word for the web; Google Docs agrees), and
           Ctrl+Alt+0 Normal. Posted synchronously with no range: the engine
           styles the paragraph of its LIVE caret, never the mirror's. */
        const heading = headingShortcut(e);
        if (heading) {
            e.preventDefault();
            void post({ type: 'APPLY_STYLE', range: undefined, style_id: heading });
            return;
        }
        /* The Ctrl / Cmd shortcuts (one table, `input/edit-shortcuts.ts`).
           Issue #848 — many are the browser's too (Ctrl+L the address bar,
           Ctrl+D a bookmark, Ctrl+R a reload), so the default is prevented
           for every row, also when the command will do nothing (a protected
           document). A press that is none of them - an AltGr character above
           all (issue #678) - is left alone: the textarea types it and
           `beforeinput` delivers it. Ctrl+V and Ctrl+Shift+V stay the
           browser's: it answers both with a `paste` event (`onPaste`). */
        if (!shortcut) return;
        if (shortcut === 'paste-plain') {
            onPlainPasteKey();
            return;
        }
        e.preventDefault();
        switch (shortcut) {
            case 'select-all':
                void post({ type: 'SELECT_ALL' });
                break;
            case 'undo':
                void post({ type: 'UNDO' });
                break;
            case 'redo':
                void post({ type: 'REDO' });
                break;
            case 'font-dialog':
            case 'formatting-marks':
            case 'new-comment':
                requestUi(props.client, shortcut);
                break;
            default:
                /* A formatting key — issue #286: posted synchronously with
                   NO state read. The engine resolves it against its own live
                   selection and style; the mirror lags the reply at typing
                   speed, so toggling against it lost the second Ctrl+B of
                   "Ctrl+B, type, Ctrl+B, type". */
                void post(shortcut);
        }
    };

    /* §12 — clipboard. The native copy/cut/paste events fire inside a
       user-gesture context, which the async navigator.clipboard API requires;
       preventDefault stops the textarea acting on its own (empty) content.

       Issue #48 — copy/cut can reject (`ClipboardWriteError`) when the
       browser blocks every write tier; the rejection MUST be observed
       and surfaced, never `void`-discarded. On a failed cut nothing was
       deleted (write-before-delete invariant in `input/clipboard.ts`). */
    /* Issue #57 — warm payload for the live selection, so copy/cut can
       write synchronously inside the trusted event. `?clipboardPrefetch=0`
       disables the prefetch (every copy then takes the async path). */
    /* Issue #389 - the kill switch is a build constant
       (`VITE_NGE_CLIPBOARD_PREFETCH=0`); the `?clipboardPrefetch=0` URL
       parameter is honoured only under the dev-hooks flag. */
    const prefetchEnabled =
        import.meta.env.VITE_NGE_CLIPBOARD_PREFETCH !== '0' &&
        !(
            devHooksEnabled() &&
            new URLSearchParams(window.location.search).get('clipboardPrefetch') === '0'
        );
    const prefetch = createClipboardPrefetch(props.client, props.store, prefetchEnabled);
    installDevHook('__clipboardPrefetch', prefetch);

    /* Issue #863 — the ribbon's Cut, Copy and Paste ask here too, without an
       event: then only the asynchronous clipboard is left. */
    const copyHere = (e?: ClipboardEvent): void => {
        e?.preventDefault();
        /* Issue #57 — cache hit: setData synchronously, no await, no
           focus dependency. A miss falls through to the #48 async path
           unchanged. */
        const hit = order.waiting ? undefined : prefetch.take();
        if (hit && (isEmptyPayload(hit) || (e && writeSync(props.client, e, hit)))) return;
        order.run(() => copy(props.client)).catch((err: unknown) => {
            /* Only a ClipboardWriteError means the BROWSER blocked the
               write — anything else is an engine/dispatch failure and
               must not be blamed on clipboard permissions. */
            props.store.setUiError(
                err instanceof ClipboardWriteError
                    ? t(
                          'Copy failed — the browser blocked clipboard access. Click the document and try again.',
                      )
                    : t('Copy failed — the editor could not read the selection.'),
            );
        });
    };
    const cutHere = (e?: ClipboardEvent): void => {
        e?.preventDefault();
        const reportCutFailure = (err: unknown): void => {
            /* ClipboardWriteError ⇒ the write was blocked and the delete
               was skipped (write-before-delete), so "nothing was deleted"
               is a guarantee. Issue #650 — CutNotDeletedError ⇒ the copy
               landed but the selection changed before the delete and the
               copied content could no longer be addressed: it stays put.
               Any other rejection may have come from the DELETE dispatch
               AFTER a successful write — stay vague. */
            props.store.setUiError(
                err instanceof ClipboardWriteError
                    ? t(
                          'Cut failed — the browser blocked clipboard access. Nothing was deleted; click the document and try again.',
                      )
                    : err instanceof CutNotDeletedError
                      ? t(
                            'Cut only copied — the selection changed before the cut text could be removed. It is on the clipboard and still in the document.',
                        )
                      : t('Cut failed — an editor error occurred.'),
            );
        };
        /* Issue #57 — cache hit: the synchronous write already succeeded
           when `writeSync` returns, so the delete may follow
           (write-before-delete holds). The cache is only trusted with no
           write in flight, so DELETE_AT_CARET removes exactly the range
           that was just written. */
        const hit = order.waiting ? undefined : prefetch.take();
        if (hit && isEmptyPayload(hit)) return;
        if (hit && e && writeSync(props.client, e, asCut(hit))) {
            props.client
                .dispatch({ type: 'DELETE_AT_CARET', forward: false, by_word: false })
                .catch(() => {
                    props.store.setUiError(t('Cut failed — an editor error occurred.'));
                });
            return;
        }
        order.run(() => cut(props.client)).catch(reportCutFailure);
    };
    /* Issue #789 — what is pasted REPLACES a picture the user has selected, as
       one undo step (Word for the web); one that was only just put in stays,
       and the paste goes behind it. The engine does that for text. A pasted
       picture file is an `INSERT_IMAGE`, which goes behind any selected
       picture: for a replacement the picture's place is selected as text in
       the task of the insert, so nothing can come between the two. */
    const pasteAt = async (
        place: PastePlace,
        opts: Pick<PasteOptions, 'data' | 'forcePlain'>,
    ): Promise<void> => {
        const picture = selectedImageForKeys();
        const own = picture !== undefined && !props.store.selectedImage()?.inserted;
        let replaced: SelectedImageForKeys | undefined;
        const client: PasteClient = {
            dispatch: (cmd, transfer) => {
                const reply = place.run(() => props.client.dispatch(cmd, transfer), cmd);
                place.leave();
                return reply;
            },
            reportPasteNotes: (notes) => props.client.reportPasteNotes(notes),
        };
        const reply = await paste(client, {
            ...opts,
            onComing: place.coming,
            onUnformatted: () =>
                props.store.setUiError(
                    t('Only the text was pasted — the copy is too large to keep its formatting.'),
                ),
            beforePicture: () =>
                void place.run(async () => {
                    /* The user may have left the picture while its file was read. */
                    const now = selectedImageForKeys();
                    if (!own || !now || !sameImageAddr(now, picture)) return;
                    replaced = picture;
                    await props.client.dispatch(pictureSelection(picture));
                }),
        });
        /* Refused (a protected document), and nothing was done since. */
        if (replaced && reply?.type === 'ERROR' && props.client.writesInFlight === 0) {
            void selectImage(props.client, replaced);
        }
    };
    /* Issue #675 — a paste has its place among the commands from the moment it
       is asked for. The text of a `paste` event is posted in the event's own
       task; a picture, or a clipboard the browser has to be asked for, once it
       is read, and the keys pressed meanwhile come behind it. */
    const pasteHere = (
        opts: Pick<PasteOptions, 'data' | 'forcePlain'>,
        place: PastePlace = order.place(),
    ): void => {
        pasteAt(place, opts)
            .catch((err: unknown) => {
                props.store.setUiError(
                    err instanceof ClipboardReadError
                        ? t(
                              'Paste failed — the browser did not let the page read the clipboard. ' +
                                  'Allow it, or press {keys} in the document.',
                              { keys: onApple() ? '⌘V' : 'Ctrl+V' },
                          )
                        : t(
                              err instanceof PasteTooLargeError
                                  ? 'Paste failed — the copy is too large. Copy it in smaller parts.'
                                  : 'Paste failed — an editor error occurred.',
                          ),
                );
            })
            .finally(() => place.leave());
    };
    /* Ctrl+Shift+V is the browser's key too: its `paste` event brings the plain
       text along, asks for no permission and comes before the next key. So the
       key only says what the event that follows it is. Where none follows, the
       clipboard is read by hand, in the place the key took. */
    const plainPastes: Array<{ place: PastePlace; byHand: ReturnType<typeof setTimeout> }> = [];
    const onPlainPasteKey = (): void => {
        const place = order.place();
        const byHand = setTimeout(() => {
            plainPastes.shift();
            pasteHere({ forcePlain: true }, place);
        }, PASTE_EVENT_MS);
        plainPastes.push({ place, byHand });
    };
    onCleanup(() => plainPastes.forEach((key) => clearTimeout(key.byHand)));
    const onPaste = (e: ClipboardEvent): void => {
        e.preventDefault();
        const plain = plainPastes.shift();
        clearTimeout(plain?.byHand);
        /* Issue #613 — the event's own `clipboardData` carries every
           flavour (a screenshot's picture file, Word's raw HTML); it is
           readable only now, inside the event. */
        pasteHere({ data: e.clipboardData, forcePlain: plain !== undefined }, plain?.place);
    };
    const answers = {
        cut: () => cutHere(),
        copy: () => copyHere(),
        paste: () => pasteHere({}),
        'paste-text': () => pasteHere({ forcePlain: true }),
    } as const;
    for (const request of ['cut', 'copy', 'paste', 'paste-text'] as const) {
        onCleanup(onUiRequest(props.client, request, answers[request]));
    }

    return (
        <textarea
            ref={ref}
            class="hidden-input"
            /* `aria-hidden` removed — browsers warn (and the WAI-ARIA spec
               forbids) hiding a focused element from AT. The textarea
               holds the OS text-input focus continuously; the canonical
               AT surface is the visually-hidden `AccessibilityTree`
               component rendered separately, not this one-shot input
               buffer (cleared on every keystroke). `aria-label` gives
               AT a one-word identifier instead of "edit, blank". */
            aria-label={t('editor input')}
            /* Focus hand-back hook — `@nge/ui`'s focusEditorInput()
               (Ruler drag-end, Dialog close, comment-draft close) targets
               `textarea[data-nge-hidden-input]` to return typing focus to
               the document. The SDK's EditorSurface exposes the same hook
               as `#nge-hidden-input`. */
            data-nge-hidden-input=""
            /* Issue #389 - passive, observable state (not a capability). */
            data-clipboard-prefetch={prefetchEnabled ? 'on' : 'off'}
            tabindex="-1"
            autocomplete="off"
            autocapitalize="off"
            spellcheck={false}
            onCompositionStart={onCompositionStart}
            onCompositionUpdate={onCompositionUpdate}
            onCompositionEnd={onCompositionEnd}
            onBeforeInput={onBeforeInput}
            onKeyDown={onKeyDown}
            onKeyUp={onKeyUp}
            onBlur={loseDirectionKeys}
            onCopy={copyHere}
            onCut={cutHere}
            onPaste={onPaste}
        />
    );
}
