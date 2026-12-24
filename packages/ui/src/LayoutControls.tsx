/**
 * LayoutControls — the single buttons of the ribbon's Layout tab (and Page
 * Break, which stands on Insert). The menus with a file of their own are
 * `ColumnsMenu` (issue #705), `LineNumbersMenu`, `PageBordersMenu` and
 * `DropCapMenu` (issue #865), `MarginsMenu`, `OrientationMenu` (issue #974)
 * and `SizeMenu` (issue #998).
 *
 *   - `BreaksMenu` (Phase 3, #40) — Page Break (a manual
 *     `<w:br w:type="page"/>`, issue #75), Column Break (issue #871) and the
 *     REAL section breaks (`Command::InsertSectionBreak` Next Page /
 *     Continuous / Even / Odd, which split the document into sections with
 *     independent `<w:sectPr>` geometry). Every entry disables inside table
 *     cells: the engine rejects a cell-anchored break, and Honest UX forbids
 *     a button that silently errors. Their keys are rows of `@nge/core`
 *     `formatShortcuts.ts`; the host's input binds them.
 *   - `PageBreakButton` — the first of them, on Insert.
 *   - `ParagraphBordersButton` → `ParagraphBordersDialog`, the full per-edge
 *     style / width / colour picker (issue #41). Its pressed look reflects
 *     the live `paragraph_borders` read-back.
 *   - `PageSetupMenus` / `PageSetupButton` — Margins, Orientation and Size,
 *     and the one `PageSetupDialog` behind "Custom Margins", "More Paper
 *     Sizes" and Page Setup.
 */
import { createMemo, createSignal, For, onCleanup, Show, type Component } from 'solid-js';
import {
    createEditorCommands,
    createEditorState,
    formatShortcutLabel,
    onUiRequest,
    requestUi,
    useEngine,
    withShortcut,
    type Event,
    type SectionBreakKind,
} from '@nge/core';
import { createMenu } from './createMenu';
import { Chevron, Icon } from './icons';
import { MarginsMenu } from './MarginsMenu';
import { OrientationMenu } from './OrientationMenu';
import { PageSetupDialog } from './PageSetupDialog';
import { ParagraphBordersDialog } from './ParagraphBordersDialog';
import { protectionGate } from './protectionGate';
import { SizeMenu } from './SizeMenu';

const SECTION_BREAKS: readonly {
    kind: SectionBreakKind;
    label: string;
    what: string;
}[] = [
    {
        kind: 'NextPage',
        label: 'Section Break (Next Page)',
        what: 'Start a new section on the next page',
    },
    {
        kind: 'Continuous',
        label: 'Section Break (Continuous)',
        what: 'Start a new section on the same page',
    },
    {
        kind: 'EvenPage',
        label: 'Section Break (Even Page)',
        what: 'Start a new section on the next EVEN-numbered page (a blank filler page is added when needed)',
    },
    {
        kind: 'OddPage',
        label: 'Section Break (Odd Page)',
        what: 'Start a new section on the next ODD-numbered page (a blank filler page is added when needed — book chapters)',
    },
];

export interface BreakProps {
    /** Runs right before a break is inserted, in the same task: the host puts
     *  the engine's caret where the user sees it (behind a selected picture,
     *  issue #1024). `false`: there is no place for a break, insert none. */
    beforeInsert?: () => boolean;
}

/** Where a break can go: the body, outside its tables (the engine rejects a
 *  cell-anchored one: Word never paginates it). */
function createBreaks(props: BreakProps) {
    const cmd = createEditorCommands();
    const state = createEditorState();
    /* Issue #449 - breaks are refused by every protection mode. */
    const gate = protectionGate(
        state,
        'insertPageBreak',
        'insertColumnBreak',
        'insertSectionBreak',
    );
    const inBody = () => state.selection() !== undefined && state.editingStory() === undefined;
    const inTable = createMemo(() => state.cellProperties() !== undefined);
    const insert = (send: () => Promise<Event>) => {
        if (!inBody() || inTable() || props.beforeInsert?.() === false) return;
        void send();
    };
    return {
        gate,
        inBody,
        inTable,
        /** What a button for a `kind` break says of itself. */
        title: (kind: string, what: string) =>
            inTable() ? `${kind} breaks cannot be inserted inside a table` : what,
        page: () => insert(() => cmd.insertPageBreak()),
        column: () => insert(() => cmd.insertColumnBreak()),
        section: (kind: SectionBreakKind) => insert(() => cmd.insertSectionBreak(kind)),
    };
}

const PAGE_BREAK_TITLE = withShortcut(
    'Insert a page break at the caret — the text after it starts a new page',
    'page-break',
);
const COLUMN_BREAK_TITLE = withShortcut(
    'Insert a column break at the caret — the text after it goes on in the next column',
    'column-break',
);

