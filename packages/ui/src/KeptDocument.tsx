/**
 * KeptDocument - which document an offer of the recovery bar is about (issue
 * #1156): its first words and, among several, when it was last edited.
 *
 * The words are the document's, so they run in their own direction.
 */
import { Show, type Component } from 'solid-js';
import type { PreviousSessionInfo } from '@nge/core';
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
        <Show when={props.entry.firstWords !== undefined}>
            <Show
                when={props.entry.firstWords}
                fallback={
                    <span class="nge-kept-document__none">A document without text</span>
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
                    {`Last edit ${time()} \u00b7 ${props.entry.commandCount} edits`}
                </span>
            )}
        </Show>
    </span>
);
