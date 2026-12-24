/**
 * LayoutControls — toolbar ribbon for section + paragraph layout.
 *
 * Controls:
 *   1. Columns menu (`ColumnsMenu`, issue #705) — One / Two / Three /
 *      Left / Right and "More Columns" (`ColumnsDialog`) →
 *      `Command::SetColumns` against the section containing the caret.
 *   2. Breaks menu (Phase 3, #40) — Page Break (`Ctrl+Enter`,
 *      `Command::InsertPageBreak`: a manual `<w:br w:type="page"/>`
 *      FORM FEED at the caret, issue #75) plus the REAL section breaks
 *      (`Command::InsertSectionBreak` Next Page / Continuous / Even /
 *      Odd, which split the document into sections with independent
 *      `<w:sectPr>` geometry). Every entry disables inside table cells
 *      — the engine rejects a cell-anchored page or section break, and
 *      Honest UX forbids a button that silently errors.
 *   3. Line Numbers menu (`LineNumbersMenu`, issue #865) — none /
 *      continuous / per page / per section, "Suppress for Current
 *      Paragraph" and the options dialog.
 *   4. Drop Cap menu (`DropCapMenu`, issue #865) — none / dropped / in
 *      margin and the options dialog.
 *   5. Paragraph Borders button → opens `ParagraphBordersDialog`, the
 *      full per-edge style/width/colour picker (issue #41). Its active
 *      state reflects the live `paragraph_borders` read-back.
 *   6. Page Borders menu (`PageBordersMenu`, issue #865) — the lines
 *      around the page and the pages that have them.
 *   7. Margins menu (`MarginsMenu`) — Word's margin presets →
 *      `Command::SetPageMargins`; "Custom Margins" opens Page Setup on
 *      its margins.
 *   8. Page Setup… → `PageSetupDialog` (orientation, section direction,
 *      margins).
 *
 * See `crates/bridge/src/command.rs` for the wire types and
 * `crates/engine/src/lib.rs::set_section_columns_at` /
 * `::insert_text` (the page-break FORM FEED) / `::insert_section_break_at` /
 * `::set_paragraph_borders` for the mutation paths.
 */
import {
    createEffect,
    createMemo,
    createSignal,
    onCleanup,
    Show,
    type Component,
} from 'solid-js';
import {
    createEditorCommands,
    createEditorState,
    type SectionBreakKind,
} from '@nge/core';
import { ColumnsMenu } from './ColumnsMenu';
import { createMenu } from './createMenu';
import { DropCapMenu } from './DropCapMenu';
import { LineNumbersMenu } from './LineNumbersMenu';
import { MarginsMenu } from './MarginsMenu';
import { PageBordersMenu } from './PageBordersMenu';
import { PageSetupDialog } from './PageSetupDialog';
import { ParagraphBordersDialog } from './ParagraphBordersDialog';
import { protectionGate } from './protectionGate';
import './LayoutControls.css';
import './LayoutMenu.css';

export interface LayoutControlsProps {
    /** Whether to bind `Ctrl+Enter` to InsertPageBreak. Default true. */
    bindShortcuts?: boolean;
    /** The space (pt) the Columns menu's presets put between columns.
     *  Default 36 pt, Word's half inch. */
    gutterPt?: number;
}

