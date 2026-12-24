/**
 * ImageWrapPicker — the image toolbar's text-wrap picker (issue #82).
 *
 * Word's "Wrap Text" menu for the selected picture: Square, Tight,
 * Through, Top and bottom, Behind text, In front of text. Each entry
 * dispatches `Command::SetImageWrap` (`cmd.setImageWrap`); the engine
 * re-runs its anchor → position → wrap → reflow loop and the body text
 * flows around the picture. The checked entry mirrors the engine's
 * `ImageRect.wrap` for the selected image — the picker never keeps its
 * own copy of the mode.
 *
 * The canvas overlay has the list of the pictures and their place, so the
 * host passes the selected image in through `image`. An INLINE picture
 * has no wrap mode: converting inline ↔ floating is not implemented in
 * the engine (it answers `ERROR`), so for an inline image the picker is
 * visibly gated — disabled, with the amber "Engine pending" badge (Honest
 * UX; the conversion is tracked by issue #137). Issue #342 — the badge
 * carries `data-nge-command` + `data-nge-pending-issue`, which
 * `tools/parity` cross-checks against `bridge::meta`
 * (`SetImageWrap` is `Partial { issue: 137 }`).
 *
 * Issue #206 — a picture inside a text-box story carries its `story`
 * chain; the picker hands it back so the wrap applies inside the box.
 */
import { For, Show, createMemo, type Component } from 'solid-js';
import {
    createEditorCommands,
    createEditorState,
    type BlockPath,
    type ImageWrapMode,
    type TextBoxHop,
} from '@nge/core';
import { focusEditorInput } from './focus';
import { Icon, type IconName } from './icons';
import { protectionGate } from './protectionGate';
import './ImageWrapPicker.css';

/** The picture the picker acts on. */
export interface ImageWrapTarget {
    path: BlockPath;
    at: number;
    /** `true` for a floating (`<wp:anchor>`) picture. */
    floating: boolean;
    /** The engine-reported mode (`ImageRect.wrap`); `undefined` inline. */
    wrap: ImageWrapMode | undefined;
    /** Issue #206 — the text-box story chain (`ImageRect.story`) of a
     *  picture inside a text box; absent / empty for a body picture. */
    story?: TextBoxHop[];
}

export interface ImageWrapPickerProps {
    /** The selected picture, or `undefined` when none is selected. */
    image: () => ImageWrapTarget | undefined;
}

export const WRAP_MODES: readonly {
    mode: ImageWrapMode;
    label: string;
    icon: IconName;
    hint: string;
}[] = [
    {
        mode: 'square',
        label: 'Square',
        icon: 'wrap-square',
        hint: 'Text wraps around the picture’s box',
    },
    {
        mode: 'tight',
        label: 'Tight',
        icon: 'wrap-tight',
        hint: 'Text wraps close to the picture’s outline',
    },
    {
        mode: 'through',
        label: 'Through',
        icon: 'wrap-through',
        hint: 'Text flows through the picture’s outline',
    },
    {
        mode: 'top_and_bottom',
        label: 'Top and bottom',
        icon: 'wrap-top-and-bottom',
        hint: 'Text stays above and below the picture',
    },
    {
        mode: 'behind_text',
        label: 'Behind text',
        icon: 'wrap-behind',
        hint: 'The picture sits behind the text',
    },
    {
        mode: 'in_front_of_text',
        label: 'In front of text',
        icon: 'wrap-in-front',
        hint: 'The picture sits over the text',
    },
];

export const ImageWrapPicker: Component<ImageWrapPickerProps> = (props) => {
    const cmd = createEditorCommands();
    /* Issue #449 - SET_IMAGE_WRAP is refused by every protection mode. */
    const state = createEditorState();
    const gate = protectionGate(state, 'setImageWrap');
    const target = createMemo(() => props.image());
    const floating = createMemo(() => target()?.floating === true);

    const choose = async (mode: ImageWrapMode) => {
        const im = target();
        if (!im || !im.floating || im.wrap === mode) return;
        await cmd.setImageWrap(im.path, im.at, mode, im.story);
        focusEditorInput();
    };

    return (
        <Show when={target()}>
            <div
                class="nge-image-wrap"
                role="radiogroup"
                aria-label="Wrap text around the picture"
                onPointerDown={(e) => e.stopPropagation()}
            >
                <span class="nge-image-wrap__label">Wrap</span>
                <For each={WRAP_MODES}>
                    {(m) => (
                        <button
                            class="nge-btn nge-btn--icon nge-image-wrap__btn"
                            classList={{ 'nge-image-wrap__btn--on': target()?.wrap === m.mode }}
                            type="button"
                            data-nge-command="SET_IMAGE_WRAP"
                            role="radio"
                            aria-checked={target()?.wrap === m.mode}
                            aria-label={m.label}
                            title={
                                gate.refusal()?.title ??
                                (floating()
                                    ? m.hint
                                    : 'Wrap modes: engine pending for inline pictures (inline ↔ floating conversion)')
                            }
                            disabled={!floating() || gate.locked()}
                            onClick={() => void choose(m.mode)}
                        >
                            <Icon name={m.icon} size={18} />
                        </button>
                    )}
                </For>
                <Show when={!floating()}>
                    <span
                        class="nge-image-wrap__badge"
                        data-nge-command="SET_IMAGE_WRAP"
                        data-nge-pending-issue="137"
                    >
                        Engine pending
                    </span>
                </Show>
            </div>
        </Show>
    );
};
