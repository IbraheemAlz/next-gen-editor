/**
 * TrackChangesSidebar — review panel listing every tracked change of the
 * document, the body's first, then (issue #368) those in headers, footers,
 * notes and text boxes, each with a badge naming its story. Accept / Reject
 * act on any row whatever is being edited; the row itself goes to its change.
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
import { createEffect, For, Show, onCleanup, type Component } from 'solid-js';
import {
    createEditorCommands,
    createEditorState,
    useDebugSurfaces,
    useEngine,
    type RevisionSnapshot,
} from '@nge/core';
import { createDocumentRows, createRowsInFlight } from './documentRows';
import { Icon } from './icons';
import { protectionGate } from './protectionGate';
import { reviewPaneFor } from './reviewPane';
import { kindLabel, locationLabel, storyLabel } from './revisionLocation';
import './TrackChangesSidebar.css';

export interface TrackChangesSidebarProps {
    /** Optional title override. */
    title?: string;
}

function fmtDate(iso: string): string {
    if (!iso) return '–';
    const d = new Date(iso);
    if (Number.isNaN(d.getTime())) return iso;
    return d.toLocaleString(undefined, {
        dateStyle: 'medium',
        timeStyle: 'short',
    });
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
    const revisionGate = protectionGate(state, 'acceptRevision', 'rejectRevision');
    const { rows, error, refresh } = createDocumentRows(engine, 'revisionsSnapshot');
    const deciding = createRowsInFlight<RevisionSnapshot>();
    const pane = reviewPaneFor(engine);
    createEffect(() => pane.report('changes', rows()?.length ?? 0));

    /* Issue #304 — address the row by its stable `revision_id`, not by
       its range: two wrappers over the same bytes (`<w:moveTo><w:del>`)
       are two rows with one range, and only the id reaches the outer
       one. Accepting / rejecting either half of a tracked move resolves
       the whole move (the engine pairs them by `move_name`). An engine
       that pre-dates the id falls back to the range. */
    const decide = (rev: RevisionSnapshot, how: 'acceptRevision' | 'rejectRevision') =>
        deciding.run(rev, async () => {
            await cmd[how](rev.block, rev.start, rev.end, rev.revision_id);
            await refresh();
        });
    const locked = (rev: RevisionSnapshot) => revisionGate.locked() || deciding.has(rev);

    const goTo = (rev: RevisionSnapshot) => {
        if (rev.revision_id === undefined) return;
        void cmd.goToChange({ type: 'CHANGE', id: rev.revision_id });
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
        <aside class="nge-tc" aria-label="Track changes">
            <header class="nge-tc__head">
                <h3 class="nge-tc__title">{props.title ?? 'Track Changes'}</h3>
                <span class="nge-tc__count">{rows()?.length}</span>
                <button
                    class="nge-btn nge-btn--icon nge-tc__refresh"
                    type="button"
                    aria-label="Refresh"
                    title="Refresh"
                    onClick={() => void refresh()}
                >
                    <Icon name="refresh" size={16} />
                </button>
            </header>
            <Show when={error()}>
                <div class="nge-tc__error" role="alert">{error()}</div>
            </Show>
            <Show when={rows()?.length === 0}>
                <div class="nge-tc__empty">No tracked changes in this document.</div>
            </Show>
            <Show when={rows()?.length}>
                <ul class="nge-tc__list">
                    <For each={rows()}>
                        {(rev) => (
                            <li
                                class={`nge-tc__row nge-tc__row--${rev.kind}`}
                                data-block={rev.block}
                                data-revision-id={rev.revision_id}
                                data-depth={rev.depth ?? 0}
                                data-story={rev.story?.area}
                            >
                                <button
                                    class="nge-tc__goto"
                                    type="button"
                                    title="Go to this change"
                                    onClick={() => goTo(rev)}
                                >
                                    <span class="nge-tc__row-head">
                                        <span class={`nge-tc__kind nge-tc__kind--${rev.kind}`}>
                                            {kindLabel(rev)}
                                        </span>
                                        <span class="nge-tc__author">
                                            {rev.author || 'Anonymous'}
                                        </span>
                                    </span>
                                    <span class="nge-tc__meta">
                                        <span>{fmtDate(rev.date)}</span>
                                        <Show when={storyLabel(rev)}>
                                            {(label) => (
                                                <span class="nge-tc__story">{label()}</span>
                                            )}
                                        </Show>
                                        <Show when={debugSurfaces}>
                                            <span class="nge-tc__loc">{locationLabel(rev)}</span>
                                        </Show>
                                    </span>
                                </button>
                                <div class="nge-tc__actions">
                                    <button
                                        class="nge-btn nge-tc__action nge-tc__action--accept"
                                        type="button"
                                        aria-label="Accept revision"
                                        disabled={locked(rev)}
                                        title={revisionGate.title('Accept revision')}
                                        onClick={() => void decide(rev, 'acceptRevision')}
                                    >
                                        <Icon name="accept" size={16} />
                                        Accept
                                    </button>
                                    <button
                                        class="nge-btn nge-tc__action nge-tc__action--reject"
                                        type="button"
                                        aria-label="Reject revision"
                                        disabled={locked(rev)}
                                        title={revisionGate.title('Reject revision')}
                                        onClick={() => void decide(rev, 'rejectRevision')}
                                    >
                                        <Icon name="reject" size={16} />
                                        Reject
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
