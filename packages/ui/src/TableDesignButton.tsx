/**
 * TableDesignButton — issue #864: "Table design" with Word's table style
 * gallery, the "Table colour" dots and the six "Table Style Options".
 *
 * Everything shown is the engine's answer (`GET_TABLE_PROPERTIES`,
 * `GET_TABLE_STYLE_GALLERY`): names, sections, previews and which accent the
 * current style has. The popover stays open while the user tries styles; it
 * is a dialog, not a menu, because it holds check boxes beside the tiles.
 */
import {
    createEffect,
    createSignal,
    For,
    Index,
    onCleanup,
    Show,
    type Component,
} from 'solid-js';
import {
    createEditorCommands,
    createEditorState,
    type TableStyleOptions,
    type TableStyleSection,
    type TableStyleTile,
} from '@nge/core';
import { createTableTools } from './createTableTools';
import { focusEditorInput } from './focus';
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

const accentName = (accent: number) => (accent === 0 ? 'Black' : `Accent ${accent}`);

export const TableDesignButton: Component = () => {
    const cmd = createEditorCommands();
    const state = createEditorState();
    const tools = createTableTools(cmd, state);
    const [open, setOpen] = createSignal(false);
    let root: HTMLDivElement | undefined;
    let trigger: HTMLButtonElement | undefined;
    let panel: HTMLDivElement | undefined;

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
        if (!table()) return;
        setOpen(true);
        const box = panel?.getBoundingClientRect();
        if (panel && box) {
            const over = Math.max(0, box.right - window.innerWidth) + Math.min(0, box.left);
            panel.style.translate = `${-over}px`;
        }
        focusTile();
    };
    /** The one tile in the tab sequence: the table's style, else the first. */
    const focusTile = () =>
        panel?.querySelector<HTMLElement>('.nge-tdesign__tile[tabindex="0"]')?.focus();
    const close = (focusTrigger: boolean) => {
        setOpen(false);
        if (focusTrigger) trigger?.focus();
        else focusEditorInput();
    };

    /* A press outside closes and decides where the focus goes. */
    createEffect(() => {
        if (!open()) return;
        const away = (e: PointerEvent) => {
            if (!root?.contains(e.target as Node)) setOpen(false);
        };
        window.addEventListener('pointerdown', away, true);
        onCleanup(() => window.removeEventListener('pointerdown', away, true));
    });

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
        <div class="nge-tdesign" ref={root}>
            <button
                ref={trigger}
                class="nge-btn"
                type="button"
                aria-haspopup="dialog"
                aria-expanded={open()}
                disabled={disabled()}
                title={gate.title(
                    tools.inTable()
                        ? 'Table styles and style options'
                        : 'Table design: place the cursor in a table first',
                )}
                onClick={() => (open() ? close(true) : void show())}
            >
                Table design
            </button>
            <Show when={open()}>
                <div
                    ref={panel}
                    class="nge-tdesign__panel"
                    role="dialog"
                    aria-label="Table design"
                    onKeyDown={(e) => {
                        if (e.key !== 'Escape') return;
                        e.preventDefault();
                        close(true);
                    }}
                >
                    <div class="nge-tdesign__side">
                        <fieldset class="nge-tdesign__group">
                            <legend class="nge-tdesign__heading">Style Options</legend>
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
                                            {o.label}
                                        </label>
                                    )}
                                </For>
                            </div>
                        </fieldset>
                        <div class="nge-tdesign__group" role="group" aria-label="Table Color">
                            <div class="nge-tdesign__heading">Table Color</div>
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
                                    <div role="group" aria-label={s.label}>
                                        <div class="nge-tdesign__heading">{s.label}</div>
                                        <div class="nge-tdesign__tiles">
                                            {/* By place: every choice brings the
                                                tiles anew, and a button made
                                                anew has lost the focus. */}
                                            <Index each={tiles(s.section)}>
                                                {(tile) => (
                                                    <button
                                                        class="nge-tdesign__tile"
                                                        type="button"
                                                        aria-label={tile().name}
                                                        title={tile().name}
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
                        title="Remove the table style"
                        onClick={(e) => void clear(e.currentTarget)}
                    >
                        Clear
                    </button>
                </div>
            </Show>
        </div>
    );
};
