/**
 * TrackChangesSidebar — review panel listing every tracked change of the
 * document, the body's first, then (issue #368) those in headers, footers,
 * notes and text boxes, each with a badge naming its story. Accept / Reject
 * act on any row whatever is being edited; the row itself goes to its change.
 *
 * Consumes `engine.revisionsSnapshot()` (an optional capability on
 * EngineHandle). Re-fetches on a new document, RECOVERED, FORMATTING_CHANGED,
 * on every new tracked insertion (TEXT_INSERTED — issue #38), on a tracked
 * deletion (SELECTION_CHANGED while `is_tracking_changes` is on), and after
 * its own Accept/Reject actions.
 *
 * Validates the entire ins/del/rPrChange parser path — before this,
 * the only coverage was the `.docx` round-trip byte-diff harness.
 */
import {
    createEffect,
    createSignal,
    For,
    Show,
    onCleanup,
    type Component,
} from 'solid-js';
import {
    createEditorCommands,
    createEditorState,
    useEngine,
    type RevisionSnapshot,
} from '@nge/core';
import { protectionGate } from './protectionGate';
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
    const cmd = createEditorCommands();
    /* Issue #449 - accepting / rejecting a revision is refused by every
       protection mode (the "Accept all" / "Reject all" buttons of
       ReviewControls lock for the same reason). */
    const state = createEditorState();
    const revisionGate = protectionGate(state, 'acceptRevision', 'rejectRevision');
    const [revisions, setRevisions] = createSignal<RevisionSnapshot[]>([]);
    const [error, setError] = createSignal<string | null>(null);

    /* Issue #304 — address the row by its stable `revision_id`, not by
       its range: two wrappers over the same bytes (`<w:moveTo><w:del>`)
       are two rows with one range, and only the id reaches the outer
       one. Accepting / rejecting either half of a tracked move resolves
       the whole move (the engine pairs them by `move_name`). An engine
       that pre-dates the id falls back to the range. */
    const accept = async (rev: RevisionSnapshot) => {
        await cmd.acceptRevision(rev.block, rev.start, rev.end, rev.revision_id);
        await refresh();
    };
    const reject = async (rev: RevisionSnapshot) => {
        await cmd.rejectRevision(rev.block, rev.start, rev.end, rev.revision_id);
        await refresh();
    };

    const goTo = (rev: RevisionSnapshot) => {
        if (rev.revision_id === undefined) return;
        void cmd.goToChange({ type: 'CHANGE', id: rev.revision_id });
    };

    const refresh = async () => {
        if (!engine.revisionsSnapshot) {
            setError('Engine does not expose revisionsSnapshot');
            return;
        }
        try {
            const rows = await engine.revisionsSnapshot();
            setRevisions(rows);
            setError(null);
        } catch (e) {
            setError(String(e));
        }
    };

    /* Initial load + refresh on document mutations. */
    void refresh();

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
            if (
                evt.type === 'DOCUMENT_LOADED' ||
                evt.type === 'DOCUMENT_CLOSED' ||
                evt.type === 'RECOVERED' ||
                evt.type === 'FORMATTING_CHANGED'
            ) {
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
                <span class="nge-tc__count">{revisions().length}</span>
                <button
                    class="nge-btn nge-btn--icon nge-tc__refresh"
                    type="button"
                    aria-label="Refresh"
                    title="Refresh"
                    onClick={() => void refresh()}
                >
                    ⟳
                </button>
            </header>
            <Show when={error()}>
                <div class="nge-tc__error" role="alert">{error()}</div>
            </Show>
            <Show
                when={revisions().length > 0}
                fallback={
                    <div class="nge-tc__empty">No tracked changes in this document.</div>
                }
            >
                <ul class="nge-tc__list">
                    <For each={revisions()}>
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
                                        <span class="nge-tc__loc">{locationLabel(rev)}</span>
                                    </span>
                                </button>
                                <div class="nge-tc__actions">
                                    <button
                                        class="nge-btn nge-tc__action nge-tc__action--accept"
                                        type="button"
                                        aria-label="Accept revision"
                                        disabled={revisionGate.locked()}
                                        title={revisionGate.title('Accept revision')}
                                        onClick={() => void accept(rev)}
                                    >
                                        ✓ Accept
                                    </button>
                                    <button
                                        class="nge-btn nge-tc__action nge-tc__action--reject"
                                        type="button"
                                        aria-label="Reject revision"
                                        disabled={revisionGate.locked()}
                                        title={revisionGate.title('Reject revision')}
                                        onClick={() => void reject(rev)}
                                    >
                                        ✗ Reject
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
