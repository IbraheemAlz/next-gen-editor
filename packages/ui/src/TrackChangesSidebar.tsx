/**
 * TrackChangesSidebar — review panel listing every tracked change of the
 * document, the body's first, then (issue #368) those in headers, footers,
 * notes and text boxes, each with a badge naming its story. A card is one
 * change with its words (`changeCards.ts`), however many records it is made
 * of. Accept / Reject act on any card whatever is being edited, on the whole
 * change in one undo step; the card itself goes to its change.
 *
 * Consumes `engine.revisionsSnapshot()` (an optional capability on
 * EngineHandle) through `documentRows.ts`: another document empties the list
 * at once. Re-fetches on FORMATTING_CHANGED, on every edit
 * (`SELECTION_CHANGED.document_revision` — issues #38 / #774), and after its
 * own Accept/Reject actions.
 *
 * Validates the entire ins/del/rPrChange parser path — before this,
 * the only coverage was the `.docx` round-trip byte-diff harness.
 */
import { createEffect, createMemo, For, Show, onCleanup, type Component } from 'solid-js';
import {
    createEditorCommands,
    createEditorState,
    useDebugSurfaces,
    useEngine,
} from '@nge/core';
import { cardTone, changeCards, type ChangeCard } from './changeCards';
import { createDocumentRows, createRowsInFlight } from './documentRows';
import { Icon } from './icons';
import { t, tParts } from './language';
import { protectionGate } from './protectionGate';
import { reviewDate } from './reviewDate';
import { reviewPaneFor } from './reviewPane';
import { locationLabel, storyLabel } from './revisionLocation';
import './TrackChangesSidebar.css';

export interface TrackChangesSidebarProps {
    /** Optional title override. */
    title?: string;
}

