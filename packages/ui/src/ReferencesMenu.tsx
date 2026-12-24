/**
 * ReferencesMenu — what the document points at and is pointed at from
 * (issue #866), each a dialog of its own.
 */
import { createSignal, Show, type Component } from 'solid-js';
import { createEditorState } from '@nge/core';
import { BookmarkDialog } from './BookmarkDialog';
import { CaptionDialog } from './CaptionDialog';
import { createMenu } from './createMenu';
import { CrossReferenceDialog } from './CrossReferenceDialog';
import { FiguresDialog } from './FiguresDialog';
import { protectionGate } from './protectionGate';
import './References.css';

type Open = 'bookmark' | 'caption' | 'figures' | 'reference';

export const ReferencesMenu: Component = () => {
    const state = createEditorState();
    const menu = createMenu();
    const [open, setOpen] = createSignal<Open | undefined>();

    const captionGate = protectionGate(state, 'insertCaption');
    const figuresGate = protectionGate(state, 'insertTableOfFigures');
    const referenceGate = protectionGate(state, 'insertReference');
    const inStory = () => state.editingStory() !== undefined;
    /** Why no caption can stand at the caret: it counts in the body. */
    const noCaption = () => {
        if (inStory()) return 'A caption belongs in the body of the document';
        return captionGate.refusal()?.title;
    };
    /** Why no table of figures can stand at the caret. */
    const noFigures = () => {
        if (inStory()) return 'A table of figures belongs in the body of the document';
        if (state.cellProperties()) return 'A table of figures stands outside other tables';
        return figuresGate.refusal()?.title;
    };

    const show = (which: Open) => {
        menu.close();
        setOpen(which);
    };

    return (
        <div class="nge-refs-menu" role="group" aria-label="References">
            <button
                class="nge-btn"
                type="button"
                disabled={state.selection() === undefined}
                title="Captions, cross-references and bookmarks"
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
                            disabled={noCaption() !== undefined}
                            title={noCaption() ?? 'Number a picture, a table or an equation'}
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
                            disabled={referenceGate.locked()}
                            title={referenceGate.title(
                                'Repeat a heading, a figure, a note or a bookmark, or its page',
                            )}
                            onClick={() => show('reference')}
                        >
                            Cross-reference…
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
            <CaptionDialog open={open() === 'caption'} onClose={() => setOpen(undefined)} />
            <FiguresDialog open={open() === 'figures'} onClose={() => setOpen(undefined)} />
            <CrossReferenceDialog
                open={open() === 'reference'}
                onClose={() => setOpen(undefined)}
            />
            <BookmarkDialog open={open() === 'bookmark'} onClose={() => setOpen(undefined)} />
        </div>
    );
};
