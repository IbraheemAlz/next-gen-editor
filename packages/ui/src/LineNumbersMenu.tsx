/**
 * LineNumbersMenu — Word's Layout > Line Numbers (issue #865): none, one
 * count to the end, one per page or one per section for the sections the
 * selection touches (`Command::SetLineNumbering`; none is checked while they
 * differ, issue #998), "Suppress for Current Paragraph"
 * (`Command::SuppressLineNumbers`) and the options dialog.
 *
 * With Track Changes on, the section's numbering is closed with the reason
 * (`untrackedReason`); the suppression is paragraph formatting and is
 * recorded like any other.
 */
import { createMemo, createSignal, For, Show, type Component } from 'solid-js';
import { createEditorCommands, createEditorState, type LineNumberRestart } from '@nge/core';
import { createMenu } from './createMenu';
import { LineNumbersIcon } from './layoutIcons';
import { LineNumbersDialog } from './LineNumbersDialog';
import { LINE_NUMBER_RESTARTS } from './lineNumbersModel';
import { differ } from './pageSetupModel';
import { protectionGate } from './protectionGate';
import { untrackedReason } from './reviewGate';
import './LayoutMenu.css';

export const LineNumbersMenu: Component = () => {
    const cmd = createEditorCommands();
    const state = createEditorState();
    const menu = createMenu();
    const [dialogOpen, setDialogOpen] = createSignal(false);
    const gate = protectionGate(state, 'setLineNumbering', 'suppressLineNumbers');

    const section = createMemo(() =>
        state.editingStory() === undefined ? state.sectionGeometry() : undefined,
    );
    const untracked = () => untrackedReason(state);
    /** `null` = no numbers, `undefined` = the selected sections differ. */
    const current = (): LineNumberRestart | null | undefined => {
        const g = section();
        return differ(g, 'LineNumbering') ? undefined : (g?.line_numbering?.restart ?? null);
    };

    /** `undefined` = none. A choice keeps the section's other settings. */
    const choose = async (restart: LineNumberRestart | undefined) => {
        menu.close();
        await cmd.setLineNumbering(restart && { restart });
    };
    const suppress = async (on: boolean) => {
        menu.close();
        await cmd.suppressLineNumbers(on);
    };

    return (
        <div class="nge-layout-menu">
            <button
                class="nge-btn nge-layout__btn"
                type="button"
                title={gate.title('Line Numbers: number the lines in the margin')}
                disabled={section() === undefined || gate.locked()}
                {...menu.trigger}
            >
                <LineNumbersIcon size={16} />
                <span class="nge-layout__label">Line Numbers</span>
                <span aria-hidden="true">▾</span>
            </button>
            <Show when={menu.open() && section()}>
                <ul class="nge-layout-menu__list" {...menu.list}>
                    <li role="none">
                        <button
                            role="menuitemradio"
                            aria-checked={current() === null}
                            class="nge-layout-menu__item"
                            type="button"
                            disabled={untracked() !== undefined}
                            title={untracked()}
                            onClick={() => void choose(undefined)}
                        >
                            <span>None</span>
                        </button>
                    </li>
                    <For each={LINE_NUMBER_RESTARTS}>
                        {(r) => (
                            <li role="none">
                                <button
                                    role="menuitemradio"
                                    aria-checked={current() === r.id}
                                    class="nge-layout-menu__item"
                                    type="button"
                                    disabled={untracked() !== undefined}
                                    title={untracked()}
                                    onClick={() => void choose(r.id)}
                                >
                                    <span>{r.item}</span>
                                </button>
                            </li>
                        )}
                    </For>
                    <li role="none">
                        <button
                            role="menuitemcheckbox"
                            aria-checked={state.lineNumbersSuppressed()}
                            class="nge-layout-menu__item"
                            type="button"
                            onClick={() => void suppress(!state.lineNumbersSuppressed())}
                        >
                            <span>Suppress for Current Paragraph</span>
                        </button>
                    </li>
                    <li role="separator" class="nge-layout-menu__sep" />
                    <li role="none">
                        <button
                            role="menuitem"
                            class="nge-layout-menu__item"
                            type="button"
                            disabled={untracked() !== undefined}
                            title={untracked()}
                            onClick={() => {
                                menu.close();
                                setDialogOpen(true);
                            }}
                        >
                            <span>Line Numbering Options...</span>
                        </button>
                    </li>
                </ul>
            </Show>
            <LineNumbersDialog open={dialogOpen()} onClose={() => setDialogOpen(false)} />
        </div>
    );
};
