/**
 * KeysDialog — the list of the keys (issue #1187), from the settings menu and on
 * F1, the key of help everywhere. What it says is `keyList.ts`.
 */
import { For, Show, type Component } from 'solid-js';
import { createEditorState, writesFromTheRight } from '@nge/core';
import { Dialog } from './Dialog';
import { keyGroups, keyLabels } from './keyList';
import { t } from './language';
import './KeysDialog.css';

export const KeysDialog: Component<{ open: boolean; onClose: () => void }> = (props) => {
    const state = createEditorState();
    const groups = () =>
        keyGroups(undefined, writesFromTheRight() || state.paragraphDirection() === 'Rtl');
    return (
        <Dialog open={props.open} title={t('Keyboard shortcuts')} size="lg" onClose={props.onClose}>
            {/* The first stop of the keys: the arrows scroll the list from there. */}
            <div class="nge-keys" tabindex="0" role="group" aria-label={t('Keyboard shortcuts')}>
                <For each={groups()}>
                    {(group) => (
                        <table class="nge-keys__group">
                            <caption class="nge-keys__title">
                                {t(group.title)}
                                <Show when={group.note}>
                                    {(note) => <span class="nge-keys__note">{t(note())}</span>}
                                </Show>
                            </caption>
                            <tbody>
                                <For each={group.rows}>
                                    {(row) => (
                                        <tr>
                                            <th scope="row">{t(row.label)}</th>
                                            <td>
                                                <For each={keyLabels(row.keys)}>
                                                    {(keys) => <kbd dir="ltr">{keys}</kbd>}
                                                </For>
                                            </td>
                                        </tr>
                                    )}
                                </For>
                            </tbody>
                        </table>
                    )}
                </For>
            </div>
        </Dialog>
    );
};
