/**
 * LayoutControls — the single buttons of the ribbon's Layout tab (and Page
 * Break, which stands on Insert). The menus with a file of their own are
 * `ColumnsMenu` (issue #705), `LineNumbersMenu`, `PageBordersMenu` and
 * `DropCapMenu` (issue #865), `MarginsMenu`, `OrientationMenu` and
 * `PageSizeMenu` (issue #863).
 *
 *   - `BreaksMenu` (Phase 3, #40) — Page Break plus the
 *     REAL section breaks (`Command::InsertSectionBreak` Next Page /
 *     Continuous / Even / Odd, which split the document into sections with
 *     independent `<w:sectPr>` geometry). Every entry disables inside table
 *     cells: the engine rejects a cell-anchored page or section break, and
 *     Honest UX forbids a button that silently errors.
 *   - `PageBreakButton` — a manual `<w:br w:type="page"/>` at the caret
 *     (issue #75). It owns Ctrl+Enter.
 *   - `ParagraphBordersButton` → `ParagraphBordersDialog`, the full per-edge
 *     style / width / colour picker (issue #41). Its pressed look reflects
 *     the live `paragraph_borders` read-back.
 *   - `PageSetupMenus` / `PageSetupButton` — Margins, Orientation and Size,
 *     and the one `PageSetupDialog` behind "Custom Margins", "More Paper
 *     Sizes" and Page Setup.
 */
import {
    createEffect,
    createMemo,
    createSignal,
    For,
    onCleanup,
    Show,
    type Component,
} from 'solid-js';
import {
    createEditorCommands,
    createEditorState,
    onUiRequest,
    requestUi,
    useEngine,
    type SectionBreakKind,
} from '@nge/core';
import { createMenu } from './createMenu';
import { Chevron, Icon } from './icons';
import { MarginsMenu } from './MarginsMenu';
import { OrientationMenu, PageSizeMenu } from './PageMenus';
import { PageSetupDialog, type PageSetupPart } from './PageSetupDialog';
import { ParagraphBordersDialog } from './ParagraphBordersDialog';
import { protectionGate } from './protectionGate';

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

/** Where a break can go: the body, outside its tables (the engine rejects a
 *  cell-anchored one: Word never paginates it). */
function createBreaks() {
    const cmd = createEditorCommands();
    const state = createEditorState();
    /* Issue #449 - breaks are refused by every protection mode. */
    const gate = protectionGate(state, 'insertPageBreak', 'insertSectionBreak');
    const inBody = () => state.selection() !== undefined && state.editingStory() === undefined;
    const inTable = createMemo(() => state.cellProperties() !== undefined);
    const possible = () => inBody() && !inTable();
    return {
        gate,
        inBody,
        inTable,
        insertPage: async () => {
            if (possible()) await cmd.insertPageBreak();
        },
        insertSection: async (kind: SectionBreakKind) => {
            if (possible()) await cmd.insertSectionBreak(kind);
        },
    };
}

const PAGE_BREAK_TITLE =
    'Insert a page break at the caret — the text after it starts a new page (Ctrl+Enter)';

export interface PageBreakButtonProps {
    /** Whether Ctrl+Enter inserts one too. Default true. */
    bindShortcut?: boolean;
}

export const PageBreakButton: Component<PageBreakButtonProps> = (props) => {
    const breaks = createBreaks();

    /* Ctrl+Enter — Word's page-break shortcut: the document's, not that of
     * a dialog open over it. */
    createEffect(() => {
        if (props.bindShortcut === false) return;
        const handler = (e: KeyboardEvent) => {
            if (e.target instanceof Element && e.target.closest('[aria-modal="true"]')) return;
            const ctrl = e.ctrlKey || e.metaKey;
            if (ctrl && e.key === 'Enter') {
                e.preventDefault();
                void breaks.insertPage();
            }
        };
        window.addEventListener('keydown', handler);
        onCleanup(() => window.removeEventListener('keydown', handler));
    });

    return (
        <button
            class="nge-btn"
            type="button"
            title={breaks.gate.title(
                breaks.inTable()
                    ? 'Page breaks cannot be inserted inside a table'
                    : PAGE_BREAK_TITLE,
            )}
            disabled={!breaks.inBody() || breaks.inTable() || breaks.gate.locked()}
            onClick={() => void breaks.insertPage()}
        >
            <Icon name="page-break" />
            <span class="nge-btn__word">Page Break</span>
        </button>
    );
};

export const BreaksMenu: Component = () => {
    const breaks = createBreaks();
    /* Issue #682 - the shared menu primitive owns the popup's open state,
     * focus, arrow-key model, Escape / Tab and dismissal. */
    const menu = createMenu();
    return (
        <div class="nge-menu-button">
            <button
                class="nge-btn"
                type="button"
                aria-label="Insert break"
                title={breaks.gate.title('Insert a page or section break')}
                disabled={!breaks.inBody() || breaks.gate.locked()}
                {...menu.trigger}
            >
                <Icon name="page-break" />
                <span class="nge-btn__word">Breaks</span>
                <Chevron />
            </button>
            <Show when={menu.open()}>
                <ul class="nge-menu" {...menu.list}>
                    <li role="none">
                        <button
                            role="menuitem"
                            class="nge-menu__item"
                            type="button"
                            disabled={breaks.inTable()}
                            title={
                                breaks.inTable()
                                    ? 'Page breaks cannot be inserted inside a table'
                                    : PAGE_BREAK_TITLE
                            }
                            onClick={() => {
                                menu.close();
                                void breaks.insertPage();
                            }}
                        >
                            Page Break
                            <span class="nge-menu__aside">Ctrl+Enter</span>
                        </button>
                    </li>
                    <li role="separator" class="nge-menu__separator" />
                    <For each={SECTION_BREAKS}>
                        {({ kind, label, what }) => (
                            <li role="none">
                                <button
                                    role="menuitem"
                                    class="nge-menu__item"
                                    type="button"
                                    disabled={breaks.inTable()}
                                    title={
                                        breaks.inTable()
                                            ? 'Section breaks cannot be inserted inside a table'
                                            : what
                                    }
                                    onClick={() => {
                                        menu.close();
                                        void breaks.insertSection(kind);
                                    }}
                                >
                                    {label}
                                </button>
                            </li>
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
    const [part, setPart] = createSignal<PageSetupPart | undefined>();
    onCleanup(onUiRequest(useEngine(), 'page-setup', () => setPart('page')));
    return (
        <>
            <MarginsMenu onCustom={() => setPart('margins')} />
            <OrientationMenu />
            <PageSizeMenu onCustom={() => setPart('paper')} />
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
            title={gate.title('Page setup (paper, orientation, section direction, margins)')}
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
