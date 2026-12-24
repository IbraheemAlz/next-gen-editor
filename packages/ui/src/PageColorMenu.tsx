/**
 * PageColorMenu — the colour of every page (issue #860), Word's Layout ->
 * Page Color: ten theme colours with five shades each, ten standard colours,
 * "No Color" and "More Colors…". One `SET_PAGE_COLOR` per choice, so one undo
 * step. The colour in use is the checked item.
 *
 * The keyboard model is `createMenu`'s; inside the swatches the arrows move
 * by row and column.
 */
import { createSignal, For, Show, type Component } from 'solid-js';
import { createEditorCommands, createEditorState } from '@nge/core';
import { createMenu } from './createMenu';
import { Dialog } from './Dialog';
import { focusEditorInput } from './focus';
import { Chevron, Icon } from './icons';
import { t } from './language';
import {
    fromHex,
    gridStep,
    PALETTE_COLUMNS,
    STANDARD_COLORS,
    THEME_COLORS,
    toHex,
    type PaletteColor,
} from './pagePalette';
import { protectionGate } from './protectionGate';
import './PageMarks.css';

export const PageColorMenu: Component = () => {
    const cmd = createEditorCommands();
    const state = createEditorState();
    const menu = createMenu();
    const gate = protectionGate(state, 'setPageColor');
    const ready = () => state.selection() !== undefined && !gate.locked();
    const [more, setMore] = createSignal(false);
    const [draft, setDraft] = createSignal('#ffffff');

    const current = () => {
        const c = state.pageMarks()?.color;
        return c === undefined ? undefined : toHex(c);
    };

    const pick = async (hex: string | undefined) => {
        const color = hex === undefined ? undefined : fromHex(hex);
        if (hex !== undefined && color === undefined) return;
        menu.close();
        setMore(false);
        await cmd.setPageColor(color);
        focusEditorInput();
    };

    const onGridKey = (e: KeyboardEvent & { currentTarget: HTMLElement }) => {
        const items = Array.from(e.currentTarget.querySelectorAll<HTMLElement>('button'));
        const at = items.indexOf(e.target as HTMLElement);
        const rtl = getComputedStyle(e.currentTarget).direction === 'rtl';
        const to = gridStep(e.key, at, items.length, PALETTE_COLUMNS, rtl);
        /* Past the first / last row the menu's own arrows go on. */
        if (at < 0 || to === undefined) return;
        e.preventDefault();
        e.stopPropagation();
        items[to]?.focus();
    };

    /* One palette, one checked item: a colour that is in it twice (Orange)
       is checked where it comes first. */
    const checked = () => [...THEME_COLORS, ...STANDARD_COLORS].find((c) => c.hex === current());

    const said = (c: PaletteColor) =>
        [t(c.name), ...(c.shade ? [t(c.shade)] : [])].join(t(', '));

    const Swatches: Component<{ colors: readonly PaletteColor[]; label: string }> = (p) => (
        <div class="nge-page-color__grid" role="group" aria-label={p.label} onKeyDown={onGridKey}>
            <For each={p.colors}>
                {(c) => (
                    <button
                        class="nge-page-color__swatch"
                        type="button"
                        role="menuitemradio"
                        aria-checked={checked() === c}
                        aria-label={said(c)}
                        title={said(c)}
                        style={{ 'background-color': c.hex }}
                        onClick={() => void pick(c.hex)}
                    />
                )}
            </For>
        </div>
    );

    return (
        <div class="nge-menu-button">
            <button
                class="nge-btn"
                type="button"
                aria-label={t('Page color')}
                title={gate.title(t('Page color'))}
                disabled={!ready()}
                {...menu.trigger}
            >
                <Icon name="page-color" />
                <span class="nge-btn__word">{t('Page Color')}</span>
                <Chevron />
            </button>
            <Show when={menu.open()}>
                <div class="nge-menu" {...menu.list}>
                    <div class="nge-menu__heading" aria-hidden="true">
                        {t('Theme Colors')}
                    </div>
                    <Swatches colors={THEME_COLORS} label={t('Theme Colors')} />
                    <div class="nge-menu__heading" aria-hidden="true">
                        {t('Standard Colors')}
                    </div>
                    <Swatches colors={STANDARD_COLORS} label={t('Standard Colors')} />
                    <div role="separator" class="nge-menu__separator" />
                    <button
                        role="menuitemradio"
                        aria-checked={current() === undefined}
                        class="nge-menu__item"
                        type="button"
                        onClick={() => void pick(undefined)}
                    >
                        {t('No Color')}
                    </button>
                    <button
                        role="menuitem"
                        class="nge-menu__item"
                        type="button"
                        onClick={() => {
                            setDraft(current() ?? '#ffffff');
                            menu.close({ restoreFocus: false });
                            setMore(true);
                        }}
                    >
                        {t('More Colors…')}
                    </button>
                </div>
            </Show>

            <Dialog
                open={more()}
                title={t('Page color')}
                size="sm"
                onClose={() => setMore(false)}
                footer={
                    <>
                        <button class="nge-btn" type="button" onClick={() => setMore(false)}>
                            {t('Cancel')}
                        </button>
                        <button
                            class="nge-btn nge-btn--primary"
                            type="button"
                            disabled={fromHex(draft()) === undefined}
                            onClick={() => void pick(draft())}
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
                            value={draft()}
                            aria-invalid={fromHex(draft()) === undefined}
                            onInput={(e) => setDraft(e.currentTarget.value)}
                            onKeyDown={(e) => {
                                if (e.key !== 'Enter') return;
                                e.preventDefault();
                                void pick(draft());
                            }}
                        />
                    </label>
                    <label class="nge-page-marks__field">
                        <span>{t('Color')}</span>
                        <input
                            class="nge-page-marks__color"
                            type="color"
                            value={fromHex(draft()) === undefined ? '#ffffff' : draft()}
                            onInput={(e) => setDraft(e.currentTarget.value)}
                        />
                    </label>
                </div>
            </Dialog>
        </div>
    );
};
