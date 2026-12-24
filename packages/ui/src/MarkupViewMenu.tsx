/**
 * MarkupViewMenu — Word's Review > Display for Review (issues #47 / #67): how
 * the page shows tracked changes. A view, never a change of the document
 * (`Command::SetMarkupView`).
 */
import { For, Show, type Component } from 'solid-js';
import { createEditorCommands, createEditorState, type MarkupView } from '@nge/core';
import { createMenu } from './createMenu';
import { Chevron, Icon } from './icons';
import { t } from './language';

const VIEWS: readonly { id: MarkupView; name: string; shows: string }[] = [
    { id: 'ALL_MARKUP', name: 'All Markup', shows: 'Every change marked in the text' },
    {
        id: 'SIMPLE_MARKUP',
        name: 'Simple Markup',
        shows: 'The text with every change made, and a bar beside changed lines',
    },
    { id: 'NO_MARKUP', name: 'No Markup', shows: 'The text with every change made' },
    {
        id: 'ORIGINAL',
        name: 'Original',
        shows: 'The text before the changes. It cannot be edited in this view',
    },
];

export const MarkupViewMenu: Component = () => {
    const cmd = createEditorCommands();
    const state = createEditorState();
    const menu = createMenu();
    const name = () => {
        const view = VIEWS.find((v) => v.id === state.markupView());
        return view ? t(view.name) : '';
    };

    const choose = (view: MarkupView) => {
        menu.close();
        void cmd.setMarkupView(view);
    };

    return (
        <div class="nge-menu-button">
            <button
                class="nge-btn"
                type="button"
                aria-label={t('Markup view: {view}', { view: name() })}
                title={t('How the page shows tracked changes')}
                disabled={state.selection() === undefined}
                {...menu.trigger}
            >
                <Icon name="markup-view" />
                <span class="nge-btn__word">{name()}</span>
                <Chevron />
            </button>
            <Show when={menu.open()}>
                <ul class="nge-menu" {...menu.list}>
                    <For each={VIEWS}>
                        {(view) => (
                            <li role="none">
                                <button
                                    role="menuitemradio"
                                    aria-checked={state.markupView() === view.id}
                                    class="nge-menu__item"
                                    type="button"
                                    title={t(view.shows)}
                                    onClick={() => choose(view.id)}
                                >
                                    {t(view.name)}
                                </button>
                            </li>
                        )}
                    </For>
                </ul>
            </Show>
        </div>
    );
};
