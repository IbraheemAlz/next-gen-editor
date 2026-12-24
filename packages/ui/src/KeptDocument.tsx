/**
 * KeptDocument - which document an offer of the recovery bar is about (issue
 * #1156): its name, if it has one (issue #1258), its first words and, among
 * several, when it was last edited; and that its last words may be missing
 * (issue #1370).
 *
 * Name and words are the document's, so they run in their own direction.
 */
import { Show, type Component } from 'solid-js';
import type { PreviousSessionInfo } from '@nge/core';
import { t } from './language';
import './KeptDocument.css';

export interface KeptDocumentProps {
    /** The buttons beside it take their description from here. */
    id: string;
    entry: PreviousSessionInfo;
    /** The time of the last edit; none where the bar has said it already. */
    lastEdit: string | undefined;
}

export const KeptDocument: Component<KeptDocumentProps> = (props) => (
    <span class="nge-kept-document" id={props.id}>
        <Show when={props.entry.documentName}>
            {(name) => (
                <bdi class="nge-kept-document__name" dir="auto">
                    {name()}
                </bdi>
            )}
        </Show>
        <Show when={props.entry.firstWords !== undefined}>
            <Show
                when={props.entry.firstWords}
                fallback={
                    <span class="nge-kept-document__none">{t('A document without text')}</span>
                }
            >
                {(words) => (
                    <bdi class="nge-kept-document__words" dir="auto">
                        {words()}
                    </bdi>
                )}
            </Show>
        </Show>
        <Show when={props.lastEdit}>
            {(time) => (
                <span class="nge-kept-document__edits">
                    {t('Last edit {time} · {n} edits', {
                        time: time(),
                        n: props.entry.commandCount,
                    })}
                </span>
            )}
        </Show>
        <Show when={props.entry.lastWordsMissing}>
            <span class="nge-kept-document__missing">
                {t('The last words you typed may be missing.')}
            </span>
        </Show>
    </span>
);
