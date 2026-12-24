/**
 * The controls of the Review tab, and the two at the end of the tab strip
 * (issues #14 / #863):
 *
 *   - `TrackChangesButton`, `EditingModeMenu` — whether changes are recorded:
 *     one engine state (`state.isTrackingChanges()`, on every
 *     `SELECTION_CHANGED`), two places, as in Word for the web.
 *   - `NewCommentButton` — on the selected text; also stands on Insert. Its
 *     words stay until the document has them (`commentDrafts`, issue #1164).
 *   - `CommentTools` — delete the comment the caret is in, go to the one
 *     before / after it, through the comments list itself (`commentFocus`).
 *   - `ShowCommentsButton` — the review column beside the page
 *     (`reviewPane`).
 *   - `AllRevisionsButtons` — accept / reject everything, one engine command
 *     and one undo step each (issue #262). One change after the other is
 *     `ChangeButtons`, how the page shows them `MarkupViewMenu`.
 *
 * Whoever writes is one name per engine: the box of the comment draft sets it,
 * `ReviewIdentity` (mounted once) hands it to the engine, so recorded changes
 * carry it too. What the engine refuses, the File menu's banner and the toast
 * say.
 */
import {
    createEffect,
    createMemo,
    createRoot,
    createSignal,
    Show,
    type Component,
    type Signal,
} from 'solid-js';
import {
    createEditorCommands,
    createEditorState,
    useEngine,
    type EngineHandle,
} from '@nge/core';
import { commentBeside } from './commentConnector';
import { NEW_COMMENT, answerOf, commentDraftsFor, placeAgain } from './commentDrafts';
import { commentFocusFor } from './commentFocus';
import { createMenu } from './createMenu';
import { createPopover } from './createPopover';
import { focusEditorInput } from './focus';
import { Chevron, Icon, Tick } from './icons';
import { t } from './language';
import { protectionGate } from './protectionGate';
import { reviewPaneFor } from './reviewPane';
import { bodyReason } from './storyGate';
import './ReviewControls.css';

const authors = new WeakMap<EngineHandle, Signal<string>>();

function authorOf(engine: EngineHandle): Signal<string> {
    const existing = authors.get(engine);
    if (existing) return existing;
    const author = createRoot(() => createSignal('You'));
    authors.set(engine, author);
    return author;
}

/** Tells the engine who writes. No date: it stamps each change itself. */
export const ReviewIdentity: Component = () => {
    const cmd = createEditorCommands();
    const state = createEditorState();
    const [author] = authorOf(useEngine());
    /* A memo, not a closure (issues #34 / #51): the command's own reply is a
     * SELECTION_CHANGED, so an effect that read the selection itself would
     * send the next one, without end. Not before INIT either (issue #55). */
    const ready = createMemo(() => state.selection() !== undefined);
    createEffect(() => {
        if (!ready()) return;
        cmd.setReviewIdentity(author(), '').catch((e: unknown) => {
            console.error('setReviewIdentity failed', e);
        });
    });
    return null;
};

/** Recording changes, and why it cannot be switched. */
function createTracking() {
    const cmd = createEditorCommands();
    const state = createEditorState();
    const gate = protectionGate(state, 'toggleTrackChanges');
    /* `trackedChanges` protection ADMITS the command, yet the engine refuses to
     * switch recording off: that depends on the payload, so it is said here. */
    const locked = () => state.protection() !== undefined;
    return {
        on: () => state.isTrackingChanges(),
        locked,
        title: (label: string) =>
            gate.refusal()?.title ??
            (locked()
                ? t(
                      'Track Changes is required by this document’s protection (tracked changes only)',
                  )
                : label),
        set: (on: boolean) => {
            if (on === state.isTrackingChanges()) return;
            cmd.toggleTrackChanges(on).catch((e: unknown) => {
                console.error('toggleTrackChanges failed', e);
            });
        },
    };
}

export const TrackChangesButton: Component = () => {
    const tracking = createTracking();
    return (
        <button
            class="nge-btn nge-review__btn--track"
            type="button"
            aria-label={t('Track changes')}
            aria-pressed={tracking.on()}
            data-active={tracking.on()}
            title={tracking.title(
                t(tracking.on() ? 'Track Changes — recording' : 'Track Changes — off'),
            )}
            disabled={tracking.locked()}
            onClick={() => tracking.set(!tracking.on())}
        >
            <Icon name="track-changes" />
            <span class="nge-btn__word">{t('Track Changes')}</span>
        </button>
    );
};

