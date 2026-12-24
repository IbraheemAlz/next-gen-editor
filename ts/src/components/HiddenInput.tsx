/* Phase 4 §6 — hidden textarea: the OS text-input surface.
 *
 * The textarea owns IME composition, keyboard repeat, and OS shortcuts. It is
 * positioned at the caret (so IME popups anchor correctly), kept invisible
 * (opacity 0.01 — not 0; Safari drops events on opacity:0) and click-through
 * (pointer-events:none). `beforeinput` is captured and mapped to engine
 * commands; the textarea itself never accumulates text. */
import { createEffect, onCleanup, onMount } from 'solid-js';
import {
    formatPainterFor,
    headingShortcut,
    onUiRequest,
    requestUi,
    shortcutChord,
    type EngineHandle,
} from '@nge/core';
import { linkDialogFor, pictureToolsFor } from '@nge/ui';
import { nudgedOffset } from '@nge/ui/picture-model';
import type { EngineClient } from '../engine/engine-client';
import type { Command, Event, MoveDirection } from '../engine/types';
import type { EngineStore } from '../state/engine-store';
import {
    activeStoryForKeys,
    clearSelectedImage,
    coversPicture,
    editingStoryForPointer,
    fieldCodeViewForKeys,
    leaveImageSelection,
    pictureJustInserted,
    sameImageAddr,
    selectImage,
    selectedImageForKeys,
    type SelectedImageForKeys,
} from '../state/engine-store';
import { followLinkAtCaret } from '../input/link-follow';
import { editShortcut } from '../input/edit-shortcuts';
import {
    isModifierOnly,
    pasteOver,
    pictureSelection,
    planImageKey,
    runImageKey,
    selectsPicture,
    storyMatches,
    type PictureView,
} from '../input/image-keys';
import {
    ClipboardWriteError,
    CutNotDeletedError,
    copy,
    cut,
    isEmptyPayload,
    paste,
    writeSync,
    type PasteOptions,
} from '../input/clipboard';
import { createClipboardPrefetch } from '../input/clipboard-cache';
import { placeCaretForTyping } from '../input/typing-caret';
import { devHooksEnabled, installDevHook } from '../dev-hooks';

/** Map a non-composition `InputEvent` to an engine command. */
function mapInputEventToCommand(e: InputEvent): Command | null {
    switch (e.inputType) {
        case 'insertText':
            /* Issue #53 — `at: undefined` = "at the engine's live
               caret". The UI-side mirror only updates when
               SELECTION_CHANGED lands, so a keystroke racing a click's
               caret placement would otherwise carry the previous
               position into the queue. */
            return e.data ? { type: 'INSERT_TEXT', at: undefined, text: e.data } : null;
        /* A <textarea> fires `insertLineBreak` for Enter; Shift+Enter is
           intercepted earlier in `onKeyDown` (soft break) and never reaches
           here. `insertParagraph` is contenteditable semantics. The document
           model has only paragraphs, so a hard Enter splits the block. */
        case 'insertParagraph':
        case 'insertLineBreak':
            /* Issue #64 — split at the engine's live caret, same
               reasoning as INSERT_TEXT above. */
            return { type: 'SPLIT_PARAGRAPH', at: undefined };
        case 'deleteContentBackward':
            return { type: 'DELETE_AT_CARET', forward: false, by_word: false };
        case 'deleteContentForward':
            return { type: 'DELETE_AT_CARET', forward: true, by_word: false };
        case 'deleteWordBackward':
            return { type: 'DELETE_AT_CARET', forward: false, by_word: true };
        case 'deleteWordForward':
            return { type: 'DELETE_AT_CARET', forward: true, by_word: true };
        default:
            /* insertFromPaste → clipboard handler (D4.9); others ignored. */
            return null;
    }
}

/** Issue #789 — a page of scrolling keeps this much of the old view, CSS px
 *  (about two lines). */
const PAGE_SCROLL_OVERLAP_PX = 40;

/** The shortcut commands that put a character where the user types. */
const TYPES_AT_CARET: ReadonlySet<Command['type']> = new Set([
    'INSERT_TEXT',
    'INSERT_PAGE_BREAK',
    'INSERT_COLUMN_BREAK',
]);

