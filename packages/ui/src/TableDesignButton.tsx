/**
 * TableDesignButton — issue #864: "Table design" with Word's table style
 * gallery, the "Table colour" dots and the six "Table Style Options".
 *
 * Everything shown is the engine's answer (`GET_TABLE_PROPERTIES`,
 * `GET_TABLE_STYLE_GALLERY`): names, sections, previews and which accent the
 * current style has. The popover stays open while the user tries styles; it
 * is a dialog, not a menu, because it holds check boxes beside the tiles.
 */
import { createSignal, For, Index, Show, type Component } from 'solid-js';
import {
    createEditorCommands,
    createEditorState,
    tEngine,
    type TableStyleOptions,
    type TableStyleSection,
    type TableStyleTile,
} from '@nge/core';
import { createPopover } from './createPopover';
import { createTableTools } from './createTableTools';
import { Chevron, Icon } from './icons';
import { t } from './language';
import { protectionGate } from './protectionGate';
import { TableStylePreview } from './TableStylePreview';
import './TableDesignButton.css';

const SECTIONS: { section: TableStyleSection; label: string }[] = [
    { section: 'Document', label: 'This Document' },
    { section: 'Plain', label: 'Plain Tables' },
    { section: 'Grid', label: 'Grid Tables' },
    { section: 'List', label: 'List Tables' },
];

const OPTIONS: { option: keyof TableStyleOptions; label: string }[] = [
    { option: 'header_row', label: 'Header Row' },
    { option: 'first_column', label: 'First Column' },
    { option: 'total_row', label: 'Total Row' },
    { option: 'last_column', label: 'Last Column' },
    { option: 'banded_rows', label: 'Banded Rows' },
    { option: 'banded_columns', label: 'Banded Columns' },
];

/** Tiles in one line of the gallery (the arrow keys' step). */
const TILES_PER_LINE = 7;

const accentName = (accent: number) =>
    accent === 0 ? t('Black') : t('Accent {n}', { n: accent });