export const LayoutControls: Component<LayoutControlsProps> = (props) => {
    const cmd = createEditorCommands();
    const state = createEditorState();
    /** Closed, or what Page Setup opens on. */
    const [pageSetup, setPageSetup] = createSignal<'closed' | 'page' | 'margins'>('closed');
    const [bordersOpen, setBordersOpen] = createSignal(false);

    /* Active state reflects the live document (issue #41 read-back):
       the button lights up whenever the caret paragraph has any edge. */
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

    /* Caret-availability gate: every layout command needs a caret. The
     * SDK helpers throw when state.selection() is undefined, so disable
     * the controls until the first SELECTION_CHANGED arrives. Phase 3
     * (#39): every command this ribbon dispatches (columns, breaks,
     * borders, page setup) is engine-gated during header/footer story
     * editing — grey the whole ribbon rather than let clicks die in an
     * invisible Event::Error (Honest UX). */
    const hasCaret = createMemo(() => state.selection() !== undefined);
    const inStory = createMemo(() => state.editingStory() !== undefined);
    const ready = createMemo(() => hasCaret() && !inStory());
    /* Issue #449 - breaks, borders and page setup are refused by every
     * protection mode; grey them with the reason instead of a toast. (The
     * menus with a file of their own gate themselves.) */
    const breaksGate = protectionGate(state, 'insertPageBreak', 'insertSectionBreak');
    const bordersGate = protectionGate(state, 'setParagraphBorders', 'clearParagraphBorders');
    const pageSetupGate = protectionGate(
        state,
        'setPageMarginsAtCaret',
        'setPageOrientationAtCaret',
        'setSectionDirectionAtCaret',
    );

    /* Issue #682 - the shared menu primitive owns the Breaks popup's
     * open state, focus, arrow-key model, Escape / Tab and dismissal. */
    const breaksMenu = createMenu();

    /* Phase 3 (#40) — section boundaries cannot live inside table
     * cells; the entries grey out there rather than silently erroring. */
    const inTable = createMemo(() => state.cellProperties() !== undefined);

    /* Issue #75 — a manual page break inside a table cell is rejected
     * by the engine (Word never paginates it), so the entry greys out
     * there and Ctrl+Enter is swallowed rather than erroring. */
    const insertBreak = async () => {
        if (!ready() || inTable()) return;
        breaksMenu.close();
        await cmd.insertPageBreak();
    };

    const insertSectionBreak = async (kind: SectionBreakKind) => {
        if (!ready() || inTable()) return;
        breaksMenu.close();
        await cmd.insertSectionBreak(kind);
    };

    /* Ctrl+Enter — Word's page-break shortcut: the document's, not that of
     * a dialog open over it. */
    createEffect(() => {
        if (props.bindShortcuts === false) return;
        const handler = (e: KeyboardEvent) => {
            if (e.target instanceof Element && e.target.closest('[aria-modal="true"]')) return;
            const ctrl = e.ctrlKey || e.metaKey;
            if (ctrl && e.key === 'Enter') {
                e.preventDefault();
                void insertBreak();
            }
        };
        window.addEventListener('keydown', handler);
        onCleanup(() => window.removeEventListener('keydown', handler));
    });

    return (
        <div class="nge-layout" role="group" aria-label="Layout">
            <ColumnsMenu gutterPt={props.gutterPt} />

            <div class="nge-layout-menu">
                <button
                    class="nge-btn nge-layout__btn"
                    type="button"
                    aria-label="Insert break"
                    title={breaksGate.title('Insert a page or section break')}
                    disabled={!ready() || breaksGate.locked()}
                    {...breaksMenu.trigger}
                >
                    <span class="nge-layout__icon" aria-hidden="true">↵</span>
                    <span>Breaks</span>
                    <span aria-hidden="true">▾</span>
                </button>
                <Show when={breaksMenu.open()}>
                    <ul class="nge-layout-menu__list" {...breaksMenu.list}>
                        <li role="none">
                            <button
                                role="menuitem"
                                class="nge-layout-menu__item"
                                type="button"
                                disabled={inTable()}
                                title={
                                    inTable()
                                        ? 'Page breaks cannot be inserted inside a table'
                                        : 'Insert a page break at the caret — the text after it starts a new page (Ctrl+Enter)'
                                }
                                onClick={() => void insertBreak()}
                            >
                                <span>Page Break</span>
                                <span class="nge-layout-menu__aside">Ctrl+Enter</span>
                            </button>
                        </li>
                        <li role="separator" class="nge-layout-menu__sep" />
                        <li role="none">
                            <button
                                role="menuitem"
                                class="nge-layout-menu__item"
                                type="button"
                                disabled={inTable()}
                                title={
                                    inTable()
                                        ? 'Section breaks cannot be inserted inside a table'
                                        : 'Start a new section on the next page'
                                }
                                onClick={() => void insertSectionBreak('NextPage')}
                            >
                                <span>Section Break (Next Page)</span>
                            </button>
                        </li>
                        <li role="none">
                            <button
                                role="menuitem"
                                class="nge-layout-menu__item"
                                type="button"
                                disabled={inTable()}
                                title={
                                    inTable()
                                        ? 'Section breaks cannot be inserted inside a table'
                                        : 'Start a new section on the same page'
                                }
                                onClick={() => void insertSectionBreak('Continuous')}
                            >
                                <span>Section Break (Continuous)</span>
                            </button>
                        </li>
                        <li role="none">
                            <button
                                role="menuitem"
                                class="nge-layout-menu__item"
                                type="button"
                                disabled={inTable()}
                                title={
                                    inTable()
                                        ? 'Section breaks cannot be inserted inside a table'
                                        : 'Start a new section on the next EVEN-numbered page (a blank filler page is added when needed)'
                                }
                                onClick={() => void insertSectionBreak('EvenPage')}
                            >
                                <span>Section Break (Even Page)</span>
                            </button>
                        </li>
                        <li role="none">
                            <button
                                role="menuitem"
                                class="nge-layout-menu__item"
                                type="button"
                                disabled={inTable()}
                                title={
                                    inTable()
                                        ? 'Section breaks cannot be inserted inside a table'
                                        : 'Start a new section on the next ODD-numbered page (a blank filler page is added when needed — book chapters)'
                                }
                                onClick={() => void insertSectionBreak('OddPage')}
                            >
                                <span>Section Break (Odd Page)</span>
                            </button>
                        </li>
                    </ul>
                </Show>
            </div>

            <LineNumbersMenu />

            <DropCapMenu />

            <button
                class="nge-btn nge-layout__btn"
                type="button"
                aria-label="Paragraph borders"
                aria-pressed={hasBorders()}
                data-active={hasBorders()}
                title={bordersGate.title('Paragraph borders…')}
                disabled={!ready() || bordersGate.locked()}
                onClick={() => setBordersOpen(true)}
            >
                <span class="nge-layout__borders-icon" aria-hidden="true">▢</span>
                <span>Borders…</span>
            </button>

            <PageBordersMenu />

            <MarginsMenu onCustom={() => setPageSetup('margins')} />

            <button
                class="nge-btn nge-layout__btn"
                type="button"
                aria-label="Page setup"
                title={pageSetupGate.title(
                    'Page setup (orientation, section direction, margins)',
                )}
                disabled={!ready() || pageSetupGate.locked()}
                onClick={() => setPageSetup('page')}
            >
                <span class="nge-layout__icon" aria-hidden="true">▤</span>
                <span>Page Setup…</span>
            </button>

            <Show when={!hasCaret()}>
                <span class="nge-layout__hint" role="status">
                    Place the caret in the document to enable layout controls.
                </span>
            </Show>

            <PageSetupDialog
                open={pageSetup() !== 'closed'}
                startAt={pageSetup() === 'margins' ? 'margins' : 'page'}
                onClose={() => setPageSetup('closed')}
            />

            <ParagraphBordersDialog
                open={bordersOpen()}
                onClose={() => setBordersOpen(false)}
            />
        </div>
    );
};
