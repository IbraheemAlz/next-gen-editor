/**
 * ReferenceButtons — what the document points at and is pointed at from
 * (issues #866 / #863): Caption, Table of Figures, Cross-reference, Bookmark,
 * a button and a dialog each. A button may stand on two tabs (Word has
 * Cross-reference on Insert and on References); its dialog is mounted once, in
 * `ReferenceDialogs`, and answers whoever asks.
 */
import { createSignal, onCleanup, type Component } from 'solid-js';
import {
    createEditorState,
    onUiRequest,
    requestUi,
    useEngine,
    type LogicalRange,
} from '@nge/core';
import { BookmarkDialog } from './BookmarkDialog';
import { CaptionDialog } from './CaptionDialog';
import { CrossReferenceDialog } from './CrossReferenceDialog';
import { FiguresDialog } from './FiguresDialog';
import { Icon, type IconName } from './icons';
import { protectionGate } from './protectionGate';

const DIALOGS = ['bookmark', 'caption', 'table-of-figures', 'cross-reference'] as const;
type ReferenceDialog = (typeof DIALOGS)[number];

const AskButton: Component<{
    dialog: ReferenceDialog;
    icon: IconName;
    word: string;
    title: string;
    /** Why it cannot now. */
    blocked?: string | undefined;
}> = (props) => {
    const state = createEditorState();
    const engine = useEngine();
    return (
        <button
            class="nge-btn"
            type="button"
            aria-haspopup="dialog"
            title={props.blocked ?? props.title}
            disabled={state.selection() === undefined || props.blocked !== undefined}
            onClick={() => requestUi(engine, props.dialog)}
        >
            <Icon name={props.icon} />
            <span class="nge-btn__word">{props.word}</span>
        </button>
    );
};

export const CaptionButton: Component = () => {
    const state = createEditorState();
    const gate = protectionGate(state, 'insertCaption');
    return (
        <AskButton
            dialog="caption"
            icon="caption"
            word="Caption"
            title="Number a picture, a table or an equation"
            blocked={
                /* It counts in the body. */
                state.editingStory()
                    ? 'A caption belongs in the body of the document'
                    : gate.refusal()?.title
            }
        />
    );
};

export const FiguresButton: Component = () => {
    const state = createEditorState();
    const gate = protectionGate(state, 'insertTableOfFigures');
    return (
        <AskButton
            dialog="table-of-figures"
            icon="figures"
            word="Table of Figures"
            title="List the captions with their pages"
            blocked={
                state.editingStory()
                    ? 'A table of figures belongs in the body of the document'
                    : state.cellProperties()
                      ? 'A table of figures stands outside other tables'
                      : gate.refusal()?.title
            }
        />
    );
};

export const CrossReferenceButton: Component = () => {
    const gate = protectionGate(createEditorState(), 'insertReference');
    return (
        <AskButton
            dialog="cross-reference"
            icon="cross-reference"
            word="Cross-reference"
            title="Repeat a heading, a figure, a note or a bookmark, or its page"
            blocked={gate.refusal()?.title}
        />
    );
};

export const BookmarkButton: Component = () => (
    <AskButton
        dialog="bookmark"
        icon="bookmark"
        word="Bookmark"
        title="Name the selection, or go to a named place"
    />
);

export interface ReferenceDialogsProps {
    /** The selected picture's place in the text: a picture is selected in
     *  the host, not in the engine. */
    selectedPicture?: (() => LogicalRange | undefined) | undefined;
}

export const ReferenceDialogs: Component<ReferenceDialogsProps> = (props) => {
    const engine = useEngine();
    const [open, setOpen] = createSignal<ReferenceDialog | undefined>();
    /* Read once, as the dialog opens: focus leaving the page may drop it. */
    const [picture, setPicture] = createSignal<LogicalRange | undefined>();
    for (const dialog of DIALOGS) {
        onCleanup(
            onUiRequest(engine, dialog, () => {
                setPicture(props.selectedPicture?.());
                setOpen(dialog);
            }),
        );
    }
    const close = () => setOpen(undefined);

    return (
        <>
            <CaptionDialog open={open() === 'caption'} picture={picture()} onClose={close} />
            <FiguresDialog open={open() === 'table-of-figures'} onClose={close} />
            <CrossReferenceDialog open={open() === 'cross-reference'} onClose={close} />
            <BookmarkDialog open={open() === 'bookmark'} picture={picture()} onClose={close} />
        </>
    );
};