export function HiddenInput(props: { client: EngineClient; store: EngineStore }) {
    let ref: HTMLTextAreaElement | undefined;

    /* Issue #846 — a selected picture is the shell's; the link dialog and
       the key that follows a link ask the engine about its selection. */
    const linkDialog = linkDialogFor(props.client as unknown as EngineHandle);
    const handOverPicture = (): void => {
        const img = selectedImageForKeys();
        if (!img || !storyMatches(img, activeStoryForKeys())) return;
        void props.client.dispatch(pictureSelection(img)).catch((err: unknown) => {
            console.error('select the picture failed', err);
        });
    };
    linkDialog.beforeShow = handOverPicture;
    /* Issue #789 — Tab / Shift+Tab and PageUp / PageDown with a picture
       selected move the object selection / the view, never the caret; so do
       the arrows with a floating one (issue #853). */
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
    /* Undo and redo keys the engine has not answered yet. */
    let historyKeys = 0;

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
    const onPointerUp = (e: PointerEvent): void => {
        const t = e.target;
        if (t instanceof Element && t.closest(FOCUS_SINK)) return;
        focus();
    };
    /* On window re-focus the browser restores the pre-blur activeElement
       (possibly a dialog field) — only re-grab when nothing else holds
       focus, otherwise the restore is immediately undone. */
    const onWindowFocus = (): void => {
        const a = document.activeElement;
        if (!a || a === document.body || a === ref) focus();
    };
    onMount(() => {
        focus();
        document.addEventListener('pointerup', onPointerUp);
        window.addEventListener('focus', onWindowFocus);
    });
    onCleanup(() => {
        document.removeEventListener('pointerup', onPointerUp);
        window.removeEventListener('focus', onWindowFocus);
    });

    /* The composed text the engine last saw (`UPDATE_COMPOSITION`). */
    let composed = '';
    const onCompositionStart = (): void => {
        composed = '';
        /* Issue #64 — anchor at the engine's live caret (`at:
           undefined`); the UI mirror may still hold the pre-click
           position. The mirror is only a readiness gate here. */
        if (props.store.caretLogical()) {
            void props.client.dispatch({ type: 'BEGIN_COMPOSITION', at: undefined });
        }
    };
    const onCompositionUpdate = (e: CompositionEvent): void => {
        composed = e.data;
        void props.client.dispatch({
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
            void props.client.dispatch({
                type: 'UPDATE_COMPOSITION',
                text: e.data,
                target_range: undefined,
            });
        }
        void props.client.dispatch({ type: 'END_COMPOSITION', commit: true });
        if (ref) ref.value = '';
    };

    const onBeforeInput = (e: InputEvent): void => {
        if (e.isComposing) return; /* the composition handlers own this */
        e.preventDefault();
        /* The mirror caret is only a readiness gate (no selection yet
           ⇒ nothing to edit); every mapped command is caret-relative and
           resolves against the engine's LIVE selection (#53/#64). */
        if (props.store.caretLogical()) {
            const cmd = mapInputEventToCommand(e);
            if (cmd) void props.client.dispatch(cmd);
        }
        if (ref) ref.value = '';
    };

    const onKeyDown = (e: KeyboardEvent): void => {
        if (e.isComposing) return;

        /* Issue #847 — Escape puts an armed Format Painter down, before it
           means anything else (leave the picture, leave the header). */
        if (e.key === 'Escape' && formatPainterFor(props.client).cancel()) {
            e.preventDefault();
            return;
        }

        /* Issue #44 — any real keyboard interaction (typing, navigation,
           deletion) means the user is working with the text caret, so
           deselect any inline image whose resize handles are showing.
           Bare modifier presses (Shift/Ctrl/Alt/Meta) are skipped so a
           Shift-in-preparation doesn't drop the selection.

           Issue #554 — object selection REPLACES the caret, so the key is
           first resolved against the picture: Delete / Backspace remove it,
           arrows collapse the selection to a caret at its edge (Up / Down
           then walk from the picture's own line), typing and Enter (#780)
           put the caret AFTER it, Escape / Home / End before it, Tab goes to
           the next picture and PageUp / PageDown scroll (#789) (see
           `input/image-keys.ts`). The commands
           are posted synchronously, ahead of any `beforeinput` this key
           causes, so the worker applies them in key order.

           Issues #506 / #789 — Ctrl+C / Ctrl+X / Ctrl+V keep the object
           selection (the copy / cut / paste handlers below act on the
           picture). A key that leaves it
           keeps the caret overlay hidden until the engine placed the caret,
           so the stale caret never flashes. The story is the one the next
           command runs in: a click that is still entering the picture's
           story counts as entered.

           Issue #848 — a formatting key formats the picture's own paragraph
           and keeps the object selection (`postFormatting`).

           Issue #846 — Ctrl+K before the picture's own keys: a selected
           picture stays selected and is what the link goes on. */
        const shortcut = editShortcut(e);
        if (shortcut === 'link') {
            e.preventDefault();
            linkDialog.show();
            return;
        }
        if (shortcut === 'follow-link') {
            e.preventDefault();
            handOverPicture();
            const explain = (): void => requestUi(props.client, 'link-card');
            void followLinkAtCaret(props.client, explain).catch((err: unknown) =>
                console.error('follow link failed', err),
            );
            return;
        }
        const formats = headingShortcut(e) !== undefined || typeof shortcut === 'object';
        /* Issue #853 — what undo and redo change is mostly what was done to
           the picture (a crop, a turn): it stays selected, unless their
           reply says that it was something else (`leavesPicture`). Before
           that reply nobody knows where the picture is, so any other key
           means the text. */
        const history = shortcut === 'undo' || shortcut === 'redo';
        if (!isModifierOnly(e.key) && !formats && !history) {
            const img = historyKeys === 0 ? selectedImageForKeys() : undefined;
            const res = img
                ? runImageKey(
                      planImageKey(e, img),
                      img,
                      props.client,
                      activeStoryForKeys(),
                      (what, err) => console.error(`${what} failed`, err),
                      pictureView,
                  )
                : undefined;
            if (!res?.keepObject) leaveImageSelection(res?.settled);
            if (res?.outcome === 'consumed') {
                e.preventDefault();
                return;
            }
        }

        /* Phase 3 (#39) — Esc leaves header/footer editing (Word
           parity). Lives HERE, not on a second window-level listener:
           HiddenInput already owns every editing-adjacent key, and
           Dialog.tsx's own Escape handler doesn't stopPropagation — a
           global listener would double-fire when a dialog closes while
           a story is active. */
        if (e.key === 'Escape' && editingStoryForPointer()) {
            e.preventDefault();
            void props.client.dispatch({ type: 'EXIT_HEADER_FOOTER' });
            return;
        }

        /* Issue #77 — F9 updates every field; Alt+F9 toggles the
           field-code view (Word parity). Both are engine state: the
           toggle flips the last broadcast flag, and the reply's
           `SelectionChanged.field_code_view` re-syncs every mirror. */
        if (e.key === 'F9' && !e.ctrlKey && !e.metaKey && !e.shiftKey) {
            e.preventDefault();
            if (e.altKey) {
                void props.client.dispatch({
                    type: 'SET_FIELD_CODE_VIEW',
                    enabled: !fieldCodeViewForKeys(),
                });
            } else {
                void props.client.dispatch({ type: 'UPDATE_FIELDS' });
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
           the textarea from scrolling its own (empty) viewport. */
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
        if (arrow) {
            e.preventDefault();
            void props.client.dispatch({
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
            void props.client.dispatch({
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
            void props.client.dispatch({ type: 'TAB_KEY', shift: e.shiftKey });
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
            const caret = props.store.caretLogical();
            if (caret) {
                /* Issue #53 — engine-live caret, not the async mirror. */
                void props.client.dispatch({
                    type: 'INSERT_TEXT',
                    at: undefined,
                    text: '\u2028',
                });
            }
            return;
        }

        /* Issue #748 — Ctrl+Alt+1 / 2 / 3 (Cmd+Option on a Mac) apply
           Heading 1 / 2 / 3 (Word for the web; Google Docs agrees), and
           Ctrl+Alt+0 Normal. Posted synchronously with no range: the engine
           styles the paragraph of its LIVE caret, never the mirror's. */
        const heading = headingShortcut(e);
        if (heading) {
            e.preventDefault();
            postFormatting({ type: 'APPLY_STYLE', range: undefined, style_id: heading });
            return;
        }
        /* The Ctrl / Cmd shortcuts (one table, `input/edit-shortcuts.ts`).
           Issue #848 — many are the browser's too (Ctrl+L the address bar,
           Ctrl+D a bookmark, Ctrl+R a reload), so the default is prevented
           for every row, also when the command will do nothing (a protected
           document). A press that is none of them - an AltGr character above
           all (issue #678) - is left alone: the textarea types it and
           `beforeinput` delivers it. The default Ctrl+V is handled by the
           `onPaste` handler below via the native `paste` event. */
        if (!shortcut) return;
        e.preventDefault();
        switch (shortcut) {
            case 'select-all':
                void props.client.dispatch({ type: 'SELECT_ALL' });
                break;
            case 'undo':
            case 'redo':
                historyKeys += 1;
                void props.client
                    .dispatch({ type: shortcut === 'undo' ? 'UNDO' : 'REDO' })
                    .finally(() => {
                        historyKeys -= 1;
                    });
                break;
            case 'paste-plain':
                /* Paste Special: Unformatted Text. Bypass the HTML path so
                   the engine sees only plain text (UX_BEHAVIOR_SPEC §V.2). */
                void pasteHere({ forcePlain: true });
                break;
            case 'font-dialog':
                requestUi(props.client, shortcut);
                break;
            default:
                /* A formatting key — issue #286: posted synchronously with
                   NO state read. The engine resolves it against its own live
                   selection and style; the mirror lags the reply at typing
                   speed, so toggling against it lost the second Ctrl+B of
                   "Ctrl+B, type, Ctrl+B, type". */
                postFormatting(shortcut);
        }
    };

    /* A formatting key with a picture object-selected means the paragraph
       the picture stands in, while the engine's caret is wherever it was
       before the click (issue #554): the picture becomes the engine's
       selection first, and stays selected. A key that types (a no-break
       space, a page or column break) types behind it, like a letter (issue
       #780). */
    const postFormatting = (cmd: Command): void => {
        const picture = selectedImageForKeys();
        if (TYPES_AT_CARET.has(cmd.type)) {
            if (!placeCaretForTyping(props.client)) return;
        } else if (picture && !selectPictureInEngine(picture)) {
            return;
        }
        void props.client.dispatch(cmd);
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

    /* Issue #506 — copy / cut with a picture object-selected act on the
       PICTURE: its sentinel becomes the engine's selection first (posted now,
       so it is queued ahead of the clipboard read), and the cache warmed for
       the previous text selection is skipped. Answers the engine's reply, or
       `null` when the picture cannot be addressed (a text-box picture outside
       the active story): then nothing is copied - never the stale text
       selection. */
    const selectPictureInEngine = (picture: SelectedImageForKeys): Promise<Event> | null => {
        if (!storyMatches(picture, activeStoryForKeys())) return null;
        return props.client.dispatch(pictureSelection(picture));
    };

    /* Issue #863 — the ribbon's Cut, Copy and Paste ask here too, without an
       event: then only the asynchronous clipboard is left. */
    const copyHere = (e?: ClipboardEvent): void => {
        e?.preventDefault();
        const picture = selectedImageForKeys();
        if (picture && !selectPictureInEngine(picture)) return;
        /* Issue #57 — cache hit: setData synchronously, no await, no
           focus dependency. A miss falls through to the #48 async path
           unchanged. */
        const hit = picture ? null : prefetch.take();
        if (hit && (isEmptyPayload(hit) || (e && writeSync(e, hit)))) return;
        copy(props.client).catch((err: unknown) => {
            /* Only a ClipboardWriteError means the BROWSER blocked the
               write — anything else is an engine/dispatch failure and
               must not be blamed on clipboard permissions. */
            props.store.setUiError(
                err instanceof ClipboardWriteError
                    ? 'Copy failed — the browser blocked clipboard access. ' +
                          'Click the document and try again.'
                    : 'Copy failed — the editor could not read the selection.',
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
                    ? 'Cut failed — the browser blocked clipboard access. ' +
                          'Nothing was deleted; click the document and try again.'
                    : err instanceof CutNotDeletedError
                      ? 'Cut only copied — the selection changed before the cut text ' +
                        'could be removed. It is on the clipboard and still in the document.'
                      : 'Cut failed — an editor error occurred.',
            );
        };
        /* Issue #506 — a picture object-selected: cut it only once the
           engine confirms it selected exactly the picture (the cut deletes
           the selection), and end the object selection in the same task as
           the delete's reply. */
        const picture = selectedImageForKeys();
        if (picture) {
            const selected = selectPictureInEngine(picture);
            if (!selected) return;
            selected
                .then(async (evt) => {
                    if (!selectsPicture(evt, picture)) return;
                    await cut(props.client);
                    const sel = props.store.selectedImage();
                    if (sel && sameImageAddr(sel, picture)) clearSelectedImage();
                })
                .catch(reportCutFailure);
            return;
        }
        /* Issue #57 — cache hit: the synchronous write already succeeded
           when `writeSync` returns, so the delete may follow
           (write-before-delete holds). The cache is only trusted with no
           write in flight, so DELETE_AT_CARET removes exactly the range
           that was just written. */
        const hit = prefetch.take();
        if (hit && isEmptyPayload(hit)) return;
        if (hit && e && writeSync(e, hit)) {
            props.client
                .dispatch({ type: 'DELETE_AT_CARET', forward: false, by_word: false })
                .catch(() => {
                    props.store.setUiError('Cut failed — an editor error occurred.');
                });
            return;
        }
        cut(props.client).catch(reportCutFailure);
    };
    /* Issue #789 — a paste with a picture object-selected REPLACES the
       picture (Word for the web), as ONE undo step: its sentinel becomes the
       engine's selection right before the command that inserts is posted, so
       nothing can come between the two, and nothing at all happens when there
       is nothing to paste. The object selection ends there; the caret and the
       selection stay undrawn until the paste is answered. A paste that is
       refused (a protected document) or brings nothing leaves the engine's
       selection on the picture, which is then shown selected again. A picture
       that was only just put in stays, the paste goes behind it (`pasteOver`). */
    const pasteHere = async (opts: Pick<PasteOptions, 'data' | 'forcePlain'>): Promise<void> => {
        const picture = selectedImageForKeys();
        if (!picture) return paste(props.client, opts);
        /* Never into the stale text selection behind it. */
        if (!storyMatches(picture, activeStoryForKeys())) return;
        let answered = (): void => {};
        const settled = new Promise<void>((resolve) => (answered = resolve));
        try {
            await paste(props.client, {
                ...opts,
                replacing: () => {
                    /* The user left the picture while the clipboard was
                       being read: paste where the caret is now. */
                    const now = selectedImageForKeys();
                    if (!now || !sameImageAddr(now, picture)) return;
                    const over = pasteOver(picture, pictureJustInserted());
                    if (over) void props.client.dispatch(over);
                    leaveImageSelection(settled);
                },
            });
        } finally {
            answered();
        }
        if (props.store.selectedImage() || props.client.writesInFlight > 0) return;
        const same = props.store.imageRects().find((im) => sameImageAddr(im, picture));
        if (same && coversPicture(props.store.selection().range, same)) selectImage(same);
    };
    const onPaste = (e: ClipboardEvent): void => {
        e.preventDefault();
        /* Issue #613 — the event's own `clipboardData` carries every
           flavour (a screenshot's picture file, Word's raw HTML); it is
           readable only now, inside the event. */
        void pasteHere({ data: e.clipboardData });
    };
    /* A button's paste reads the clipboard itself, which the browser may not
       allow; a key's paste brings the data along. */
    const pasteByButton = (forcePlain: boolean): void => {
        pasteHere({ forcePlain }).catch(() => {
            props.store.setUiError(
                'Paste failed — the browser did not let the page read the clipboard. ' +
                    'Allow it, or press Ctrl+V in the document.',
            );
        });
    };
    const answers = {
        cut: () => cutHere(),
        copy: () => copyHere(),
        paste: () => pasteByButton(false),
        'paste-text': () => pasteByButton(true),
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
            aria-label="editor input"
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
            onCopy={copyHere}
            onCut={cutHere}
            onPaste={onPaste}
        />
    );
}