export const TrackChangesSidebar: Component<TrackChangesSidebarProps> = (props) => {
    const engine = useEngine();
    /* Blocks and bytes: nothing a writer reads. */
    const debugSurfaces = useDebugSurfaces();
    const cmd = createEditorCommands();
    /* Issue #449 - accepting / rejecting a revision is refused by every
       protection mode (the "Accept all" / "Reject all" buttons of
       ReviewControls lock for the same reason). */
    const state = createEditorState();
    const revisionGate = protectionGate(state, 'resolveSelectedChanges');
    const { rows, error, refresh } = createDocumentRows(engine, 'revisionsSnapshot');
    const cards = createMemo(() => {
        const known = rows();
        return known && changeCards(known);
    });
    const deciding = createRowsInFlight<ChangeCard>();
    const pane = reviewPaneFor(engine);
    createEffect(() => pane.report('changes', cards()?.length ?? 0));

    /* Issue #304 — a record is addressed by its stable `revision_id`, never by
       its range: two wrappers over the same bytes (`<w:moveTo><w:del>`) are
       two records with one range. Either half of a tracked move resolves the
       whole move (the engine pairs them by `move_name`). */
    const decide = (card: ChangeCard, accept: boolean) =>
        deciding.run(card, async () => {
            const ids = card.records.flatMap((r) => r.revision_id ?? []);
            await cmd.resolveSelectedChanges(accept, ids);
            await refresh();
        });
    const locked = (card: ChangeCard) => revisionGate.locked() || deciding.has(card);

    const goTo = ({ first }: ChangeCard) => {
        if (first.revision_id === undefined) return;
        void cmd.goToChange({ type: 'CHANGE', id: first.revision_id });
    };

    /* Issue #38 — refetch when an edit landed, never on a plain caret move
       / click. Issue #774 — keyed on `SELECTION_CHANGED.document_revision`
       (#260: bumped once per command that changed the document, undo /
       redo included), not `undo_depth`: a typing burst amends ONE undo
       step, so the depth no longer moves per keystroke (nor once the
       bounded stack is full), while every tracked keystroke still grows
       its revision. Plain closure variable, not a signal — no reactive
       tracking needed for a value only read inside the subscribe
       callback. */
    let lastRevision: number | undefined | null = null;

    createEffect(() => {
        const unsub = engine.subscribe((evt) => {
            if (evt.type === 'FORMATTING_CHANGED') {
                void refresh();
            } else if (evt.type === 'SELECTION_CHANGED') {
                if (lastRevision !== null && evt.document_revision !== lastRevision) {
                    void refresh();
                }
                lastRevision = evt.document_revision;
            }
        });
        onCleanup(unsub);
    });

    return (
        <aside class="nge-tc" aria-label={t('Track changes')}>
            <header class="nge-tc__head">
                <h3 class="nge-tc__title">{props.title ?? t('Track Changes')}</h3>
                <span class="nge-tc__count">{cards()?.length}</span>
                <button
                    class="nge-btn nge-btn--icon nge-tc__refresh"
                    type="button"
                    aria-label={t('Refresh')}
                    title={t('Refresh')}
                    onClick={() => void refresh()}
                >
                    <Icon name="refresh" size={16} />
                </button>
            </header>
            <Show when={error()}>
                <div class="nge-tc__error" role="alert">{error()}</div>
            </Show>
            <Show when={cards()?.length === 0}>
                <div class="nge-tc__empty">{t('No tracked changes in this document.')}</div>
            </Show>
            <Show when={cards()?.length}>
                <ul class="nge-tc__list">
                    <For each={cards()}>
                        {(card) => (
                            <li
                                class={`nge-tc__row nge-tc__row--${cardTone(card)}`}
                                data-block={card.first.block}
                                data-revision-id={card.first.revision_id}
                                data-depth={card.first.depth ?? 0}
                                data-story={card.first.story?.area}
                            >
                                <button
                                    class="nge-tc__goto"
                                    type="button"
                                    title={t('Go to this change')}
                                    onClick={() => goTo(card)}
                                >
                                    <span class="nge-tc__row-head">
                                        <span class={`nge-tc__kind nge-tc__kind--${cardTone(card)}`}>
                                            {card.label}
                                        </span>
                                        <span class="nge-tc__author">
                                            {card.first.author || t('Anonymous')}
                                        </span>
                                    </span>
                                    <Show when={card.words || card.by}>
                                        <CardWords card={card} />
                                    </Show>
                                    <span class="nge-tc__meta">
                                        <span>
                                            {reviewDate(card.first.date, {
                                                dateStyle: 'medium',
                                                timeStyle: 'short',
                                            })}
                                        </span>
                                        <Show when={storyLabel(card.first)}>
                                            {(label) => (
                                                <span class="nge-tc__story">{label()}</span>
                                            )}
                                        </Show>
                                        <Show when={debugSurfaces}>
                                            <span class="nge-tc__loc">{locationLabel(card.first)}</span>
                                        </Show>
                                    </span>
                                </button>
                                <div class="nge-tc__actions">
                                    <button
                                        class="nge-btn nge-tc__action nge-tc__action--accept"
                                        type="button"
                                        aria-label={t('Accept revision')}
                                        disabled={locked(card)}
                                        title={revisionGate.title(t('Accept revision'))}
                                        onClick={() => void decide(card, true)}
                                    >
                                        <Icon name="accept" size={16} />
                                        {t('Accept')}
                                    </button>
                                    <button
                                        class="nge-btn nge-tc__action nge-tc__action--reject"
                                        type="button"
                                        aria-label={t('Reject revision')}
                                        disabled={locked(card)}
                                        title={revisionGate.title(t('Reject revision'))}
                                        onClick={() => void decide(card, false)}
                                    >
                                        <Icon name="reject" size={16} />
                                        {t('Reject')}
                                    </button>
                                </div>
                            </li>
                        )}
                    </For>
                </ul>
            </Show>
        </aside>
    );
};

/** What a card is about. Text of the document stands in its own direction,
 *  whatever the text beside it is. */
const CardWords: Component<{ card: ChangeCard }> = (props) => (
    <Show
        when={props.card.by !== undefined}
        fallback={
            <span class="nge-tc__words" dir={props.card.quoted ? 'auto' : undefined}>
                {props.card.words}
            </span>
        }
    >
        <span class="nge-tc__words">
            {tParts('{was} with {now}', {
                was: <bdi class="nge-tc__was">{props.card.words}</bdi>,
                now: <bdi>{props.card.by}</bdi>,
            })}
        </span>
    </Show>
);
