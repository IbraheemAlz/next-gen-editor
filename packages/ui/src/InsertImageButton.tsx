/**
 * InsertImageButton — Insert > Picture.
 *
 * Opens the file picker for one picture or several and puts them in at the
 * engine's own caret, in whatever is being edited: the text, a table cell, a
 * header or footer, a note, a text box (issue #897). `@nge/core`
 * `readPictures` says which files are pictures; the others are named by the
 * recovery banner. The arrow beside the button says how large the pictures
 * come in (issue #44) and asks for the files.
 */
import { createSignal, For, Show, type Component } from 'solid-js';
import {
    createEditorCommands,
    createEditorState,
    PICTURE_FIT,
    readPictures,
    useEngine,
    type ImageFit,
} from '@nge/core';
import { createMenu } from './createMenu';
import { Chevron, Icon } from './icons';
import { t } from './language';
import { protectionGate } from './protectionGate';

export const PICTURE_FILES = 'image/png,image/jpeg,image/gif,image/webp';

const FIT_MODES: readonly { fit: ImageFit; label: string; hint: string }[] = [
    { fit: 'FitWidth', label: 'Fit width', hint: 'Never wider than the text' },
    { fit: 'FitPage', label: 'Fit page', hint: 'Never larger than the page' },
    { fit: 'Original', label: 'Original size', hint: 'As large as the picture is' },
];

export interface InsertImageButtonProps {
    /** Default fit mode applied at insert. Default: `PICTURE_FIT`. */
    defaultFit?: ImageFit;
}

export const InsertImageButton: Component<InsertImageButtonProps> = (props) => {
    const engine = useEngine();
    const cmd = createEditorCommands();
    const state = createEditorState();
    /* Issue #449 - INSERT_IMAGE is refused by every protection mode. */
    const gate = protectionGate(state, 'insertImageAtCaret');
    const menu = createMenu();
    const [busy, setBusy] = createSignal(false);
    const [fit, setFit] = createSignal<ImageFit>(props.defaultFit ?? PICTURE_FIT);
    let inputEl: HTMLInputElement | undefined;

    const onPick = async (files: File[]) => {
        if (files.length === 0 || gate.locked()) return;
        setBusy(true);
        try {
            const { pictures, leftOut } = await readPictures(files);
            engine.reportPasteNotes?.(leftOut);
            if (pictures.length === 0) return;
            await cmd.insertImageAtCaret(pictures, fit());
        } finally {
            setBusy(false);
            if (inputEl) inputEl.value = '';
        }
    };

    const disabled = () => busy() || gate.locked();
    const choose = (mode: ImageFit) => {
        menu.close();
        setFit(mode);
        inputEl?.click();
    };

    return (
        <div class="nge-split">
            <button
                class="nge-btn"
                type="button"
                aria-label={t('Insert image')}
                title={gate.title(t('Insert a picture from this device'))}
                disabled={disabled()}
                onClick={() => inputEl?.click()}
            >
                <Icon name="picture" />
                <span class="nge-btn__word">{t('Picture')}</span>
            </button>
            <button
                class="nge-btn nge-split__arrow"
                type="button"
                aria-label={t('Picture size')}
                title={gate.title(t('How large the picture comes in'))}
                disabled={disabled()}
                {...menu.trigger}
            >
                <Chevron />
            </button>
            <Show when={menu.open()}>
                <ul class="nge-menu" {...menu.list}>
                    <For each={FIT_MODES}>
                        {(mode) => (
                            <li role="none">
                                <button
                                    class="nge-menu__item"
                                    type="button"
                                    role="menuitemradio"
                                    aria-checked={fit() === mode.fit}
                                    onClick={() => choose(mode.fit)}
                                >
                                    <span>
                                        {t(mode.label)}
                                        <span class="nge-menu__hint">{t(mode.hint)}</span>
                                    </span>
                                </button>
                            </li>
                        )}
                    </For>
                </ul>
            </Show>
            <input
                ref={(el) => (inputEl = el)}
                type="file"
                multiple
                accept={PICTURE_FILES}
                style={{ display: 'none' }}
                onChange={(e) => void onPick([...(e.currentTarget.files ?? [])])}
            />
        </div>
    );
};
