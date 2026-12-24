/**
 * MarkupViewMenu — Word's Review > Display for Review (issues #47 / #67): how
 * the page shows tracked changes. A view, never a change of the document
 * (`Command::SetMarkupView`).
 */
import { For, Show, type Component } from 'solid-js';
import { createEditorCommands, createEditorState, type MarkupView } from '@nge/core';
import { createMenu } from './createMenu';
import './LayoutMenu.css';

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
    const current = () => VIEWS.find((v) => v.id === state.markupView());

    const choose = (view: MarkupView) => {
        menu.close();
        void cmd.setMarkupView(view);
    };

    return (
        <div class="nge-layout-menu">
            <button
                class="nge-btn nge-review__btn"
                type="button"
                aria-label={`Markup view: ${current()?.name ?? ''}`}
                title="How the page shows tracked changes"
                disabled={state.selection() === undefined}
                {...menu.trigger}
            >
                <span>{current()?.name}</span>
                <span aria-hidden="true">▾</span>
            </button>
            <Show when={menu.open()}>
                <ul class="nge-layout-menu__list nge-layout-menu__list--narrow" {...menu.list}>
                    <For each={VIEWS}>
                        {(view) => (
                            <li role="none">
                                <button
                                    role="menuitemradio"
                                    aria-checked={state.markupView() === view.id}
                                    class="nge-layout-menu__item"
                                    type="button"
                                    title={view.shows}
                                    onClick={() => choose(view.id)}
                                >
                                    <span>{view.name}</span>
                                </button>
                            </li>
                        )}
                    </For>
                </ul>
            </Show>
        </div>
    );
};
