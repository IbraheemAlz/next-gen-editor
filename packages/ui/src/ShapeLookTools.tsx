/**
 * How the selected shape or text box is painted (issue #1304), on the Shape
 * tab after Word: Shape Fill, Shape Outline (its colour, weight and dashes),
 * the margins around the text and "Resize shape to fit text" (#1254).
 *
 * Every choice is ONE `SET_SHAPE_LOOK`, one undo step. What is checked is what
 * the engine reads back (`ToolPicture.look`); without it the object is no one
 * shape (a group, a chart), and the buttons say so.
 */
import { createMemo, createSignal, For, Show, type Component } from 'solid-js';
import {
    createEditorCommands,
    createEditorState,
    createThemeColors,
    useEngine,
    type Color,
    type ShapeLook,
    type ShapeLookPatch,
    type ShapePaint,
} from '@nge/core';
import { ColorPalette } from './ColorPalette';
import { createMenu, type MenuController } from './createMenu';
import { createPopover } from './createPopover';
import { Dialog } from './Dialog';
import { focusEditorInput } from './focus';
import { Chevron, Icon } from './icons';
import { t } from './language';
import { Submenu } from './PageBordersMenu';
import { fromHex, STANDARD_COLORS, themePalette, type PaletteColor } from './pagePalette';
import { pictureToolsFor, type PictureTools } from './pictureToolsState';
import { protectionGate, type ProtectionGate } from './protectionGate';
import {
    EMU_PER_PT,
    INSET_SIDES,
    insetAsks,
    OUTLINE_DASHES,
    OUTLINE_WEIGHTS,
    paletteHex,
    weightOf,
    type InsetSide,
} from './shapeLookModel';
import { ToolbarNumber } from './ToolbarNumber';
import './PageMarks.css';
import './ShapeLookTools.css';

/** Why it cannot be painted; `undefined` when it can. */
const NOT_ONE_SHAPE =
    'Only one shape or one text box can be painted: a group, a chart and a drawing of several parts keep their colors';

interface ShapeTools {
    tools: PictureTools;
    gate: ProtectionGate;
    look: () => ShapeLook | undefined;
    /** Sends what was picked for the selected object. */
    paint: (look: ShapeLookPatch) => Promise<void>;
    /** The same; says whether it was done. */
    send: (look: ShapeLookPatch) => Promise<boolean>;
}

function shapeTools(): ShapeTools {
    const cmd = createEditorCommands();
    const state = createEditorState();
    const tools = pictureToolsFor(useEngine());
    const gate = protectionGate(state, 'setShapeLook');
    /* Asked for with the tab: a menu that opens has the theme's colours, and
       the focus goes to the one in use. */
    createThemeColors();
    const send = async (look: ShapeLookPatch): Promise<boolean> => {
        const shape = tools.picture();
        if (!shape) return false;
        return (await cmd.setShapeLook(shape, look)).type !== 'ERROR';
    };
    return {
        tools,
        gate,
        look: () => tools.picture()?.look,
        paint: async (look) => {
            await send(look);
        },
        send,
    };
}

const paintOf = (color: Pick<PaletteColor, 'hex' | 'theme'> | undefined): ShapePaint | undefined => {
    if (!color) return { kind: 'none' };
    if (color.theme) return { kind: 'theme', theme: color.theme };
    const rgb = fromHex(color.hex);
    return rgb && { kind: 'color', color: rgb };
};

/** "More Colors…": a colour that no palette has. */
const MoreColors: Component<{
    open: boolean;
    title: string;
    first: string;
    onPick: (hex: string) => void;
    onClose: () => void;
}> = (props) => {
    const [draft, setDraft] = createSignal<string>();
    const hex = () => draft() ?? props.first;
    const close = () => {
        setDraft(undefined);
        props.onClose();
    };
    const pick = () => {
        const picked = hex();
        if (fromHex(picked) === undefined) return;
        close();
        props.onPick(picked);
    };
    return (
        <Dialog
            open={props.open}
            title={props.title}
            size="sm"
            onClose={close}
            footer={
                <>
                    <button class="nge-btn" type="button" onClick={close}>
                        {t('Cancel')}
                    </button>
                    <button
                        class="nge-btn nge-btn--primary"
                        type="button"
                        disabled={fromHex(hex()) === undefined}
                        onClick={pick}
                    >
                        {t('OK')}
                    </button>
                </>
            }
        >
            <div class="nge-page-marks__form">
                <label class="nge-page-marks__field">
                    <span>{t('Hex')}</span>
                    <input
                        class="nge-page-marks__input"
                        type="text"
                        dir="ltr"
                        spellcheck={false}
                        autocomplete="off"
                        autofocus
                        value={hex()}
                        aria-invalid={fromHex(hex()) === undefined}
                        onInput={(e) => setDraft(e.currentTarget.value)}
                        onKeyDown={(e) => {
                            if (e.key !== 'Enter') return;
                            e.preventDefault();
                            pick();
                        }}
                    />
                </label>
                <label class="nge-page-marks__field">
                    <span>{t('Color')}</span>
                    <input
                        class="nge-page-marks__color"
                        type="color"
                        value={fromHex(hex()) === undefined ? '#ffffff' : hex()}
                        onInput={(e) => setDraft(e.currentTarget.value)}
                    />
                </label>
            </div>
        </Dialog>
    );
};