export const TableDesignButton: Component = () => {
    const cmd = createEditorCommands();
    const state = createEditorState();
    const tools = createTableTools(cmd, state);
    let panel: HTMLElement | undefined;
    /** The one tile in the tab sequence: the table's style, else the first. */
    const focusTile = () =>
        panel?.querySelector<HTMLElement>('.nge-tdesign__tile[tabindex="0"]')?.focus();
    const popover = createPopover({
        onOpen: (box) => {
            panel = box;
            focusTile();
        },
        escapeTo: 'trigger',
    });

    /* Issue #449 — the protection modes refuse every table edit. */
    const gate = protectionGate(state, 'applyTableStyle', 'setTableProperties');
    const disabled = () => !tools.inTable() || gate.locked();
    const table = () => state.tableProperties();
    const gallery = () => state.tableStyleGallery();
    const tiles = (section: TableStyleSection) =>
        (gallery()?.tiles ?? []).filter((t) => t.section === section);

    /** Read the table and draw the gallery with its options. */
    const refresh = async (accent?: number) => {
        await tools.read();
        await cmd.getTableStyleGallery(accent);
    };

    const show = async () => {
        await refresh();
        if (table()) popover.show();
    };

    const apply = async (styleId: string | undefined) => {
        const t = table();
        if (!t) return;
        await cmd.applyTableStyle(t.table_path, styleId);
        await refresh(gallery()?.accent);
    };
    const clear = async (button: HTMLButtonElement) => {
        await apply(undefined);
        /* A table without a style disables the button, and a disabled button
           loses the focus: the panel would not hear the next key. */
        const at = document.activeElement;
        if (button.disabled && (at === button || at === document.body)) focusTile();
    };
    const recolour = async (accent: number) => {
        await refresh(accent);
        const id = gallery()?.styleInAccent;
        if (id !== undefined && id !== table()?.style_id) await apply(id);
    };
    /* The options as the user left them, until the engine's answer shows
       them: a box never jumps back meanwhile, and a second box ticked before
       that answer builds on the first. */
    const [wanted, setWanted] = createSignal<TableStyleOptions | undefined>();
    const options = () => wanted() ?? table()?.style_options;
    const setOption = async (option: keyof TableStyleOptions, on: boolean) => {
        const t = table();
        const now = options();
        if (!t || !now) return;
        const next = { ...now, [option]: on };
        setWanted(next);
        try {
            await cmd.setTableProperties(t.table_path, { style_options: next });
            await refresh(gallery()?.accent);
        } finally {
            if (wanted() === next) setWanted(undefined);
        }
    };

    /** The arrow keys walk the tiles; Tab leaves them (one is in the tab
     *  sequence). */
    const onTileKey = (e: KeyboardEvent) => {
        const all = [...(panel?.querySelectorAll<HTMLElement>('.nge-tdesign__tile') ?? [])];
        const now = all.indexOf(e.target as HTMLElement);
        if (now < 0) return;
        const forward = getComputedStyle(e.target as HTMLElement).direction === 'rtl' ? -1 : 1;
        const step: Record<string, number> = {
            ArrowRight: forward,
            ArrowLeft: -forward,
            ArrowDown: TILES_PER_LINE,
            ArrowUp: -TILES_PER_LINE,
            Home: -now,
            End: all.length - 1 - now,
        };
        const by = step[e.key];
        if (by === undefined) return;
        e.preventDefault();
        all[Math.min(all.length - 1, Math.max(0, now + by))]?.focus();
    };
    const inTabOrder = (tile: TableStyleTile) => {
        const listed = gallery()?.tiles ?? [];
        const current = listed.find((t) => t.id === table()?.style_id) ?? listed[0];
        return current?.id === tile.id;
    };

    return (
        <div class="nge-menu-button">
            <button
                class="nge-btn"
                type="button"
                aria-label={t('Table design')}
                disabled={disabled()}
                title={gate.title(
                    t(tools.inTable()
                        ? 'Table styles and style options'
                        : 'Table design: place the cursor in a table first'),
                )}
                {...popover.trigger}
                onClick={() => (popover.open() ? popover.close('trigger') : void show())}
            >
                <Icon name="table-design" />
                <span class="nge-btn__word">{t('Table Design')}</span>
                <Chevron />
            </button>
            <Show when={popover.open()}>
                <div
                    class="nge-popover nge-tdesign__panel"
                    aria-label={t('Table design')}
                    {...popover.box}
                >
                    <div class="nge-tdesign__side">
                        <fieldset class="nge-tdesign__group">
                            <legend class="nge-tdesign__heading">{t('Style Options')}</legend>
                            <div class="nge-tdesign__options">
                                <For each={OPTIONS}>
                                    {(o) => (
                                        <label class="nge-tdesign__option">
                                            <input
                                                type="checkbox"
                                                checked={options()?.[o.option] ?? false}
                                                onChange={(e) =>
                                                    void setOption(o.option, e.currentTarget.checked)
                                                }
                                            />
                                            {t(o.label)}
                                        </label>
                                    )}
                                </For>
                            </div>
                        </fieldset>
                        <div class="nge-tdesign__group" role="group" aria-label={t('Table Color')}>
                            <div class="nge-tdesign__heading">{t('Table Color')}</div>
                            <div class="nge-tdesign__dots">
                                <For each={gallery()?.swatches ?? []}>
                                    {(color, i) => (
                                        <button
                                            class="nge-tdesign__dot"
                                            type="button"
                                            aria-label={accentName(i())}
                                            title={accentName(i())}
                                            aria-pressed={gallery()?.accent === i()}
                                            style={{ background: color }}
                                            onClick={() => void recolour(i())}
                                        />
                                    )}
                                </For>
                            </div>
                        </div>
                    </div>
                    <div class="nge-tdesign__gallery" onKeyDown={onTileKey}>
                        <For each={SECTIONS}>
                            {(s) => (
                                <Show when={tiles(s.section).length > 0}>
                                    <div role="group" aria-label={t(s.label)}>
                                        <div class="nge-tdesign__heading">{t(s.label)}</div>
                                        <div class="nge-tdesign__tiles">
                                            {/* By place: every choice brings the
                                                tiles anew, and a button made
                                                anew has lost the focus. */}
                                            <Index each={tiles(s.section)}>
                                                {(tile) => (
                                                    <button
                                                        class="nge-tdesign__tile"
                                                        type="button"
                                                        aria-label={tEngine(tile().name)}
                                                        title={tEngine(tile().name)}
                                                        aria-pressed={table()?.style_id === tile().id}
                                                        tabIndex={inTabOrder(tile()) ? 0 : -1}
                                                        onClick={() => void apply(tile().id)}
                                                    >
                                                        <TableStylePreview
                                                            tile={tile()}
                                                            rtl={table()?.bidi_visual ?? false}
                                                        />
                                                    </button>
                                                )}
                                            </Index>
                                        </div>
                                    </div>
                                </Show>
                            )}
                        </For>
                    </div>
                    <button
                        class="nge-btn nge-tdesign__clear"
                        type="button"
                        disabled={table()?.style_id === undefined}
                        title={t('Remove the table style')}
                        onClick={(e) => void clear(e.currentTarget)}
                    >
                        {t('Clear')}
                    </button>
                </div>
            </Show>
        </div>
    );
};
