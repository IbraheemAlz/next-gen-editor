/**
 * The Picture and Shape tabs (issue #863): how the text runs around the
 * selected object, and its size. An object is selected in the host, not in the
 * engine, so the host passes it in; there is no copy of its state here.
 */
import { For, Show, type Component } from 'solid-js';
import { createEditorCommands, createEditorState } from '@nge/core';
import { createMenu } from './createMenu';
import { Chevron, Icon, Tick } from './icons';
import { WRAP_MODES, type ImageWrapTarget } from './ImageWrapPicker';
import { protectionGate } from './protectionGate';
import { ToolbarNumber } from './ToolbarNumber';

const EMU_PER_PT = 12_700;

export interface PictureTarget extends ImageWrapTarget {
    widthEmu: number;
    heightEmu: number;
    /** Whether a new height changes the width with it, as Word does for a
     *  picture and not for a shape. */
    keepsProportions: boolean;
}

const points = (emu: number | undefined) => (emu === undefined ? undefined : emu / EMU_PER_PT);

export interface PictureToolProps {
    image: () => PictureTarget | undefined;
}

export const WrapTextMenu: Component<PictureToolProps> = (props) => {
    const cmd = createEditorCommands();
    const state = createEditorState();
    const gate = protectionGate(state, 'setImageWrap');
    const menu = createMenu();
    const inline = () => props.image()?.floating === false;
    return (
        <div class="nge-menu-button">
            <button
                class="nge-btn"
                type="button"
                title={gate.title('How the text runs around the picture')}
                disabled={props.image() === undefined || gate.locked()}
                {...menu.trigger}
            >
                <Icon name="wrap-square" />
                <span class="nge-btn__word">Wrap Text</span>
                <Chevron />
            </button>
            <Show when={menu.open()}>
                <ul class="nge-menu" {...menu.list}>
                    <li role="none">
                        <button
                            role="menuitemradio"
                            aria-checked={inline()}
                            class="nge-menu__item"
                            type="button"
                            disabled={!inline()}
                            onClick={() => menu.close()}
                        >
                            <Tick on={inline()} />
                            <Icon name="wrap-inline" />
                            In line with text
                        </button>
                    </li>
                    <For each={WRAP_MODES}>
                        {(m) => {
                            const on = () => props.image()?.wrap === m.mode;
                            return (
                                <li role="none">
                                    <button
                                        role="menuitemradio"
                                        aria-checked={on()}
                                        class="nge-menu__item"
                                        type="button"
                                        title={m.hint}
                                        disabled={inline()}
                                        onClick={() => {
                                            const im = props.image();
                                            menu.close();
                                            if (!im || on()) return;
                                            void cmd.setImageWrap(im.path, im.at, m.mode, im.story);
                                        }}
                                    >
                                        <Tick on={on()} />
                                        <Icon name={m.icon} />
                                        {m.label}
                                    </button>
                                </li>
                            );
                        }}
                    </For>
                    <Show when={inline()}>
                        <li role="none" class="nge-menu__heading">
                            <span>A picture in line with text stays there for now.</span>
                            <span
                                class="nge-image-wrap__badge"
                                data-nge-command="SET_IMAGE_WRAP"
                                data-nge-pending-issue="137"
                            >
                                Engine pending
                            </span>
                        </li>
                    </Show>
                </ul>
            </Show>
        </div>
    );
};

/** Height and width in inches. */
export const PictureSizeBoxes: Component<PictureToolProps> = (props) => {
    const cmd = createEditorCommands();
    const state = createEditorState();
    const gate = protectionGate(state, 'resizeImage');
    const locked = () => props.image() === undefined || gate.locked();
    const resize = async (side: 'widthEmu' | 'heightEmu', pt: number) => {
        const im = props.image();
        if (!im) return;
        const size = { widthEmu: im.widthEmu, heightEmu: im.heightEmu };
        const other = side === 'widthEmu' ? 'heightEmu' : 'widthEmu';
        size[side] = Math.round(pt * EMU_PER_PT);
        if (im.keepsProportions) size[other] = Math.round((im[other] * size[side]) / im[side]);
        await cmd.resizeImage(im.path, im.at, size.widthEmu, size.heightEmu, im.story);
    };
    const title = (side: string, other: string) =>
        gate.title(props.image()?.keepsProportions ? `${side}; the ${other} follows` : side);
    const common = { unit: 'in', step: 0.1, min: 3.6, max: 1584 } as const;
    return (
        <>
            <ToolbarNumber
                {...common}
                face="Height"
                data-nge-command="RESIZE_IMAGE"
                label="Height (inches)"
                title={title('Height', 'width')}
                value={points(props.image()?.heightEmu)}
                disabled={locked()}
                onCommit={(pt) => resize('heightEmu', pt)}
            />
            <ToolbarNumber
                {...common}
                face="Width"
                data-nge-command="RESIZE_IMAGE"
                label="Width (inches)"
                title={title('Width', 'height')}
                value={points(props.image()?.widthEmu)}
                disabled={locked()}
                onCommit={(pt) => resize('widthEmu', pt)}
            />
        </>
    );
};
