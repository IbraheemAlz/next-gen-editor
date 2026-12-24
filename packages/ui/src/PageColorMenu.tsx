/**
 * PageColorMenu — the colour of every page (issue #860), Word's Layout ->
 * Page Color: the palette, "No Color" and "More Colors…". One
 * `SET_PAGE_COLOR` per choice, so one undo step. The colour in use is the
 * checked item. The keyboard model is `createMenu`'s.
 */
import { createSignal, createUniqueId, Show, type Component } from 'solid-js';
import { createEditorCommands, createEditorState } from '@nge/core';
import { ColorPalette } from './ColorPalette';
import { createMenu } from './createMenu';
import { Dialog } from './Dialog';
import { focusEditorInput } from './focus';
import { Chevron, Icon } from './icons';
import { t } from './language';
import { fromHex, toHex, type PaletteColor } from './pagePalette';
import { protectionGate } from './protectionGate';
import './PageMarks.css';

export const PageColorMenu: Component = () => {
    const cmd = createEditorCommands();
    const state = createEditorState();
    const menu = createMenu();
    const gate = protectionGate(state, 'setPageColor');
    const ready = () => state.selection() !== undefined && !gate.locked();
    const [more, setMore] = createSignal(false);
    const form = createUniqueId();
    /** The text of the box; the page's own colour, or nothing, as it opens. */
    const [draft, setDraft] = createSignal('');
    const [problem, setProblem] = createSignal('');

    const current = () => {
        const c = state.pageMarks()?.color;
        return c === undefined ? undefined : toHex(c);
    };

    const pick = async (picked: Pick<PaletteColor, 'hex' | 'theme'> | undefined) => {
        const color = picked && fromHex(picked.hex);
        if (picked && !color) return;
        menu.close();
        setMore(false);
        await cmd.setPageColor(color, picked?.theme);
        focusEditorInput();
    };

    const edit = (hex: string) => {
        setDraft(hex);
        setProblem('');
    };
    const applyDialog = () => {
        if (draft().trim() === (current() ?? '')) setMore(false);
        else if (fromHex(draft())) void pick({ hex: draft() });
        else setProblem(t('Enter a colour such as #1F4E79.'));
    };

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
                    <ColorPalette inMenu hex={current()} onPick={(color) => void pick(color)} />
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
                            edit(current() ?? '');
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
                            type="submit"
                            form={form}
                        >
                            {t('OK')}
                        </button>
                    </>
                }
            >
                <form
                    id={form}
                    class="nge-page-marks__form"
                    onSubmit={(e) => {
                        e.preventDefault();
                        applyDialog();
                    }}
                >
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
                            placeholder="#RRGGBB"
                            aria-invalid={problem() !== ''}
                            onInput={(e) => edit(e.currentTarget.value)}
                        />
                    </label>
                    <label class="nge-page-marks__field">
                        <span>{t('Color')}</span>
                        <input
                            class="nge-page-marks__color"
                            type="color"
                            value={fromHex(draft()) === undefined ? '#ffffff' : draft()}
                            onInput={(e) => edit(e.currentTarget.value)}
                        />
                    </label>
                    <p class="nge-form__message" role="alert">
                        {problem()}
                    </p>
                </form>
            </Dialog>
        </div>
    );
};
