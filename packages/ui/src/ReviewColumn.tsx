/**
 * ReviewColumn — the column beside the page that holds the recorded changes
 * and the comments (issue #863). It is there while there is something in it or
 * the user asks for it (`reviewPane.ts`); its lists stay mounted, so opening
 * it costs nothing and moves neither the caret nor the focus.
 */
import type { ParentComponent } from 'solid-js';
import { useEngine } from '@nge/core';
import { focusEditorInput } from './focus';
import { Icon } from './icons';
import { t } from './language';
import { reviewPaneFor } from './reviewPane';

export const ReviewColumn: ParentComponent = (props) => {
    const pane = reviewPaneFor(useEngine());
    return (
        <aside class="nge-shell__rails" aria-label={t('Review')} hidden={!pane.open()}>
            <div class="nge-shell__rails-head">
                <h2>{t('Review')}</h2>
                <button
                    class="nge-btn nge-btn--icon"
                    type="button"
                    aria-label={t('Close the review column')}
                    title={t('Close the review column')}
                    onClick={() => {
                        pane.toggle();
                        focusEditorInput();
                    }}
                >
                    <Icon name="close" />
                </button>
            </div>
            {props.children}
        </aside>
    );
};
