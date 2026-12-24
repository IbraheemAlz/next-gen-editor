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
import { t } from './language';
import { MarginsMenu } from './MarginsMenu';
import { OrientationMenu } from './OrientationMenu';
import { PageSetupDialog } from './PageSetupDialog';
import { PARAGRAPH_EDGES } from './borderDraft';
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

const NOT_IN_TABLE = {
    page: 'Page breaks cannot be inserted inside a table',
    column: 'Column breaks cannot be inserted inside a table',
    section: 'Section breaks cannot be inserted inside a table',
} as const;

/** Where a break can go: the text, outside its tables (the engine rejects a
 *  cell-anchored one: Word never paginates it). A page and a column break go
 *  into an open header or footer as well (issue #1302), where they start a
 *  line; a new section only begins in the body. */
function createBreaks() {
    const cmd = createEditorCommands();
    const state = createEditorState();
    const gate = protectionGate(
        state,
        'insertPageBreak',
        'insertColumnBreak',
        'insertTextWrappingBreak',
        'insertSectionBreak',
    );
    const gates = {
        page: protectionGate(state, 'insertPageBreak'),
        column: protectionGate(state, 'insertColumnBreak'),
        section: protectionGate(state, 'insertSectionBreak'),
    };
    type Kind = keyof typeof gates;
    const ready = () => state.selection() !== undefined;
    const inTable = createMemo(() => state.cellProperties() !== undefined);
    const fits = (kind: Kind) => ready() && !gates[kind].closed() && !inTable();
    const insert = (kind: Kind, send: () => Promise<Event>) => {
        if (fits(kind)) void send();
    };
    return {
        gate,
        ready,
        /** Whether a `kind` break can go here. */
        fits,
        inBand: () => state.editingStory() !== undefined,
        /** What a button for a `kind` break says of itself. */
        title: (kind: Kind, what: string) =>
            gates[kind].title(ready() && inTable() ? t(NOT_IN_TABLE[kind]) : what),
        page: () => insert('page', () => cmd.insertPageBreak()),
        column: () => insert('column', () => cmd.insertColumnBreak()),
        /** A line break, so it goes into a table and a header too. */
        textWrapping: () => {
            if (ready()) void cmd.insertTextWrappingBreak();
        },
        section: (kind: SectionBreakKind) =>
            insert('section', () => cmd.insertSectionBreak(kind)),
    };
}

const pageBreakTitle = (inBand: boolean) =>
    withShortcut(
        inBand
            ? t('Insert a page break at the caret — in a header or footer it starts a new line')
            : t('Insert a page break at the caret — the text after it starts a new page'),
        'page-break',
    );
const columnBreakTitle = (inBand: boolean) =>
    withShortcut(
        inBand
            ? t('Insert a column break at the caret — in a header or footer it starts a new line')
            : t('Insert a column break at the caret — the text after it goes on in the next column'),
        'column-break',
    );
const TEXT_WRAPPING_BREAK =
    'Insert a text wrapping break at the caret — the text after it goes on below the pictures beside the line';

export const PageBreakButton: Component = () => {
    const breaks = createBreaks();
    return (
        <button
            class="nge-btn"
            type="button"
            title={breaks.title('page', pageBreakTitle(breaks.inBand()))}
            disabled={!breaks.fits('page') || breaks.gate.locked()}
            onClick={breaks.page}
        >
            <Icon name="page-break" />
            <span class="nge-btn__word">{t('Page Break')}</span>
        </button>
    );
};

export const BreaksMenu: Component = () => {
    const breaks = createBreaks();
    /* Issue #682 - the shared menu primitive owns the popup's open state,
     * focus, arrow-key model, Escape / Tab and dismissal. */
    const menu = createMenu();
    const Entry: Component<{
        label: string;
        title: string;
        aside?: string | undefined;
        /** Whether it can go where the caret is. */
        fits: boolean;
        insert: () => void;
    }> = (entry) => (
        <li role="none">
            <button
                role="menuitem"
                class="nge-menu__item"
                type="button"
                disabled={!entry.fits}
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
                aria-label={t('Insert break')}
                title={breaks.gate.title(t('Insert a page, column or section break'))}
                disabled={!breaks.ready() || breaks.gate.locked()}
                {...menu.trigger}
            >
                <Icon name="page-break" />
                <span class="nge-btn__word">{t('Breaks')}</span>
                <Chevron />
            </button>
            <Show when={menu.open()}>
                <ul class="nge-menu" {...menu.list}>
                    <Entry
                        label={t('Page Break')}
                        title={breaks.title('page', pageBreakTitle(breaks.inBand()))}
                        aside={formatShortcutLabel('page-break')}
                        fits={breaks.fits('page')}
                        insert={breaks.page}
                    />
                    <Entry
                        label={t('Column Break')}
                        title={breaks.title('column', columnBreakTitle(breaks.inBand()))}
                        aside={formatShortcutLabel('column-break')}
                        fits={breaks.fits('column')}
                        insert={breaks.column}
                    />
                    <Entry
                        label={t('Text Wrapping Break')}
                        title={t(TEXT_WRAPPING_BREAK)}
                        fits
                        insert={breaks.textWrapping}
                    />
                    <li role="separator" class="nge-menu__separator" />
                    <For each={SECTION_BREAKS}>
                        {({ kind, label, what }) => (
                            <Entry
                                label={t(label)}
                                title={breaks.title('section', t(what))}
                                fits={breaks.fits('section')}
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
        const borders = state.paragraphBorders();
        return PARAGRAPH_EDGES.some((edge) => borders?.[edge] !== undefined);
    });
    return (
        <>
            <button
                class="nge-btn nge-btn--icon"
                type="button"
                aria-label={t('Paragraph borders')}
                aria-haspopup="dialog"
                aria-pressed={hasBorders()}
                data-active={hasBorders()}
                title={gate.title(t('Paragraph borders…'))}
                disabled={state.selection() === undefined || gate.locked()}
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
            aria-label={t('Page setup')}
            aria-haspopup="dialog"
            title={gate.title(
                t('Page setup (paper size, orientation, section direction, margins)'),
            )}
            disabled={state.selection() === undefined || gate.closed() || gate.locked()}
            onClick={() => requestUi(engine, 'page-setup')}
        >
            <Icon name="page-setup" />
            <span class="nge-btn__word">{t('Page Setup')}</span>
        </button>
    );
};
