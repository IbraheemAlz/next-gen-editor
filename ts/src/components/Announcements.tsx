/* Phase 4 §10 / Sprint 10 — ARIA live regions.
 *
 * Two visually-hidden live regions side by side: a polite one for
 * routine engine narration (alignment changed, page break inserted, …)
 * and an assertive one for errors / blocked actions. The engine emits
 * `Event::Announcement { priority, message }` per dispatch; the UI
 * routes by priority and never computes ARIA semantics from event
 * payloads (per the Sprint 10 accessibility constraint).
 *
 * Issue #1322 — a third one says what the caret meets, with screen reader
 * support on: the newest message only, each piece in its language. */
import { t } from '@nge/core';
import { For } from 'solid-js';
import type { EngineStore } from '../state/engine-store';

export function Announcements(props: { store: EngineStore }) {
    return (
        <>
            <div role="status" aria-live="polite" class="visually-hidden">
                {props.store.announcement()}
            </div>
            <div role="alert" aria-live="assertive" class="visually-hidden">
                {props.store.assertiveAnnouncement()}
            </div>
            <div
                aria-live="assertive"
                aria-atomic="true"
                class="visually-hidden"
                data-nge-caret-reading
            >
                <For each={props.store.spoken()}>
                    {(part, i) => (
                        <>
                            {i() === 0 ? '' : t(', ')}
                            <For each={part}>
                                {(run) => <span lang={run.lang}>{run.text}</span>}
                            </For>
                        </>
                    )}
                </For>
            </div>
        </>
    );
}
