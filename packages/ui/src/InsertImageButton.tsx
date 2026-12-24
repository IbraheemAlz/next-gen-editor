/**
 * InsertImageButton — toolbar Insert → Image entry point.
 *
 * Opens the file picker for one picture or several and puts them in at the
 * engine's own caret, in whatever is being edited: the text, a table cell, a
 * header or footer, a note, a text box (issue #897). `@nge/core`
 * `readPictures` says which files are pictures; the others are named by the
 * recovery banner.
 */
import { createSignal, type Component } from 'solid-js';
import {
    createEditorCommands,
    createEditorState,
    readPictures,
    useEngine,
    type ImageFit,
} from '@nge/core';
import { protectionGate } from './protectionGate';
import './InsertImageButton.css';

const ACCEPT = 'image/png,image/jpeg,image/gif,image/webp';

const FIT_MODES: Array<{ value: ImageFit; label: string }> = [
    { value: 'FitWidth', label: 'Fit width' },
    { value: 'FitPage', label: 'Fit page' },
    { value: 'Original', label: 'Original size' },
];

export interface InsertImageButtonProps {
    /** Default fit mode applied at insert. Default: `FitWidth`. */
    defaultFit?: ImageFit;
    /** Override label. Default: "Image". */
    label?: string;
    /** Called right before the pictures go in, like `SymbolPicker`'s: a host
     *  that keeps a selection of its own (a selected picture) moves the caret
     *  behind it first; `false`: nothing can go there. */
    beforeInsert?: () => boolean;
}

export const InsertImageButton: Component<InsertImageButtonProps> = (props) => {
    const engine = useEngine();
    const cmd = createEditorCommands();
    const state = createEditorState();
    /* Issue #449 - INSERT_IMAGE is refused by every protection mode. */
    const gate = protectionGate(state, 'insertImageAtCaret');
    const [busy, setBusy] = createSignal(false);
    /* Issue #44 — a user-chosen fit mode at insert time (the enum always
       existed on `Command::InsertImage` but no UI ever set it). */
    const [fit, setFit] = createSignal<ImageFit>(props.defaultFit ?? 'FitWidth');
    let inputEl: HTMLInputElement | undefined;

    const onPick = async (files: File[]) => {
        if (files.length === 0 || gate.locked()) return;
        setBusy(true);
        try {
            const { pictures, leftOut } = await readPictures(files);
            engine.reportPasteNotes?.(leftOut);
            if (pictures.length === 0 || props.beforeInsert?.() === false) return;
            await cmd.insertImageAtCaret(pictures, fit());
        } finally {
            setBusy(false);
            if (inputEl) inputEl.value = '';
        }
    };

    return (
        <div class="nge-insert-image__group">
            <button
                class="nge-btn nge-insert-image"
                type="button"
                aria-label="Insert image"
                title={gate.title('Insert image')}
                disabled={busy() || gate.locked()}
                onClick={() => inputEl?.click()}
            >
                <span class="nge-insert-image__icon" aria-hidden="true">🖼</span>
                <span>{props.label ?? 'Image'}</span>
            </button>
            <select
                class="nge-insert-image__fit"
                aria-label="Image fit mode"
                title={gate.title('Image fit mode')}
                disabled={gate.locked()}
                value={fit()}
                onChange={(e) => setFit(e.currentTarget.value as ImageFit)}
            >
                {FIT_MODES.map((m) => (
                    <option value={m.value}>{m.label}</option>
                ))}
            </select>
            <input
                ref={(el) => (inputEl = el)}
                type="file"
                multiple
                accept={ACCEPT}
                style={{ display: 'none' }}
                onChange={(e) => void onPick([...(e.currentTarget.files ?? [])])}
            />
        </div>
    );
};
