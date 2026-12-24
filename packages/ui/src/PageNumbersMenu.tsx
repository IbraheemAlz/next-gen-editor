/**
 * PageNumbersMenu — Word's Insert > Page Numbers (issue #1050): the number of
 * the page at one of six places of the header or footer, with the page count
 * when "Include page count" is ticked (`Command::InsertPageNumbers`), the
 * settings of the section's numbering, and "Remove page numbers"
 * (`Command::RemovePageNumbers`). One undo step each.
 *
 * With Track Changes on, the settings are recorded with the section (issue
 * #967); a number's line cannot be recorded yet, so its choices are closed
 * with the reason (`untrackedReason`).
 */
import { createSignal, For, Show, type Component } from 'solid-js';
import { createEditorCommands, createEditorState, type PageNumberPlace } from '@nge/core';
import { createMenu } from './createMenu';
import { focusEditorInput } from './focus';
import { Chevron, Icon, Tick } from './icons';
import { t } from './language';
import { PageNumberIcon } from './layoutIcons';
import { PageNumberingDialog } from './PageNumberingDialog';
import { NUMBERED_AREAS, NUMBER_PLACES, type NumberedArea } from './pageNumbersModel';
import { protectionGate } from './protectionGate';
import { untrackedReason } from './reviewGate';
import './LayoutMenu.css';

export const PageNumbersMenu: Component = () => {
    const cmd = createEditorCommands();
    const state = createEditorState();
    const menu = createMenu();
    const gate = protectionGate(
        state,
        'insertPageNumbers',
        'removePageNumbers',
        'setPageNumbering',
    );
    const [withCount, setWithCount] = createSignal(false);
    const [dialogOpen, setDialogOpen] = createSignal(false);
    const numbered = () => state.pageMarks()?.page_numbers === true;
    const untracked = () => untrackedReason(state);

    const run = async (command: () => Promise<unknown>) => {
        menu.close();
        await command();
        setWithCount(false);
        focusEditorInput();
    };
    const insert = (area: NumberedArea, place: PageNumberPlace) =>
        run(() => cmd.insertPageNumbers(area, place, withCount()));

    return (
        <div class="nge-menu-button">
            <button
                class="nge-btn"
                type="button"
                title={gate.title(t('Page Numbers: number the pages in the header or footer'))}
                disabled={state.selection() === undefined || gate.locked()}
                {...menu.trigger}
            >
                <Icon name="page-number" />
                <span class="nge-btn__word">{t('Page Numbers')}</span>
                <Chevron />
            </button>
            <Show when={menu.open()}>
                <ul class="nge-menu" {...menu.list}>
                    <For each={NUMBERED_AREAS}>
                        {(area) => (
                            <li role="none">
                                <div class="nge-menu__heading" aria-hidden="true">
                                    {t(area)}
                                </div>
                                {/* The places are the page's, in every host. */}
                                <div
                                    class="nge-layout-menu__row"
                                    role="group"
                                    aria-label={t(area)}
                                    dir="ltr"
                                >
                                    <For each={NUMBER_PLACES}>
                                        {(place) => {
                                            const name = () =>
                                                [t(area), t(place.toLowerCase())].join(t(', '));
                                            return (
                                                <button
                                                    role="menuitem"
                                                    class="nge-layout-menu__tile"
                                                    type="button"
                                                    aria-label={name()}
                                                    disabled={untracked() !== undefined}
                                                    title={untracked() ?? name()}
                                                    onClick={() => void insert(area, place)}
                                                >
                                                    <PageNumberIcon area={area} place={place} />
                                                </button>
                                            );
                                        }}
                                    </For>
                                </div>
                            </li>
                        )}
                    </For>
                    <li role="none">
                        <button
                            role="menuitemcheckbox"
                            aria-checked={withCount()}
                            class="nge-menu__item"
                            type="button"
                            disabled={untracked() !== undefined}
                            title={untracked()}
                            onClick={() => setWithCount(!withCount())}
                        >
                            <Tick on={withCount()} />
                            <span>{t('Include Page Count')}</span>
                            <span class="nge-menu__aside">{t('1 of 9')}</span>
                        </button>
                    </li>
                    <li role="separator" class="nge-menu__separator" />
                    <li role="none">
                        <button
                            role="menuitem"
                            class="nge-menu__item"
                            type="button"
                            onClick={() => {
                                menu.close({ restoreFocus: false });
                                setDialogOpen(true);
                            }}
                        >
                            <Tick on={false} />
                            <span>{t('Page Number Settings...')}</span>
                        </button>
                    </li>
                    <li role="none">
                        <button
                            role="menuitem"
                            class="nge-menu__item"
                            type="button"
                            disabled={!numbered() || untracked() !== undefined}
                            title={
                                !numbered()
                                    ? t('The document has no page numbers')
                                    : (untracked() ??
                                      t('Take the page numbers out of every header and footer'))
                            }
                            onClick={() => void run(() => cmd.removePageNumbers())}
                        >
                            <Tick on={false} />
                            <span>{t('Remove Page Numbers')}</span>
                        </button>
                    </li>
                </ul>
            </Show>
            <PageNumberingDialog open={dialogOpen()} onClose={() => setDialogOpen(false)} />
        </div>
    );
};