/** Word's "Editing" button: how what you do reaches the document. */
export const EditingModeMenu: Component = () => {
    const state = createEditorState();
    const tracking = createTracking();
    const menu = createMenu();
    const modes = [
        { on: false, icon: 'edit', word: 'Editing', hint: 'Change the document directly' },
        { on: true, icon: 'track-changes', word: 'Reviewing', hint: 'Record every change as a suggestion' },
    ] as const;
    const now = () => modes[tracking.on() ? 1 : 0];
    return (
        <div class="nge-menu-button">
            <button
                class="nge-btn"
                type="button"
                title={tracking.title(t('How your changes reach the document'))}
                disabled={state.selection() === undefined || tracking.locked()}
                {...menu.trigger}
            >
                <Icon name={now().icon} />
                <span class="nge-btn__word">{t(now().word)}</span>
                <Chevron />
            </button>
            <Show when={menu.open()}>
                <ul class="nge-menu nge-review__modes" {...menu.list}>
                    {modes.map((mode) => (
                        <li role="none">
                            <button
                                role="menuitemradio"
                                aria-checked={tracking.on() === mode.on}
                                class="nge-menu__item"
                                type="button"
                                onClick={() => {
                                    menu.close();
                                    tracking.set(mode.on);
                                }}
                            >
                                <Tick on={tracking.on() === mode.on} />
                                <Icon name={mode.icon} />
                                <span>
                                    {t(mode.word)}
                                    <span class="nge-menu__hint">{t(mode.hint)}</span>
                                </span>
                            </button>
                        </li>
                    ))}
                </ul>
            </Show>
        </div>
    );
};

export const NewCommentButton: Component = () => {
    const cmd = createEditorCommands();
    const state = createEditorState();
    const engine = useEngine();
    const [author, setAuthor] = authorOf(engine);
    const drafts = commentDraftsFor(engine);
    const text = () => drafts.words(NEW_COMMENT) ?? '';
    /* Admitted by comments-only and tracked-changes protection, refused by
     * read-only and forms (issue #345). A comment stands in the body. */
    const gate = protectionGate(state, 'insertComment');
    const blocked = () => gate.refusal()?.title ?? bodyReason(state, 'INSERT_COMMENT');
    let box: HTMLTextAreaElement | undefined;
    const draft = createPopover({
        onOpen: () => {
            const range = state.selection();
            const revision = state.documentRevision();
            const begun = text() === '' ? undefined : placeAgain(drafts.place, range, revision);
            if (begun !== undefined) void cmd.setSelection(begun, begun.end);
            else drafts.place = range && { range, revision };
            box?.focus();
        },
    });
    const submit = async () => {
        const words = text().trim();
        if (words === '') return;
        /* Closed at once: what is typed next is for the document. */
        drafts.drop(NEW_COMMENT);
        draft.close();
        reviewPaneFor(engine).showNew();
        const answer = await answerOf(cmd.insertComment(words, author()));
        if (answer !== undefined && answer.type !== 'ERROR') return;
        /* Before what was written in the meantime. */
        drafts.write(NEW_COMMENT, text() === '' ? words : `${words}\n${text()}`);
        if (answer !== undefined) draft.show();
    };
    const cancel = () => {
        drafts.drop(NEW_COMMENT);
        draft.close();
    };
    const waiting = () => text().trim() !== '' && !draft.open();

    return (
        <div class="nge-menu-button">
            <button
                class="nge-btn"
                type="button"
                aria-label={t('New comment')}
                title={
                    blocked() ??
                    t(waiting()
                        ? 'Go on writing the comment you began'
                        : 'New comment on selected range')
                }
                disabled={state.selection() === undefined || blocked() !== undefined}
                {...draft.trigger}
            >
                <Icon name="comment-add" />
                <span class="nge-btn__word">{t('New Comment')}</span>
                <Show when={waiting()}>
                    <span class="nge-review__waiting" aria-hidden="true" />
                </Show>
            </button>
            <Show when={draft.open()}>
                <form
                    class="nge-popover nge-review__draft"
                    aria-label={t('New comment')}
                    {...draft.box}
                    onSubmit={(e) => {
                        e.preventDefault();
                        void submit();
                    }}
                >
                    <input
                        class="nge-review__input"
                        type="text"
                        aria-label={t('Author')}
                        placeholder={t('Author')}
                        value={author()}
                        onInput={(e) => setAuthor(e.currentTarget.value)}
                    />
                    <textarea
                        ref={box}
                        class="nge-review__textarea"
                        dir={text() === '' ? undefined : 'auto'}
                        aria-label={t('Comment text')}
                        placeholder={t('Comment text…')}
                        value={text()}
                        rows={3}
                        onInput={(e) => drafts.write(NEW_COMMENT, e.currentTarget.value)}
                    />
                    <div class="nge-review__draft-actions">
                        <button class="nge-btn" type="button" onClick={cancel}>
                            {t('Cancel')}
                        </button>
                        <button
                            class="nge-btn nge-btn--primary"
                            type="submit"
                            disabled={text().trim() === ''}
                        >
                            {t('Comment')}
                        </button>
                    </div>
                </form>
            </Show>
        </div>
    );
};

