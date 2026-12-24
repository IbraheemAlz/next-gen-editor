/**
 * LanguageList — which language the text at the caret is in, and the one to
 * give the selected text or what is typed next (issue #1154). What Word and
 * the hyphenation go by; there is no spell checker here.
 *
 * The engine says the language (`attrsAtCaret().language`: of the run, its
 * style, the document). It is blank where the selection is in several.
 */
import { createEffect, For, Show, type Component } from 'solid-js';
import { createEditorCommands, createEditorState } from '@nge/core';
import { choiceList } from './choiceList';
import { Icon } from './icons';
import { interfaceLanguage, t } from './language';
import { languagesFor } from './languages';
import { protectionGate } from './protectionGate';

export const LanguageList: Component = () => {
    const cmd = createEditorCommands();
    const state = createEditorState();
    /* Issue #449 - the language is character formatting (APPLY_FORMATTING),
       refused by read-only / comments-only / forms protection. */
    const gate = protectionGate(state, 'applyAttrs');
    let list!: HTMLSelectElement;

    const language = (): string =>
        state.attrsMixed()?.language ? '' : (state.attrsAtCaret()?.language ?? '');
    const show = () => (list.value = language());
    /* After the options are in: of a new language, and in another interface. */
    createEffect(() => {
        void interfaceLanguage();
        show();
    });

    const choose = async (value: string): Promise<void> => {
        if (value && state.selection() && !gate.locked()) await cmd.applyAttrs({ language: value });
        /* Of text in another script: the list says what the text is in. */
        show();
    };

    return (
        <label class="nge-statusbar__field">
            <Icon name="language" size={16} />
            <select
                ref={list}
                class="nge-select nge-statusbar__select"
                aria-label={t('Language')}
                disabled={gate.locked()}
                title={gate.title(t('Language of the selected text'))}
                {...choiceList((value) => void choose(value))}
            >
                <Show when={language() === ''}>
                    <option value="" />
                </Show>
                <For each={languagesFor(language(), interfaceLanguage())}>
                    {(l) => <option value={l.value}>{t(l.label)}</option>}
                </For>
            </select>
        </label>
    );
};
