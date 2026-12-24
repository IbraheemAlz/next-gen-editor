/**
 * PrintMessage - what a print is doing (issue #849), for the live region
 * `FileMenu` keeps at the bottom of the window. A quick print says nothing;
 * a long document's export is announced, and the two ends a print can have
 * without a print dialog (a blocked tab, a browser that shows no PDF) say what
 * to do next. A failure is not here: it is an alert, in the File menu's
 * banner.
 */
import { Match, Switch, type Component } from 'solid-js';
import { t } from './language';
import type { PrintState } from './printFlow';

export interface PrintMessageProps {
    state: PrintState;
    /** The text while a slow export runs. */
    preparing: string;
    /** Open the PDF the browser blocked (the click it asked for). */
    onOpen: () => void;
    onDismiss: () => void;
}

export const PrintMessage: Component<PrintMessageProps> = (props) => {
    const slow = () => props.state.phase === 'preparing' && props.state.slow;
    const dismiss = () => (
        <button class="nge-btn" type="button" onClick={props.onDismiss}>
            {t('Dismiss')}
        </button>
    );
    return (
        <Switch>
            <Match when={slow()}>
                <div class="nge-fm__note">
                    <span class="nge-fm__spinner" aria-hidden="true" />
                    <span>{props.preparing}</span>
                </div>
            </Match>
            <Match when={props.state.phase === 'blocked'}>
                <div class="nge-fm__note">
                    <span>{t('The browser blocked the tab with the pages to print.')}</span>
                    <button
                        class="nge-btn nge-btn--primary"
                        type="button"
                        onClick={props.onOpen}
                    >
                        {t('Open it')}
                    </button>
                    {dismiss()}
                </div>
            </Match>
            <Match when={props.state.phase === 'downloaded'}>
                <div class="nge-fm__note">
                    <span>
                        {t(
                            'This browser cannot show a PDF, so the document was downloaded as one. Open that file to print it.',
                        )}
                    </span>
                    {dismiss()}
                </div>
            </Match>
        </Switch>
    );
};
