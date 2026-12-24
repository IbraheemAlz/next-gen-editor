/**
 * What a comment says and where it stands (`placeNote`), and the box that
 * corrects it (issue #1180).
 *
 * "Edit" stands at the top of a comment and of every reply, beside the name,
 * as in Word. The box holds the text, a line for each paragraph: Ctrl+Enter or
 * "Save" keeps it, Escape or "Cancel" gives the old text back. The engine
 * changes the words that differ (`engine::comment_text`), so what is bold or
 * linked beside them stays, and so do the author and the date.
 *
 * What is typed is in `commentDrafts` (issue #1420), not in the card or its
 * column: a card may be built anew whenever the list is asked again, a crash
 * takes them all away, and a second box takes nothing from the first.
 */
import { createEffect, createMemo, onCleanup, Show, type Component } from 'solid-js';
import {
    createEditorCommands,
    onApple,
    shortcutChord,
    useEngine,
    type CommentSnapshot,
    type EditorState,
} from '@nge/core';
import { answerOf, commentDraftsFor, correctionOf } from './commentDrafts';
import { placeNote } from './commentPlace';
import { createRowsInFlight } from './documentRows';
import { Icon } from './icons';
import { t } from './language';
import { protectionGate, type ProtectionGate } from './protectionGate';
import './CommentText.css';

export interface CommentEdit {
    readonly gate: ProtectionGate;
    /** What the box of comment `id` holds; `undefined` while it has none. */
    draft(id: number): string | undefined;
    write(id: number, text: string): void;
    open(comment: CommentSnapshot): void;
    /** Without a change: the comment says what it said. */
    close(id: number): void;
    /** Give the comment the text of its box. After a refusal, which the shell
     *  shows, the box stays with what was typed. */
    keep(comment: CommentSnapshot): Promise<void>;
    /** Whether that is on its way. */
    keeping(id: number): boolean;
    /** Whether the card of comment `id` takes the focus: its box was opened
     *  just now, or was the last one and nobody has the focus (`free`). */
    takesFocus(id: number, free: boolean): boolean;
}

/** Once per column of comments; `refresh` asks for its list again. */
export function createCommentEdit(
    state: Pick<EditorState, 'protectionRefusal' | 'editingStory'>,
    refresh: () => Promise<void>,
): CommentEdit {
    const cmd = createEditorCommands();
    const gate = protectionGate(state, 'editComment');
    const engine = useEngine();
    const drafts = commentDraftsFor(engine);
    const draft = (id: number) => drafts.words(correctionOf({ id }));
    const write = (id: number, text: string) => drafts.write(correctionOf({ id }), text);
    const sending = createRowsInFlight<number>();
    /** Whose box was opened or closed last, and whether it was just opened. */
    let latest: number | undefined;
    let opened = false;

    const close = (id: number) => {
        latest = id;
        drafts.drop(correctionOf({ id }));
    };
    onCleanup(
        engine.subscribe((evt) => {
            /* A comment of the next document may have the same number. */
            if (evt.type === 'DOCUMENT_LOADED' || evt.type === 'DOCUMENT_CLOSED') latest = undefined;
        }),
    );

    return {
        gate,
        draft,
        write,
        open: (comment) => {
            latest = comment.id;
            opened = true;
            write(comment.id, comment.text);
        },
        close,
        keep: (comment) =>
            sending.run(comment.id, async () => {
                const typed = draft(comment.id);
                if (typed === undefined || typed.trim() === '' || gate.locked()) return;
                /* An Enter too many at the end is no paragraph. */
                const words = /\s$/.test(comment.text) ? typed : typed.trimEnd();
                if (words !== comment.text) {
                    const answer = await answerOf(cmd.editComment(comment.id, words));
                    /* Refused, or the engine stopped: the words stay in the box. */
                    if (answer === undefined || answer.type === 'ERROR') return;
                    await refresh();
                }
                close(comment.id);
            }),
        keeping: (id) => sending.has(id),
        takesFocus: (id, free) => {
            if (id !== latest) return false;
            const now = opened;
            opened = false;
            return now || free;
        },
    };
}

export const CommentText: Component<{ comment: CommentSnapshot; edit: CommentEdit }> = (props) => {
    let box: HTMLTextAreaElement | undefined;
    let button: HTMLButtonElement | undefined;
    const draft = () => props.edit.draft(props.comment.id);
    const open = createMemo(() => draft() !== undefined);
    const name = () => t(props.comment.parent_id == null ? 'Edit comment' : 'Edit reply');
    const keep = () => void props.edit.keep(props.comment);
    /* A press of the mouse has given the focus to the document by now. */
    createEffect(() => {
        const next = open() ? box : button;
        const free = document.activeElement === document.body;
        if (!props.edit.takesFocus(props.comment.id, free)) return;
        next?.focus();
        if (next === box) box?.setSelectionRange(box.value.length, box.value.length);
    });

    return (
        <>
            <Show when={placeNote(props.comment)}>
                {(note) => <p class="nge-cm__place">{note()}</p>}
            </Show>
            <Show
                when={open()}
                fallback={
                    <>
                        <p class="nge-cm__text" dir="auto">
                            {props.comment.text}
                        </p>
                        <button
                            ref={(el) => (button = el)}
                            class="nge-btn nge-cm__edit"
                            type="button"
                            aria-label={name()}
                            title={props.edit.gate.title(t('Edit'))}
                            disabled={props.edit.gate.locked()}
                            onClick={() => props.edit.open(props.comment)}
                        >
                            <Icon name="edit" size={16} />
                        </button>
                    </>
                }
            >
                <div class="nge-cm__edit-draft" role="form" aria-label={name()}>
                    <textarea
                        ref={(el) => (box = el)}
                        class="nge-cm__edit-box"
                        aria-label={name()}
                        dir={draft() === '' ? undefined : 'auto'}
                        rows={3}
                        readOnly={props.edit.keeping(props.comment.id)}
                        value={draft() ?? ''}
                        onInput={(e) => props.edit.write(props.comment.id, e.currentTarget.value)}
                        onKeyDown={(e) => {
                            if (e.isComposing) return;
                            const kept = e.key === 'Enter' && shortcutChord(e) === 'ctrl';
                            if (!kept && e.key !== 'Escape') return;
                            e.preventDefault();
                            e.stopPropagation();
                            if (kept) keep();
                            else props.edit.close(props.comment.id);
                        }}
                    />
                    <div class="nge-cm__edit-actions">
                        <button
                            class="nge-btn nge-cm__action"
                            type="button"
                            title={t('Cancel (Esc)')}
                            onClick={() => props.edit.close(props.comment.id)}
                        >
                            {t('Cancel')}
                        </button>
                        <button
                            class="nge-btn nge-btn--primary nge-cm__action"
                            type="button"
                            title={props.edit.gate.title(
                                t('Save ({keys})', { keys: onApple() ? '⌘Enter' : 'Ctrl+Enter' }),
                            )}
                            disabled={(draft() ?? '').trim() === '' || props.edit.gate.locked()}
                            onClick={keep}
                        >
                            {t('Save')}
                        </button>
                    </div>
                </div>
            </Show>
        </>
    );
};
