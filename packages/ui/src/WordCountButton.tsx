/**
 * Review > Word Count (issue #863): the numbers of the document in one box, and
 * those of the selection beside them. They are the engine's
 * (`engine::text_count`, counted as Word for the web does): the status bar
 * shows the same words.
 */
import { Show, type Component } from 'solid-js';
import { createEditorCommands, createEditorState, documentPages } from '@nge/core';
import { createPopover } from './createPopover';
import { Icon } from './icons';
import { t } from './language';
import './WordCountButton.css';

const shown = (count: number | undefined): string => count?.toLocaleString('en-US') ?? '–';

export const WordCountButton: Component = () => {
    const cmd = createEditorCommands();
    const state = createEditorState();
    const popover = createPopover({
        escapeTo: 'trigger',
        onOpen: () => void cmd.requestStats(),
    });
    const pages = () => {
        const count = documentPages(state.pageCount());
        return count && `${shown(count.laid)}${count.complete ? '' : '+'}`;
    };
    return (
        <div class="nge-menu-button">
            <button
                class="nge-btn"
                type="button"
                title={t('Pages, words, characters and paragraphs of the document')}
                {...popover.trigger}
            >
                <Icon name="word-count" />
                <span class="nge-btn__word">{t('Word Count')}</span>
            </button>
            <Show when={popover.open()}>
                <div class="nge-popover" aria-label={t('Word count')} tabindex={-1} {...popover.box}>
                    <dl class="nge-word-count">
                        <dt>{t('Pages')}</dt>
                        <dd>{pages() ?? '–'}</dd>
                        <Show when={state.selectionWords()}>
                            {(words) => (
                                <>
                                    <dt>{t('Words in the selection')}</dt>
                                    <dd>{shown(words())}</dd>
                                </>
                            )}
                        </Show>
                        <dt>{t('Words')}</dt>
                        <dd>{shown(state.stats()?.word_count)}</dd>
                        <dt>{t('Characters (with spaces)')}</dt>
                        <dd>{shown(state.stats()?.character_count)}</dd>
                        <dt>{t('Paragraphs')}</dt>
                        <dd>{shown(state.stats()?.paragraph_count)}</dd>
                    </dl>
                    <p class="nge-word-count__note">
                        {t('Without headers, footers, text boxes and deleted text.')}
                    </p>
                </div>
            </Show>
        </div>
    );
};
