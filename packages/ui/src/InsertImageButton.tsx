/**
 * InsertImageButton — Insert > Picture.
 *
 * Opens a hidden <input type="file" accept="image/*">, reads the chosen
 * blob into a Uint8Array, probes the image's intrinsic dimensions via an
 * off-DOM Image, then dispatches Command::InsertImage with the ImageBlob
 * + an ImageFit mode. The arrow beside the button says how large the picture
 * comes in (issue #44) and asks for the file.
 */
import { createSignal, For, Show, type Component } from 'solid-js';
import {
    createEditorCommands,
    createEditorState,
    type ImageFit,
    type ImageBlob,
} from '@nge/core';
import { createMenu } from './createMenu';
import { Chevron, Icon } from './icons';
import { protectionGate } from './protectionGate';

const ACCEPT = 'image/png,image/jpeg,image/gif,image/webp';

async function probeImageDimensions(
    bytes: Uint8Array,
    mime: string,
): Promise<{ width: number; height: number }> {
    /* createImageBitmap fails on some browsers for SVG / animated; fall
     * back to <img>. */
    const blob = new Blob([bytes as BlobPart], { type: mime });
    if (typeof createImageBitmap === 'function') {
        try {
            const bmp = await createImageBitmap(blob);
            const dims = { width: bmp.width, height: bmp.height };
            bmp.close?.();
            return dims;
        } catch {
            /* fall through */
        }
    }
    const url = URL.createObjectURL(blob);
    try {
        const img = await new Promise<HTMLImageElement>((resolve, reject) => {
            const el = new Image();
            el.onload = () => resolve(el);
            el.onerror = () => reject(new Error('image decode failed'));
            el.src = url;
        });
        return { width: img.naturalWidth, height: img.naturalHeight };
    } finally {
        URL.revokeObjectURL(url);
    }
}

const FIT_MODES: readonly { fit: ImageFit; label: string; hint: string }[] = [
    { fit: 'FitWidth', label: 'Fit width', hint: 'Never wider than the text' },
    { fit: 'FitPage', label: 'Fit page', hint: 'Never larger than the page' },
    { fit: 'Original', label: 'Original size', hint: 'As large as the picture is' },
];

export interface InsertImageButtonProps {
    /** Default fit mode applied at insert. Default: `FitWidth`. */
    defaultFit?: ImageFit;
}

export const InsertImageButton: Component<InsertImageButtonProps> = (props) => {
    const cmd = createEditorCommands();
    const state = createEditorState();
    const inStory = () => state.editingStory() !== undefined;
    /* Issue #449 - INSERT_IMAGE is refused by every protection mode. */
    const gate = protectionGate(state, 'insertImageAtCaret');
    const menu = createMenu();
    const [busy, setBusy] = createSignal(false);
    const [fit, setFit] = createSignal<ImageFit>(props.defaultFit ?? 'FitWidth');
    let inputEl: HTMLInputElement | undefined;

    const onPick = async (file: File) => {
        if (inStory() || gate.locked()) return;
        setBusy(true);
        try {
            const bytes = new Uint8Array(await file.arrayBuffer());
            const { width, height } = await probeImageDimensions(bytes, file.type);
            const blob: ImageBlob = {
                bytes,
                mime: file.type,
                width,
                height,
            };
            await cmd.insertImageAtCaret(blob, fit());
        } finally {
            setBusy(false);
            if (inputEl) inputEl.value = '';
        }
    };

    const disabled = () => busy() || inStory() || gate.locked();
    const title = (base: string) =>
        gate.refusal()?.title ??
        (inStory() ? 'Not available while editing a header or footer' : base);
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
                aria-label="Insert image"
                title={title('Insert a picture from this device')}
                disabled={disabled()}
                onClick={() => inputEl?.click()}
            >
                <Icon name="picture" />
                <span class="nge-btn__word">Picture</span>
            </button>
            <button
                class="nge-btn nge-split__arrow"
                type="button"
                aria-label="Picture size"
                title={title('How large the picture comes in')}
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
                                        {mode.label}
                                        <span class="nge-menu__hint">{mode.hint}</span>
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
                accept={ACCEPT}
                style={{ display: 'none' }}
                onChange={(e) => {
                    const file = e.currentTarget.files?.[0];
                    if (file) void onPick(file);
                }}
            />
        </div>
    );
};
