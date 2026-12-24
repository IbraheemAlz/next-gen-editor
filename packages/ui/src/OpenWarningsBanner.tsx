/**
 * OpenWarningsBanner — issue #406: the visible half of a DEGRADED open.
 *
 * The `.docx` reader reports every non-fatal diagnostic of an open (a page
 * margin clamped into range, a measure it had to ignore, a part read
 * through namespace normalisation — which is then rewritten on save — a
 * field closed early, a relationship that escaped the package). Before
 * #406 the engine dropped that report, so such a file looked exactly like
 * a clean open. This dismissible info banner says "Opened with N issues"
 * and lists them under "Details" (`createEditorState().openWarnings()`,
 * worded by `@nge/core`'s `describeReadWarning()`).
 *
 * Issue #567 — a document imported from a legacy Word 97-2003 `.doc` says
 * so in the summary (`openWarningSummary`) and lists each class of content
 * the importer does not model yet (`LegacyContentNotImported`).
 *
 * Issues #1193 / #1197 — what the file IS stands above that, each with what it
 * means for the work on it (`openFacts`): it is digitally signed, until a save
 * takes the signature out; it has macros, which never run here.
 *
 * A clean open shows nothing. Dismissing hides the banner for THIS open's
 * report; the next open with warnings shows it again. `role="status"`:
 * informational, not an alert — the document is open and editable.
 */
import { createMemo, createSignal, For, Show, type Component } from 'solid-js';
import {
    createEditorState,
    describeReadWarning,
    openFacts,
    openIssues,
    openWarningCount,
    openWarningSummary,
    type ReadWarning,
} from '@nge/core';
import { t, tn } from './language';
import './OpenWarningsBanner.css';

export const OpenWarningsBanner: Component = () => {
    const state = createEditorState();
    /* The report the user dismissed (by identity: every open replaces the
       array, so a newer report shows again). */
    const [dismissed, setDismissed] = createSignal<ReadWarning[] | undefined>(undefined);
    const warnings = createMemo(() => state.openWarnings());
    const count = createMemo(() => openWarningCount(warnings()));
    const unsigned = () => state.lastSaveNotes().some((n) => n.type === 'SIGNATURE_REMOVED');
    const facts = createMemo(() =>
        openFacts(warnings()).filter((f) => f.kind !== 'DigitallySigned' || !unsigned()),
    );
    const visible = createMemo(
        () => (count() > 0 || facts().length > 0) && dismissed() !== warnings(),
    );

    return (
        <Show when={visible()}>
            <div
                class="nge-open-warnings"
                role="status"
                data-count={count()}
                data-kinds={[...new Set(warnings().map((w) => w.kind))].join(' ')}
            >
                <span class="nge-open-warnings__icon" aria-hidden="true">
                    i
                </span>
                <div class="nge-open-warnings__body">
                    <For each={facts()}>
                        {(fact) => (
                            <div class="nge-open-warnings__fact" data-kind={fact.kind}>
                                <strong class="nge-open-warnings__title">{fact.title}</strong>
                                <p class="nge-open-warnings__summary">{fact.detail}</p>
                            </div>
                        )}
                    </For>
                    <Show when={count() > 0}>
                        <strong class="nge-open-warnings__title">
                            {tn(count(), 'Opened with {n} issue', 'Opened with {n} issues')}
                        </strong>
                        <p class="nge-open-warnings__summary">
                            {openWarningSummary(openIssues(warnings()))}
                        </p>
                        <details class="nge-open-warnings__details">
                            <summary class="nge-open-warnings__toggle">{t('Details')}</summary>
                            <ul class="nge-open-warnings__list">
                                <For each={openIssues(warnings())}>
                                    {(w) => (
                                        <li
                                            class="nge-open-warnings__item"
                                            data-kind={w.kind}
                                            title={w.kind}
                                        >
                                            {describeReadWarning(w)}
                                        </li>
                                    )}
                                </For>
                            </ul>
                        </details>
                    </Show>
                </div>
                <button
                    class="nge-btn nge-open-warnings__dismiss"
                    type="button"
                    aria-label={
                        count() > 0
                            ? t('Dismiss open issues notice')
                            : t('Dismiss notice about the file')
                    }
                    onClick={() => setDismissed(() => warnings())}
                >
                    {t('Dismiss')}
                </button>
            </div>
        </Show>
    );
};
