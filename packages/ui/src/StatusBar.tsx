/**
 * StatusBar — the strip under the document: where one is in it, how long it
 * is, its language, the zoom (Word's status bar, issue #863). What only
 * somebody working on the editor asks (the renderer, the paint times) is in
 * the Dev HUD.
 *
 *   - Issue #850 — "Page 3 of 12", and the box behind it that goes to a
 *     page (`PageCounter`).
 *   - "Section 2 of 3", in a document that has more than one.
 *   - Issue #788 — the words: `104 words`, and while text is selected
 *     `3 of 104 words` (Word for the web), the first number from
 *     `state.selectionWords()`. In a header, a footer or a text box, whose
 *     words the total leaves out, `3 words selected` (issue #1487).
 *     Characters and paragraphs: Review > Word Count.
 *   - "Working…" while somebody has waited more than a second for the engine:
 *     the margins of a long book, Replace All, a PDF.
 *   - Issue #345 — the document's enforced editing restriction
 *     (`ProtectionBadge`), when it has one.
 *   - Issue #1154 — the language of the text at the caret, and the one to
 *     give the selected text or what is typed next (`LanguageList`).
 *   - The settings menu, and at the very end the one zoom control.
 */
import {
    createEffect,
    createMemo,
    on,
    onCleanup,
    onMount,
    Show,
    untrack,
    type Component,
} from 'solid-js';
import { createEditorCommands, createEditorState } from '@nge/core';
import { afterChanges } from './afterChanges';
import { t, tn } from './language';
import { LanguageList } from './LanguageList';
import { PageCounter } from './PageCounter';
import { ZoomControls } from './ZoomControls';
import { SettingsMenu } from './SettingsMenu';
import { ProtectionBadge } from './ProtectionBadge';
import './StatusBar.css';

/** The words are counted again when the typing has rested so long. */
const COUNT_AT_REST_MS = 400;

export interface StatusBarProps {
    /** The words are counted again so long after a change at the latest, in
     *  ms. Default 1500. */
    pollMs?: number;
}

export const StatusBar: Component<StatusBarProps> = (props) => {
    const cmd = createEditorCommands();
    const state = createEditorState();

    const refresh = async (): Promise<void> => {
        try {
            await cmd.requestStats();
        } catch {
            /* worker may have trapped — recovery handles it */
        }
    };
    /* The engine reads the whole text for the counts, so only a change asks
       for them (the Dev HUD has a clock of its own). */
    const counts = afterChanges(
        () => void refresh(),
        COUNT_AT_REST_MS,
        untrack(() => props.pollMs) ?? 1500,
    );
    onMount(() => void refresh());
    createEffect(on(state.documentRevision, () => counts.changed(), { defer: true }));
    onCleanup(() => counts.stop());

    /* Issue #788 — a selection made right after typing must not be compared
       with the total from before it ("5 of 3 words"): it is counted at once,
       and until the answer is there the bar names no total. */
    const selecting = createMemo(() => state.selectionWords() !== undefined);
    createEffect(on(selecting, (yes) => void (yes && counts.now()), { defer: true }));
    /** Whether the total has the words of the text being edited: the body and
     *  its notes. */
    const inTotal = (): boolean => {
        const area = state.editingStory()?.area;
        return area === undefined || area === 'Footnote' || area === 'Endnote';
    };
    /** `104 words`; `3 of 104 words` while words are selected, `3 words
     *  selected` where the total does not contain them. */
    const words = (): string => {
        const total = state.stats()?.word_count;
        const selected = state.selectionWords();
        if (!selected) return tn(total ?? 0, '1 word', '{n} words', { n: total ?? '–' });
        return inTotal() && total !== undefined && selected <= total
            ? tn(total, '{selected} of 1 word', '{selected} of {n} words', { selected })
            : tn(selected, '1 word selected', '{n} words selected');
    };

    return (
        <div class="nge-statusbar" role="status">
            <div class="nge-statusbar__group">
                <PageCounter />
                <Show when={(state.sectionGeometry()?.section_count ?? 1) > 1}>
                    <span class="nge-statusbar__stat" title={t('The section the caret is in')}>
                        {t('Section {section} of {count}', {
                            section: (state.sectionGeometry()?.section_index ?? 0) + 1,
                            count: state.sectionGeometry()?.section_count ?? 1,
                        })}
                    </span>
                </Show>
                {/* Off: it changes with every word that is typed. */}
                <span
                    class="nge-statusbar__stat"
                    aria-live="off"
                    title={t('Words, without headers, footers, text boxes and tracked deletions')}
                >
                    {words()}
                </span>
                <Show when={state.working()}>
                    <span class="nge-statusbar__working">{t('Working…')}</span>
                </Show>
                {/* Issue #345 — the enforced editing restriction, if any. */}
                <ProtectionBadge />
            </div>

            <div class="nge-statusbar__group nge-statusbar__group--end">
                <LanguageList />
                <SettingsMenu />
                <ZoomControls />
            </div>
        </div>
    );
};