/** The palette, "No …" and "More …" of one of the two menus. */
const ColorChoices: Component<{
    menu: MenuController;
    color: Color | undefined;
    painted: boolean;
    none: string;
    more: string;
    onPick: (color: PaletteColor | undefined) => void;
    onMore: () => void;
}> = (props) => {
    const swatches = createThemeColors();
    const hex = createMemo(() =>
        paletteHex(props.color, [...themePalette(swatches()), ...STANDARD_COLORS]),
    );
    return (
        <>
            <ColorPalette inMenu hex={hex()} onPick={(color) => props.onPick(color)} />
            <div role="separator" class="nge-menu__separator" />
            <button
                role="menuitemradio"
                aria-checked={!props.painted}
                class="nge-menu__item"
                type="button"
                data-nge-command="SET_SHAPE_LOOK"
                onClick={() => props.onPick(undefined)}
            >
                {props.none}
            </button>
            <button
                role="menuitem"
                class="nge-menu__item"
                type="button"
                onClick={() => {
                    props.menu.close({ restoreFocus: false });
                    props.onMore();
                }}
            >
                {props.more}
            </button>
        </>
    );
};

const hexOf = (c: Color | undefined): string | undefined => paletteHex(c, []);

export const ShapeFillMenu: Component = () => {
    const { tools, gate, look, paint } = shapeTools();
    const menu = createMenu();
    const [more, setMore] = createSignal(false);
    const why = () => {
        if (!tools.picture()) return undefined;
        if (!look()) return t(NOT_ONE_SHAPE);
        return look()?.can_fill ? undefined : t('A line has no area to fill');
    };
    const pick = (color: Pick<PaletteColor, 'hex' | 'theme'> | undefined) => {
        menu.close();
        focusEditorInput();
        const fill = paintOf(color);
        if (fill) void paint({ fill });
    };
    return (
        <div class="nge-menu-button">
            <button
                class="nge-btn"
                type="button"
                title={gate.title(why() ?? t('The color inside it'))}
                disabled={!look()?.can_fill || gate.locked()}
                {...menu.trigger}
            >
                <Icon name="shape-fill" />
                <span class="nge-btn__word">{t('Shape Fill')}</span>
                <Chevron />
            </button>
            <Show when={menu.open()}>
                <div class="nge-menu" {...menu.list}>
                    <ColorChoices
                        menu={menu}
                        color={look()?.fill}
                        painted={look()?.filled ?? false}
                        none={t('No Fill')}
                        more={t('More Fill Colors…')}
                        onPick={pick}
                        onMore={() => setMore(true)}
                    />
                </div>
            </Show>
            <MoreColors
                open={more()}
                title={t('Fill color')}
                first={hexOf(look()?.fill) ?? '#ffffff'}
                onPick={(hex) => pick({ hex })}
                onClose={() => setMore(false)}
            />
        </div>
    );
};

/** A sample of a line, `sample` in line widths. */
const LineSample: Component<{ pt: number; sample: string }> = (props) => (
    <svg class="nge-shape-line" viewBox="0 0 64 8" width="64" height="8" aria-hidden="true">
        <line
            x1="4"
            y1="4"
            x2="60"
            y2="4"
            stroke="currentColor"
            stroke-width={props.pt * 1.2}
            stroke-linecap={props.sample.startsWith('0') ? 'round' : 'butt'}
            stroke-dasharray={props.sample
                .split(' ')
                .map((n) => Number(n) * props.pt * 1.2)
                .join(' ')}
        />
    </svg>
);

