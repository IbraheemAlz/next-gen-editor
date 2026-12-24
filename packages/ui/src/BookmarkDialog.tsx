/**
 * BookmarkDialog — Word's Insert > Bookmark (issue #866). Names what is
 * selected, or the place the caret stands at; lists the document's
 * bookmarks by name or by place; goes to one; deletes one.
 *
 * The list is the engine's, read when the dialog opens and after each
 * change. Going to a bookmark closes the dialog, which covers the page.
 */
import { createEffect, createSignal, createUniqueId, For, on, type Component } from 'solid-js';
import {
    createEditorCommands,
    createEditorState,
    type OutlineBookmark,
    type LogicalRange,
} from '@nge/core';
import {
    bookmarkLabel,
    bookmarkNamed,
    nameProblem,
    shownBookmarks,
    type BookmarkSort,
} from './bookmarkModel';
import { Dialog } from './Dialog';
import { refusalText } from './ErrorToast';
import { focusEditorInput } from './focus';
import { protectionGate } from './protectionGate';
import './References.css';

export interface BookmarkDialogProps {
    open: boolean;
    onClose: () => void;
    /** The selected picture's place in the text. */
    picture?: LogicalRange | undefined;
}

export const BookmarkDialog: Component<BookmarkDialogProps> = (props) => {
    const cmd = createEditorCommands();
    const state = createEditorState();
    const id = createUniqueId();
    const [all, setAll] = createSignal<OutlineBookmark[]>([]);
    const [name, setName] = createSignal('');
    const [sort, setSort] = createSignal<BookmarkSort>('name');
    const [hidden, setHidden] = createSignal(false);
    const [message, setMessage] = createSignal('');
    const addGate = protectionGate(state, 'addBookmark');
    const deleteGate = protectionGate(state, 'deleteBookmark');

    const refresh = async () => {
        const evt = await cmd.getDocumentOutline();
        if (evt.type === 'DOCUMENT_OUTLINE') setAll(evt.bookmarks);
    };
    createEffect(
        on(
            () => props.open,
            (open) => {
                if (!open) return;
                setName('');
                setMessage('');
                void refresh();
            },
        ),
    );

    const shown = () => shownBookmarks(all(), sort(), hidden());
    const chosen = () => bookmarkNamed(all(), name());

    const close = () => {
        props.onClose();
        focusEditorInput();
    };

    const add = async () => {
        if (addGate.locked()) return;
        const wanted = name().trim();
        const problem = nameProblem(wanted);
        if (problem !== undefined) return setMessage(problem);
        const picture = props.picture;
        if (picture) await cmd.setSelection(picture, picture.end);
        const evt = await cmd.addBookmark(wanted);
        if (evt.type === 'ERROR') setMessage(refusalText(evt));
        else close();
    };

    const goTo = async () => {
        const target = chosen();
        if (!target) return;
        const evt = await cmd.goToPlace({ type: 'BOOKMARK', name: target.name }, true);
        if (evt.type === 'ERROR') setMessage(refusalText(evt));
        else close();
    };

    const remove = async () => {
        const target = chosen();
        if (!target || deleteGate.locked()) return;
        const evt = await cmd.deleteBookmark(target.name);
        if (evt.type === 'ERROR') return setMessage(refusalText(evt));
        setName('');
        setMessage('');
        await refresh();
    };

    return (
        <Dialog
            open={props.open}
            title="Bookmark"
            onClose={close}
            size="sm"
            footer={
                <>
                    <button
                        class="nge-btn"
                        type="button"
                        disabled={!chosen() || deleteGate.locked()}
                        title={deleteGate.title('Delete this bookmark; its text stays')}
                        onClick={() => void remove()}
                    >
                        Delete
                    </button>
                    <button
                        class="nge-btn"
                        type="button"
                        disabled={!chosen()}
                        title="Select what this bookmark marks"
                        onClick={() => void goTo()}
                    >
                        Go to
                    </button>
                    <button
                        class="nge-btn nge-btn--primary"
                        type="submit"
                        form={`${id}-form`}
                        disabled={addGate.locked()}
                        title={addGate.title(
                            'Mark the selection; a bookmark that has this name moves here',
                        )}
                    >
                        Add
                    </button>
                </>
            }
        >
            <form
                id={`${id}-form`}
                class="nge-form nge-refs"
                noValidate
                onSubmit={(e) => {
                    e.preventDefault();
                    void add();
                }}
            >
                <label class="nge-refs__field">
                    <span class="nge-form__label">Name</span>
                    <input
                        class="nge-form__input"
                        type="text"
                        dir="auto"
                        autofocus
                        autocomplete="off"
                        spellcheck={false}
                        value={name()}
                        aria-describedby={`${id}-message`}
                        onInput={(e) => {
                            setName(e.currentTarget.value);
                            setMessage('');
                        }}
                    />
                </label>
                <label class="nge-refs__field">
                    <span class="nge-form__label">Bookmarks in this document</span>
                    <select
                        class="nge-refs__list"
                        size={8}
                        onChange={(e) => {
                            setName(e.currentTarget.value);
                            setMessage('');
                        }}
                        onDblClick={() => void goTo()}
                    >
                        <For each={shown()}>
                            {(b) => (
                                <option value={b.name} dir="auto" selected={b === chosen()}>
                                    {bookmarkLabel(b)}
                                </option>
                            )}
                        </For>
                    </select>
                </label>
                <div class="nge-refs__line">
                    <span id={`${id}-sort`}>Sort by</span>
                    <span class="nge-refs__choices" role="radiogroup" aria-labelledby={`${id}-sort`}>
                        <For each={['name', 'location'] as const}>
                            {(by) => (
                                <label class="nge-refs__check">
                                    <input
                                        type="radio"
                                        name={`${id}-sort`}
                                        checked={sort() === by}
                                        onChange={() => setSort(by)}
                                    />
                                    {by === 'name' ? 'Name' : 'Location'}
                                </label>
                            )}
                        </For>
                    </span>
                </div>
                <label class="nge-refs__check">
                    <input
                        type="checkbox"
                        checked={hidden()}
                        onChange={(e) => setHidden(e.currentTarget.checked)}
                    />
                    Hidden bookmarks
                </label>
                <p class="nge-form__message" id={`${id}-message`} role="alert">
                    {message()}
                </p>
            </form>
        </Dialog>
    );
};