export const CommentTools: Component = () => {
    const state = createEditorState();
    const focus = commentFocusFor(useEngine());
    const gate = protectionGate(state, 'deleteComment');
    const blocked = () => gate.refusal()?.title ?? bodyReason(state, 'DELETE_COMMENT');
    const threads = () => focus.list()?.threads() ?? [];
    /* Comments stand in the body (#264): a place in an open header or note is
       none of theirs. */
    const caret = () =>
        state.editingStory() === undefined ? state.selection()?.start : undefined;
    const go = (forward: boolean) => {
        const id = commentBeside(caret(), focus.activeId(), threads(), forward);
        if (id === undefined) return;
        focus.list()?.goTo(id);
        focusEditorInput();
    };
    return (
        <>
            <button
                class="nge-btn"
                type="button"
                aria-label={t('Delete this comment')}
                title={
                    blocked() ??
                    t(focus.activeId() === null
                        ? 'Put the caret into a commented text to delete its comment'
                        : 'Delete the comment at the caret, with its replies')
                }
                disabled={focus.activeId() === null || blocked() !== undefined}
                onClick={() => {
                    const id = focus.activeId();
                    if (id !== null) focus.list()?.remove(id);
                }}
            >
                <Icon name="comment-delete" />
                <span class="nge-btn__word">{t('Delete')}</span>
            </button>
            <button
                class="nge-btn nge-btn--icon"
                type="button"
                data-nge-again
                aria-label={t('Previous comment')}
                title={t(threads().length === 0 ? 'No comments in this document' : 'Previous comment')}
                disabled={threads().length === 0}
                onClick={() => go(false)}
            >
                <Icon name="comment-previous" />
            </button>
            <button
                class="nge-btn nge-btn--icon"
                type="button"
                data-nge-again
                aria-label={t('Next comment')}
                title={t(threads().length === 0 ? 'No comments in this document' : 'Next comment')}
                disabled={threads().length === 0}
                onClick={() => go(true)}
            >
                <Icon name="comment-next" />
            </button>
        </>
    );
};

/** The column with the comments and the recorded changes: on the Review tab
 *  and, by its short name, at the end of the strip. */
export const ShowCommentsButton: Component<{ word?: string }> = (props) => {
    const pane = reviewPaneFor(useEngine());
    return (
        <button
            class="nge-btn"
            type="button"
            aria-pressed={pane.open()}
            data-active={pane.open()}
            title={
                t(pane.open()
                    ? 'Hide the comments and the recorded changes'
                    : 'Show the comments and the recorded changes beside the page')
            }
            onClick={() => pane.toggle()}
        >
            <Icon name="comments" />
            <span class="nge-btn__word">{props.word ?? t('Show Comments')}</span>
        </button>
    );
};

export const AllRevisionsButtons: Component = () => {
    const cmd = createEditorCommands();
    const state = createEditorState();
    /* Every protection mode refuses to settle a change (issue #345). */
    const gate = protectionGate(state, 'acceptAllRevisions', 'rejectAllRevisions');
    const disabled = () => state.selection() === undefined || gate.locked();
    return (
        <>
            <button
                class="nge-btn"
                type="button"
                aria-label={t('Accept all revisions')}
                title={gate.title(t('Accept all tracked changes'))}
                disabled={disabled()}
                onClick={() => void cmd.acceptAllRevisions()}
            >
                <Icon name="accept-all" />
                <span class="nge-btn__word">{t('Accept All')}</span>
            </button>
            <button
                class="nge-btn"
                type="button"
                aria-label={t('Reject all revisions')}
                title={gate.title(t('Reject all tracked changes'))}
                disabled={disabled()}
                onClick={() => void cmd.rejectAllRevisions()}
            >
                <Icon name="reject-all" />
                <span class="nge-btn__word">{t('Reject All')}</span>
            </button>
        </>
    );
};
