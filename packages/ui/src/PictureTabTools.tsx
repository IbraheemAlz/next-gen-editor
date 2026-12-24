/**
 * The controls of the Picture and Shape tabs (issues #863 / #853), after Word:
 * how the text runs around the selected object, crop, turn and mirror, its
 * size, what somebody who cannot see it is told, and back to the picture as it
 * came. They take no props: they work on `pictureToolsFor(engine).picture()`,
 * the object that is selected on the page.
 *
 * Each of them is ONE command, one undo step. What was cropped so far counts:
 * it is a step of its own, sent before the next tool does its work.
 *
 * Word's words: "Rotate Right 90°", "Flip Horizontal". A picture that is turned
 * already is mirrored as it is SEEN (`mirrored`).
 */
import { For, Show, createEffect, createSignal, on, type Component } from 'solid-js';
import {
    createEditorCommands,
    createEditorState,
    useEngine,
    type ImageWrapMode,
} from '@nge/core';
import { AltTextDialog } from './AltTextDialog';
import { createMenu, type MenuController } from './createMenu';
import { focusEditorInput } from './focus';
import { Chevron, Icon, Tick, type IconName } from './icons';
import { t } from './language';
import { framingOf, mirrored, resetSize, turnedBy, type Framing } from './pictureModel';
import { PictureSizeDialog } from './PictureSizeDialog';
import { pictureToolsFor, type ToolPicture } from './pictureToolsState';
import { protectionGate } from './protectionGate';
import { ToolbarNumber } from './ToolbarNumber';
import './PictureTabTools.css';

const EMU_PER_PT = 12_700;

const WRAP_MODES: readonly { mode: ImageWrapMode; label: string; icon: IconName; hint: string }[] =
    [
        {
            mode: 'inline',
            label: 'In line with text',
            icon: 'wrap-inline',
            hint: 'It moves with the text around it, like a letter',
        },
        {
            mode: 'square',
            label: 'Square',
            icon: 'wrap-square',
            hint: 'Text wraps around its box',
        },
        {
            mode: 'tight',
            label: 'Tight',
            icon: 'wrap-tight',
            hint: 'Text wraps close to its outline',
        },
        {
            mode: 'through',
            label: 'Through',
            icon: 'wrap-through',
            hint: 'Text flows through its outline',
        },
        {
            mode: 'top_and_bottom',
            label: 'Top and bottom',
            icon: 'wrap-top-and-bottom',
            hint: 'Text stays above and below it',
        },
        {
            mode: 'behind_text',
            label: 'Behind text',
            icon: 'wrap-behind',
            hint: 'It sits behind the text',
        },
        {
            mode: 'in_front_of_text',
            label: 'In front of text',
            icon: 'wrap-in-front',
            hint: 'It sits over the text',
        },
    ];

/** Why the object has to stay in the line of text; `undefined` when it need
 *  not. */
const staysInLine = (p: ToolPicture | undefined): string | undefined =>
    !p || p.canFloat ? undefined : t('In a footnote or endnote it stays in line with the text');

/** The rows of Word's Wrap Text menu. */
export const WrapChoices: Component<{ menu: MenuController }> = (props) => {
    const cmd = createEditorCommands();
    const tools = pictureToolsFor(useEngine());
    const now = (): ImageWrapMode | undefined => {
        const p = tools.picture();
        return p && (p.wrap ?? 'inline');
    };
    const choose = async (mode: ImageWrapMode): Promise<void> => {
        props.menu.root().close();
        tools.finishCrop();
        const p = tools.picture();
        focusEditorInput();
        if (p && now() !== mode) await cmd.setImageWrap(p.path, p.at, mode, p.story);
    };
    return (
        <Show when={props.menu.open()}>
            <ul class="nge-menu" {...props.menu.list}>
                <For each={WRAP_MODES}>
                    {(m) => (
                        <li role="none">
                            <button
                                role="menuitemradio"
                                aria-checked={now() === m.mode}
                                class="nge-menu__item"
                                type="button"
                                data-nge-command="SET_IMAGE_WRAP"
                                title={staysInLine(tools.picture()) ?? t(m.hint)}
                                disabled={
                                    now() !== m.mode && staysInLine(tools.picture()) !== undefined
                                }
                                onClick={() => void choose(m.mode)}
                            >
                                <Tick on={now() === m.mode} />
                                <Icon name={m.icon} />
                                {t(m.label)}
                            </button>
                        </li>
                    )}
                </For>
            </ul>
        </Show>
    );
};