export const PageBreakButton: Component<BreakProps> = (props) => {
    const breaks = createBreaks(props);
    return (
        <button
            class="nge-btn"
            type="button"
            title={breaks.gate.title(breaks.title('Page', PAGE_BREAK_TITLE))}
            disabled={!breaks.inBody() || breaks.inTable() || breaks.gate.locked()}
            onClick={breaks.page}
        >
            <Icon name="page-break" />
            <span class="nge-btn__word">Page Break</span>
        </button>
    );
};

export const BreaksMenu: Component<BreakProps> = (props) => {
    const breaks = createBreaks(props);
    /* Issue #682 - the shared menu primitive owns the popup's open state,
     * focus, arrow-key model, Escape / Tab and dismissal. */
    const menu = createMenu();
    const Entry: Component<{
        label: string;
        title: string;
        aside?: string | undefined;
        insert: () => void;
    }> = (entry) => (
        <li role="none">
            <button
                role="menuitem"
                class="nge-menu__item"
                type="button"
                disabled={breaks.inTable()}
                title={entry.title}
                onClick={() => {
                    menu.close();
                    entry.insert();
                }}
            >
                {entry.label}
                <Show when={entry.aside}>
                    <span class="nge-menu__aside">{entry.aside}</span>
                </Show>
            </button>
        </li>
    );
    return (
        <div class="nge-menu-button">
            <button
                class="nge-btn"
                type="button"
                aria-label="Insert break"
                title={breaks.gate.title('Insert a page, column or section break')}
                disabled={!breaks.inBody() || breaks.gate.locked()}
                {...menu.trigger}
            >
                <Icon name="page-break" />
                <span class="nge-btn__word">Breaks</span>
                <Chevron />
            </button>
            <Show when={menu.open()}>
                <ul class="nge-menu" {...menu.list}>
                    <Entry
                        label="Page Break"
                        title={breaks.title('Page', PAGE_BREAK_TITLE)}
                        aside={formatShortcutLabel('page-break')}
                        insert={breaks.page}
                    />
                    <Entry
                        label="Column Break"
                        title={breaks.title('Column', COLUMN_BREAK_TITLE)}
                        aside={formatShortcutLabel('column-break')}
                        insert={breaks.column}
                    />
                    <li role="separator" class="nge-menu__separator" />
                    <For each={SECTION_BREAKS}>
                        {({ kind, label, what }) => (
                            <Entry
                                label={label}
                                title={breaks.title('Section', what)}
                                insert={() => breaks.section(kind)}
                            />
                        )}
                    </For>
                </ul>
            </Show>
        </div>
    );
};

export const ParagraphBordersButton: Component = () => {
    const state = createEditorState();
    const [open, setOpen] = createSignal(false);
    const gate = protectionGate(state, 'setParagraphBorders', 'clearParagraphBorders');
    /* Pressed whenever the caret's paragraph has any edge (issue #41). */
    const hasBorders = createMemo(() => {
        const b = state.paragraphBorders();
        return (
            !!b &&
            (b.top !== undefined ||
                b.right !== undefined ||
                b.bottom !== undefined ||
                b.left !== undefined)
        );
    });
    return (
        <>
            <button
                class="nge-btn nge-btn--icon"
                type="button"
                aria-label="Paragraph borders"
                aria-haspopup="dialog"
                aria-pressed={hasBorders()}
                data-active={hasBorders()}
                title={gate.title('Paragraph borders…')}
                disabled={
                    state.selection() === undefined ||
                    state.editingStory() !== undefined ||
                    gate.locked()
                }
                onClick={() => setOpen(true)}
            >
                <Icon name="borders" />
            </button>
            <ParagraphBordersDialog open={open()} onClose={() => setOpen(false)} />
        </>
    );
};

/** Margins, Orientation, Size, and the dialog behind all three. */
export const PageSetupMenus: Component = () => {
    /** Closed, or what Page Setup opens on. */
    const [part, setPart] = createSignal<'page' | 'margins' | undefined>();
    onCleanup(onUiRequest(useEngine(), 'page-setup', () => setPart('page')));
    return (
        <>
            <MarginsMenu onCustom={() => setPart('margins')} />
            <OrientationMenu />
            <SizeMenu onCustom={() => setPart('page')} />
            <PageSetupDialog
                open={part() !== undefined}
                startAt={part() ?? 'page'}
                onClose={() => setPart(undefined)}
            />
        </>
    );
};

/** Opens the dialog of `PageSetupMenus`. */
export const PageSetupButton: Component = () => {
    const engine = useEngine();
    const state = createEditorState();
    const gate = protectionGate(state, 'setPageSetupAtCaret');
    return (
        <button
            class="nge-btn"
            type="button"
            aria-label="Page setup"
            aria-haspopup="dialog"
            title={gate.title('Page setup (paper size, orientation, section direction, margins)')}
            disabled={
                state.selection() === undefined ||
                state.editingStory() !== undefined ||
                gate.locked()
            }
            onClick={() => requestUi(engine, 'page-setup')}
        >
            <Icon name="page-setup" />
            <span class="nge-btn__word">Page Setup</span>
        </button>
    );
};
