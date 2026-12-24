/**
 * ReviewColumn — the column beside the page that holds the recorded changes
 * and the comments (issue #863). It is there while there is something in it or
 * the user asks for it (`reviewPane.ts`). Its lists stay mounted, so opening
 * it moves neither the caret nor the focus; `ListsShown` tells them whether
 * anybody sees them.
 *
 * With the keyboard: Ctrl+F6 comes in, to the card of the comment at the caret,
 * else to the first one. Up and Down go from card to card through both lists,
 * Home and End to the first and the last; Escape goes back to the text. A card
 * is what carries `data-nge-card`: it takes the focus itself where it has a
 * `tabindex`, else its first button does. A box one writes in keeps its keys.
 */
import type { ParentComponent } from 'solid-js';
import { useEngine } from '@nge/core';
import { cardAt } from './cardFocus';
import { focusEditorInput } from './focus';
import { Icon } from './icons';
import { addLandmark } from './landmarks';
import { t } from './language';
import { EngineUp, ListsShown, reviewPaneFor } from './reviewPane';

export interface ReviewColumnProps {
    /** `false` while the engine starts again (`EngineUp`). */
    engineUp?: boolean;
}

export const ReviewColumn: ParentComponent<ReviewColumnProps> = (props) => {
    const pane = reviewPaneFor(useEngine());
    let root!: HTMLElement;
    let close!: HTMLButtonElement;
    const cards = () => [...root.querySelectorAll<HTMLElement>('[data-nge-card]')];
    const stand = (card: HTMLElement | undefined): boolean => {
        const stop = card?.matches('[tabindex]') ? card : card?.querySelector('button');
        stop?.focus();
        return stop != null;
    };
    addLandmark({
        root: () => root,
        enter: () => {
            if (!pane.open()) return false;
            const active = root.querySelector<HTMLElement>('.nge-cm__card--active');
            if (!stand(active ?? cards()[0])) close.focus();
            return true;
        },
    });
    const onKeyDown = (e: KeyboardEvent) => {
        if (e.defaultPrevented || e.isComposing) return;
        if (e.ctrlKey || e.altKey || e.metaKey || e.shiftKey) return;
        if (e.key === 'Escape') {
            e.preventDefault();
            focusEditorInput();
            return;
        }
        if (e.target instanceof HTMLTextAreaElement) return;
        const all = cards();
        const at = all.findIndex((card) => card.contains(document.activeElement));
        const to = cardAt(e.key, at, all.length);
        if (to === undefined) return;
        e.preventDefault();
        stand(all[to]);
    };
    return (
        <aside
            ref={root}
            class="nge-shell__rails"
            aria-label={t('Review')}
            hidden={!pane.open()}
            onKeyDown={onKeyDown}
        >
            <div class="nge-shell__rails-head">
                <h2>{t('Review')}</h2>
                <button
                    ref={close}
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
            <EngineUp.Provider value={() => props.engineUp ?? true}>
                <ListsShown.Provider value={pane.open}>{props.children}</ListsShown.Provider>
            </EngineUp.Provider>
        </aside>
    );
};