export const ShapeOutlineMenu: Component = () => {
    const { tools, gate, look, paint } = shapeTools();
    const menu = createMenu();
    const weights = createMenu({ parent: menu });
    const dashes = createMenu({ parent: menu });
    const [more, setMore] = createSignal(false);
    const send = (change: ShapeLookPatch) => {
        menu.close();
        focusEditorInput();
        void paint(change);
    };
    const pick = (color: Pick<PaletteColor, 'hex' | 'theme'> | undefined) => {
        const outline = paintOf(color);
        if (outline) send({ outline });
    };
    const dash = () => (look()?.outlined ? look()?.outline_dash : undefined);
    return (
        <div class="nge-menu-button">
            <button
                class="nge-btn"
                type="button"
                title={gate.title(
                    tools.picture() && !look()
                        ? t(NOT_ONE_SHAPE)
                        : t('The color, the weight and the dashes of its outline'),
                )}
                disabled={!look() || gate.locked()}
                {...menu.trigger}
            >
                <Icon name="shape-outline" />
                <span class="nge-btn__word">{t('Shape Outline')}</span>
                <Chevron />
            </button>
            <Show when={menu.open()}>
                <div class="nge-menu" {...menu.list}>
                    <ColorChoices
                        menu={menu}
                        color={look()?.outline}
                        painted={look()?.outlined ?? false}
                        none={t('No Outline')}
                        more={t('More Outline Colors…')}
                        onPick={pick}
                        onMore={() => setMore(true)}
                    />
                    <div role="separator" class="nge-menu__separator" />
                    <Submenu label={t('Weight')} menu={weights}>
                        <For each={OUTLINE_WEIGHTS}>
                            {(w) => (
                                <li role="none">
                                    <button
                                        role="menuitemradio"
                                        aria-checked={weightOf(look()) === w.pt}
                                        class="nge-menu__item"
                                        type="button"
                                        onClick={() =>
                                            send({ outline_width_emu: w.pt * EMU_PER_PT })
                                        }
                                    >
                                        <bdi class="nge-shape-line__name">
                                            {t('{n} pt', { n: w.written })}
                                        </bdi>
                                        <LineSample pt={w.pt} sample="" />
                                    </button>
                                </li>
                            )}
                        </For>
                    </Submenu>
                    <Submenu label={t('Dashes')} menu={dashes}>
                        <For each={OUTLINE_DASHES}>
                            {(d) => (
                                <li role="none">
                                    <button
                                        role="menuitemradio"
                                        aria-checked={dash() === d.id}
                                        class="nge-menu__item"
                                        type="button"
                                        onClick={() => send({ outline_dash: d.id })}
                                    >
                                        <span class="nge-shape-line__name">{t(d.label)}</span>
                                        <LineSample pt={1.5} sample={d.sample} />
                                    </button>
                                </li>
                            )}
                        </For>
                    </Submenu>
                </div>
            </Show>
            <MoreColors
                open={more()}
                title={t('Outline color')}
                first={hexOf(look()?.outline) ?? '#000000'}
                onPick={(hex) => pick({ hex })}
                onClose={() => setMore(false)}
            />
        </div>
    );
};

/** The space between the edge of a box and its text, and whether the box is as
 *  high as the text. */
export const TextMarginsButton: Component = () => {
    const { tools, gate, look, paint, send } = shapeTools();
    const popover = createPopover({ escapeTo: 'document' });
    const insets = () => look()?.insets;
    const asks = insetAsks();
    const why = () => {
        if (!tools.picture()) return undefined;
        if (!look()) return t(NOT_ONE_SHAPE);
        return insets() ? undefined : t('There is no text in it');
    };
    const setSide = async (side: InsetSide, pt: number) => {
        const now = insets();
        const box = tools.picture()?.key;
        if (!now || box === undefined) return;
        const asked = asks.ask(box, now, side, Math.round(pt * EMU_PER_PT));
        let done = false;
        try {
            done = await send({ insets: asked.insets });
        } finally {
            asked.answered(done ? insets() : undefined);
        }
    };
    const fits = () => look()?.fits_text;
    const toggleFit = () => {
        const height_emu = tools.picture()?.size.height_emu;
        if (height_emu === undefined) return;
        void paint({ fit: fits() ? { kind: 'fixed', height_emu } : { kind: 'to_text' } });
    };
    return (
        <div class="nge-menu-button">
            <button
                class="nge-btn"
                type="button"
                title={gate.title(why() ?? t('The space between its edge and its text'))}
                disabled={!insets() || gate.locked()}
                {...popover.trigger}
            >
                <Icon name="text-margins" />
                <span class="nge-btn__word">{t('Text Margins')}</span>
                <Chevron />
            </button>
            <Show when={popover.open()}>
                <div
                    class="nge-popover nge-text-margins"
                    aria-label={t('Text margins')}
                    {...popover.box}
                >
                    <For each={INSET_SIDES}>
                        {(s) => (
                            <ToolbarNumber
                                unit="in"
                                step={0.05}
                                min={0}
                                max={1584}
                                face={t(s.label)}
                                data-nge-command="SET_SHAPE_LOOK"
                                label={t(s.name)}
                                title={gate.title(
                                    t('{side}: the space beside the text', { side: t(s.label) }),
                                )}
                                value={(insets()?.[s.side] ?? 0) / EMU_PER_PT}
                                disabled={!insets() || gate.locked()}
                                onCommit={(pt) => setSide(s.side, pt)}
                            />
                        )}
                    </For>
                    <label
                        class="nge-text-margins__fit"
                        title={
                            fits() === undefined
                                ? t(
                                      'The lines of this text do not run across the box: its height cannot follow them',
                                  )
                                : t('The box grows and shrinks with its text')
                        }
                    >
                        <input
                            type="checkbox"
                            data-nge-command="SET_SHAPE_LOOK"
                            checked={fits() ?? false}
                            disabled={fits() === undefined || gate.locked()}
                            onChange={toggleFit}
                        />
                        {t('Resize shape to fit text')}
                    </label>
                </div>
            </Show>
        </div>
    );
};