export const WrapTextMenu: Component = () => {
    const tools = pictureToolsFor(useEngine());
    const state = createEditorState();
    const gate = protectionGate(state, 'setImageWrap');
    const menu = createMenu();
    return (
        <div class="nge-menu-button">
            <button
                class="nge-btn"
                type="button"
                title={gate.title(t('How the text runs around it'))}
                disabled={!tools.picture() || gate.locked()}
                {...menu.trigger}
            >
                <Icon name="wrap-square" />
                <span class="nge-btn__word">{t('Wrap Text')}</span>
                <Chevron />
            </button>
            <WrapChoices menu={menu} />
        </div>
    );
};

/** Word's Layout Options, the one button that stands beside the selected
 *  object itself: the same choices. Not where there is nothing to choose. */
export const LayoutOptionsButton: Component = () => {
    const tools = pictureToolsFor(useEngine());
    const state = createEditorState();
    const gate = protectionGate(state, 'setImageWrap');
    const menu = createMenu();
    /* It stands on the page, outside the ribbon's rounds of the focus. */
    createEffect(on(menu.open, (open) => open || focusEditorInput(), { defer: true }));
    return (
        <Show when={tools.picture()?.canFloat && !gate.locked()}>
            <div
                class="nge-menu-button nge-layout-options"
                onPointerDown={(e) => e.stopPropagation()}
            >
                <button
                    class="nge-btn nge-btn--icon"
                    type="button"
                    aria-label={t('Layout options')}
                    title={t('Layout options: how the text runs around it')}
                    {...menu.trigger}
                >
                    <Icon name="wrap-square" />
                </button>
                <WrapChoices menu={menu} />
            </div>
        </Show>
    );
};

/** Turns the crop handles on the page on and off. `data-nge-crop`: a press on
 *  it is no press outside the picture. */
export const CropButton: Component = () => {
    const tools = pictureToolsFor(useEngine());
    const state = createEditorState();
    const gate = protectionGate(state, 'setImageFraming');
    return (
        <button
            class="nge-btn"
            type="button"
            aria-pressed={tools.cropping()}
            data-active={tools.cropping()}
            data-nge-command="SET_IMAGE_FRAMING"
            data-nge-crop
            title={gate.title(
                t('Drag the black handles inward. Enter, Escape or a click outside the picture finishes.'),
            )}
            disabled={!tools.picture()?.hasFile || gate.locked()}
            onClick={() => {
                if (tools.cropping()) tools.finishCrop();
                else tools.startCrop();
                focusEditorInput();
            }}
        >
            <Icon name="crop" />
            <span class="nge-btn__word">{t('Crop')}</span>
        </button>
    );
};

const TURNS: readonly { label: string; icon: IconName; next: (f: Framing) => Framing }[] = [
    { label: 'Rotate right 90°', icon: 'rotate-right', next: (f) => turnedBy(f, 90) },
    { label: 'Rotate left 90°', icon: 'rotate-left', next: (f) => turnedBy(f, -90) },
    { label: 'Flip vertical', icon: 'flip-vertical', next: (f) => mirrored(f, 'vertical') },
    { label: 'Flip horizontal', icon: 'flip-horizontal', next: (f) => mirrored(f, 'horizontal') },
];

/** Why the object stays upright; `undefined` when it need not. */
const staysUpright = (p: ToolPicture | undefined): string | undefined => {
    if (!p || p.canTurn) return undefined;
    return t(
        p.textBox
            ? 'A text box stays upright for now: its text cannot be turned yet'
            : 'This cannot be turned',
    );
};

export const RotateMenu: Component = () => {
    const tools = pictureToolsFor(useEngine());
    const state = createEditorState();
    const gate = protectionGate(state, 'setImageFraming');
    const menu = createMenu();
    const turn = (next: (f: Framing) => Framing): void => {
        menu.close();
        tools.finishCrop();
        const p = tools.picture();
        if (p?.canTurn) void tools.change({ framing: next(p.framing) });
        focusEditorInput();
    };
    return (
        <div class="nge-menu-button">
            <button
                class="nge-btn"
                type="button"
                title={gate.title(staysUpright(tools.picture()) ?? t('Turn or mirror it'))}
                disabled={!tools.picture()?.canTurn || gate.locked()}
                {...menu.trigger}
            >
                <Icon name="rotate-right" />
                <span class="nge-btn__word">{t('Rotate')}</span>
                <Chevron />
            </button>
            <Show when={menu.open()}>
                <ul class="nge-menu" {...menu.list}>
                    <For each={TURNS}>
                        {(way) => (
                            <li role="none">
                                <button
                                    role="menuitem"
                                    class="nge-menu__item"
                                    type="button"
                                    data-nge-command="SET_IMAGE_FRAMING"
                                    onClick={() => turn(way.next)}
                                >
                                    <Icon name={way.icon} />
                                    {t(way.label)}
                                </button>
                            </li>
                        )}
                    </For>
                </ul>
            </Show>
        </div>
    );
};

/** Height and width in inches. A picture keeps its proportions, a drawing need
 *  not, as in Word. */
