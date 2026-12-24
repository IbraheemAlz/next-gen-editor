/**
 * ReferencesMenu — what the document points at and is pointed at from
 * (issue #866), each a dialog of its own.
 */
import { createSignal, Show, type Component } from 'solid-js';
import { createEditorState, type LogicalRange } from '@nge/core';
import { BookmarkDialog } from './BookmarkDialog';
import { CaptionDialog } from './CaptionDialog';
import { createMenu } from './createMenu';
import { FiguresDialog } from './FiguresDialog';
import './References.css';

export interface ReferencesMenuProps {
    /** The selected picture's place in the text: a picture is selected in
     *  the host, not in the engine. */
    selectedPicture?: (() => LogicalRange | undefined) | undefined;
}

type Open = 'bookmark' | 'caption' | 'figures';

export const ReferencesMenu: Component<ReferencesMenuProps> = (props) => {
    const state = createEditorState();
    const menu = createMenu();
    const [open, setOpen] = createSignal<Open | undefined>();
    /* Read once, as the dialog opens: focus leaving the page may drop it. */
    const [picture, setPicture] = createSignal<LogicalRange | undefined>();

    /* A caption counts in the body of the document. */
    const inStory = () => state.editingStory() !== undefined;
    /** Why no table of figures can stand at the caret. */
    const noFigures = () => {
        if (inStory()) return 'A table of figures belongs in the body of the document';
        if (state.cellProperties()) return 'A table of figures stands outside other tables';
        return undefined;
    };

    const show = (which: Open) => {
        setPicture(props.selectedPicture?.());
        menu.close();
        setOpen(which);
    };

    return (
        <div class="nge-refs-menu" role="group" aria-label="References">
            <button
                class="nge-btn"
                type="button"
                disabled={state.selection() === undefined}
                title="Captions and bookmarks"
                {...menu.trigger}
            >
                References
            </button>
            <Show when={menu.open()}>
                <ul class="nge-refs-menu__list" {...menu.list}>
                    <li role="none">
                        <button
                            role="menuitem"
                            class="nge-refs-menu__item"
                            type="button"
                            disabled={inStory()}
                            title={
                                inStory()
                                    ? 'A caption belongs in the body of the document'
                                    : 'Number a picture, a table or an equation'
                            }
                            onClick={() => show('caption')}
                        >
                            Caption…
                        </button>
                    </li>
                    <li role="none">
                        <button
                            role="menuitem"
                            class="nge-refs-menu__item"
                            type="button"
                            disabled={noFigures() !== undefined}
                            title={noFigures() ?? 'List the captions with their pages'}
                            onClick={() => show('figures')}
                        >
                            Table of figures…
                        </button>
                    </li>
                    <li role="none">
                        <button
                            role="menuitem"
                            class="nge-refs-menu__item"
                            type="button"
                            title="Name the selection, or go to a named place"
                            onClick={() => show('bookmark')}
                        >
                            Bookmark…
                        </button>
                    </li>
                </ul>
            </Show>
            <CaptionDialog
                open={open() === 'caption'}
                picture={picture()}
                onClose={() => setOpen(undefined)}
            />
            <FiguresDialog open={open() === 'figures'} onClose={() => setOpen(undefined)} />
            <BookmarkDialog
                open={open() === 'bookmark'}
                picture={picture()}
                onClose={() => setOpen(undefined)}
            />
        </div>
    );
};
