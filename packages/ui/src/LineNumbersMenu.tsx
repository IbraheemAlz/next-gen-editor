/**
 * LineNumbersMenu — Word's Layout > Line Numbers (issue #865): none, one
 * count to the end, one per page or one per section for the sections the
 * selection touches (`Command::SetLineNumbering`; none is checked while they
 * differ, issue #998), "Suppress for Current Paragraph"
 * (`Command::SuppressLineNumbers`) and the options dialog. All of it is
 * recorded while Track Changes is on: the numbering with the section (issue
 * #967), the suppression with the paragraph.
 */
import { createMemo, createSignal, For, Show, type Component } from 'solid-js';
import { createEditorCommands, createEditorState, type LineNumberRestart } from '@nge/core';
import { createMenu } from './createMenu';
import { Chevron } from './icons';
import { t } from './language';
import { LineNumbersIcon } from './layoutIcons';
import { LineNumbersDialog } from './LineNumbersDialog';
import { LINE_NUMBER_RESTARTS } from './lineNumbersModel';
import { differ } from './pageSetupModel';
import { protectionGate } from './protectionGate';
import './LayoutMenu.css';

export const LineNumbersMenu: Component = () => {
    const cmd = createEditorCommands();
    const state = createEditorState();
    const menu = createMenu();
    const [dialogOpen, setDialogOpen] = createSignal(false);
    const gate = protectionGate(state, 'setLineNumbering', 'suppressLineNumbers');
    /* A header has a section, but no numbered lines. */
    const lines = protectionGate(state, 'suppressLineNumbers');

    const section = createMemo(() => (gate.closed() ? undefined : state.sectionGeometry()));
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
        <div class="nge-menu-button">
            <button
                class="nge-btn"
                type="button"
                title={gate.title(t('Line Numbers: number the lines in the margin'))}
                disabled={section() === undefined || gate.locked()}
                {...menu.trigger}
            >
                <LineNumbersIcon size={20} />
                <span class="nge-btn__word">{t('Line Numbers')}</span>
                <Chevron />
            </button>
            <Show when={menu.open() && section()}>
                <ul class="nge-menu" {...menu.list}>
                    <li role="none">
                        <button
                            role="menuitemradio"
                            aria-checked={current() === null}
                            class="nge-menu__item"
                            type="button"
                            onClick={() => void choose(undefined)}
                        >
                            <span>{t('None')}</span>
                        </button>
                    </li>
                    <For each={LINE_NUMBER_RESTARTS}>
                        {(r) => (
                            <li role="none">
                                <button
                                    role="menuitemradio"
                                    aria-checked={current() === r.id}
                                    class="nge-menu__item"
                                    type="button"
                                    onClick={() => void choose(r.id)}
                                >
                                    <span>{t(r.item)}</span>
                                </button>
                            </li>
                        )}
                    </For>
                    <li role="none">
                        <button
                            role="menuitemcheckbox"
                            aria-checked={state.lineNumbersSuppressed()}
                            class="nge-menu__item"
                            type="button"
                            title={lines.title(t('Leave this paragraph out of the numbers'))}
                            disabled={lines.closed()}
                            onClick={() => void suppress(!state.lineNumbersSuppressed())}
                        >
                            <span>{t('Suppress for Current Paragraph')}</span>
                        </button>
                    </li>
                    <li role="separator" class="nge-menu__separator" />
                    <li role="none">
                        <button
                            role="menuitem"
                            class="nge-menu__item"
                            type="button"
                            onClick={() => {
                                menu.close();
                                setDialogOpen(true);
                            }}
                        >
                            <span>{t('Line Numbering Options...')}</span>
                        </button>
                    </li>
                </ul>
            </Show>
            <LineNumbersDialog open={dialogOpen()} onClose={() => setDialogOpen(false)} />
        </div>
    );
};