export const PictureSizeBoxes: Component = () => {
    const cmd = createEditorCommands();
    const tools = pictureToolsFor(useEngine());
    const state = createEditorState();
    const gate = protectionGate(state, 'resizeImage');
    const locked = () => !tools.picture() || gate.locked();
    const points = (side: 'width_emu' | 'height_emu'): number | undefined => {
        const emu = tools.picture()?.size[side];
        return emu === undefined ? undefined : emu / EMU_PER_PT;
    };
    const resize = async (side: 'width_emu' | 'height_emu', pt: number): Promise<void> => {
        const p = tools.picture();
        if (!p) return;
        const other = side === 'width_emu' ? 'height_emu' : 'width_emu';
        const size = { ...p.size, [side]: Math.round(pt * EMU_PER_PT) };
        if (p.hasFile) size[other] = Math.round((p.size[other] * size[side]) / p.size[side]);
        await cmd.resizeImage(p.path, p.at, size.width_emu, size.height_emu, p.story);
    };
    const title = (alone: string, both: string) =>
        gate.title(tools.picture()?.hasFile ? both : alone);
    const common = { unit: 'in', step: 0.1, min: 3.6, max: 1584 } as const;
    return (
        <>
            <ToolbarNumber
                {...common}
                face={t('Height')}
                data-nge-command="RESIZE_IMAGE"
                label={t('Height (inches)')}
                title={title(t('Height'), t('Height; the width follows'))}
                value={points('height_emu')}
                disabled={locked()}
                onCommit={(pt) => resize('height_emu', pt)}
            />
            <ToolbarNumber
                {...common}
                face={t('Width')}
                data-nge-command="RESIZE_IMAGE"
                label={t('Width (inches)')}
                title={title(t('Width'), t('Width; the height follows'))}
                value={points('width_emu')}
                disabled={locked()}
                onCommit={(pt) => resize('width_emu', pt)}
            />
        </>
    );
};

/** Word's "Size and Position". */
export const PictureSizeButton: Component = () => {
    const tools = pictureToolsFor(useEngine());
    const state = createEditorState();
    const gate = protectionGate(state, 'setImageFraming');
    const [open, setOpen] = createSignal(false);
    return (
        <>
            <button
                class="nge-btn"
                type="button"
                title={gate.title(t('The size, the angle and the place in numbers'))}
                disabled={!tools.picture() || gate.locked()}
                onClick={() => {
                    tools.finishCrop();
                    setOpen(true);
                }}
            >
                <Icon name="picture-size" />
                <span class="nge-btn__word">{t('Size and Position…')}</span>
            </button>
            <PictureSizeDialog open={open()} onClose={() => setOpen(false)} />
        </>
    );
};

export const ResetPictureButton: Component = () => {
    const cmd = createEditorCommands();
    const tools = pictureToolsFor(useEngine());
    const state = createEditorState();
    const gate = protectionGate(state, 'setImageFraming');
    const reset = async (): Promise<void> => {
        tools.finishCrop();
        const p = tools.picture();
        focusEditorInput();
        if (!p?.hasFile) return;
        const evt = await cmd.getPictureDetails(p);
        const natural = evt.type === 'PICTURE_DETAILS' ? evt.details : undefined;
        /* Another picture meanwhile: not the one that was asked about. */
        if (tools.picture()?.key !== p.key) return;
        await tools.change({
            framing: framingOf(natural?.natural_framing),
            size: resetSize(p.framing, p.size, natural?.natural_size),
        });
    };
    return (
        <button
            class="nge-btn"
            type="button"
            data-nge-command="SET_IMAGE_FRAMING"
            title={gate.title(t('The whole picture again, upright and in its own size'))}
            disabled={!tools.picture()?.hasFile || gate.locked()}
            onClick={() => void reset()}
        >
            <Icon name="picture-reset" />
            <span class="nge-btn__word">{t('Reset Picture')}</span>
        </button>
    );
};

/** Issue #896. */
export const AltTextButton: Component = () => {
    const tools = pictureToolsFor(useEngine());
    const state = createEditorState();
    const gate = protectionGate(state, 'setImageAltText');
    const [open, setOpen] = createSignal(false);
    return (
        <>
            <button
                class="nge-btn"
                type="button"
                data-nge-command="SET_IMAGE_ALT_TEXT"
                title={gate.title(t('What somebody who cannot see it is told about it'))}
                disabled={!tools.picture() || gate.locked()}
                onClick={() => {
                    tools.finishCrop();
                    setOpen(true);
                }}
            >
                <Icon name="alt-text" />
                <span class="nge-btn__word">{t('Alt Text')}</span>
            </button>
            <AltTextDialog open={open()} onClose={() => setOpen(false)} />
        </>
    );
};
