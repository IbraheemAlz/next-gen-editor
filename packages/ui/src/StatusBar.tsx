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
 *     `state.selectionWords()`. Characters and paragraphs: Review > Word
 *     Count.
 *   - "Working…" while somebody has waited more than a second for the engine:
 *     the margins of a long book, Replace All, a PDF.
 *   - Issue #345 — the document's enforced editing restriction
 *     (`ProtectionBadge`), when it has one.
 *   - BCP-47 language of the selected text, `Command::ApplyFormatting
 *     { patch.language }`.
 *   - The settings menu, and at the very end the one zoom control.
 */
import {
    createEffect,
    createMemo,
    createSignal,
    on,
    onCleanup,
    onMount,
    Show,
    untrack,
    type Accessor,
    type Component,
} from 'solid-js';
import { createEditorCommands, createEditorState } from '@nge/core';
import { afterChanges } from './afterChanges';
import { choiceList } from './choiceList';
import { t, tn } from './language';
import { PageCounter } from './PageCounter';
import { ZoomControls } from './ZoomControls';
import { Icon } from './icons';
import { SettingsMenu } from './SettingsMenu';
import { ProtectionBadge } from './ProtectionBadge';
import { protectionGate } from './protectionGate';
import './StatusBar.css';

const LANGUAGES: { value: string; label: string }[] = [
    { value: 'en-US', label: 'English (US)' },
    { value: 'en-GB', label: 'English (UK)' },
    { value: 'ar-EG', label: 'Arabic (EG)' },
    { value: 'ar-SA', label: 'Arabic (SA)' },
    { value: 'fr-FR', label: 'French' },
    { value: 'de-DE', label: 'German' },
    { value: 'es-ES', label: 'Spanish' },
    { value: 'zh-CN', label: 'Chinese (Simplified)' },
    { value: 'ja-JP', label: 'Japanese' },
    { value: 'he-IL', label: 'Hebrew' },
];

/** The words are counted again when the typing has rested so long. */
const COUNT_AT_REST_MS = 400;

export interface StatusBarProps {
    /** The words are counted again so long after a change at the latest, in
     *  ms. Default 1500. */
    pollMs?: number;
    /** Issue #850 — the page the user is looking at, 1-based (the host owns
     *  the scrolling). Default: the caret's page. */
    pageInView?: Accessor<number | undefined> | undefined;
}

export const StatusBar: Component<StatusBarProps> = (props) => {
    const cmd = createEditorCommands();
    const state = createEditorState();
    /* Issue #449 - the language is character formatting (APPLY_FORMATTING),
       refused by read-only / comments-only / forms protection. */
    const languageGate = protectionGate(state, 'applyAttrs');
    const [lang, setLang] = createSignal('en-US');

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
       with the total from before it ("5 of 3 words"). */
    const selecting = createMemo(() => state.selectionWords() !== undefined);
    createEffect(on(selecting, (yes) => void (yes && counts.now()), { defer: true }));
    /** `104 words`, or `3 of 104 words` while words are selected. */
    const words = (): string => {
        const total = state.stats()?.word_count;
        const selected = state.selectionWords();
        const said = { n: total ?? '–', selected: selected ?? 0 };
        return selected
            ? tn(total ?? 0, '{selected} of 1 word', '{selected} of {n} words', said)
            : tn(total ?? 0, '1 word', '{n} words', said);
    };

    const applyLanguage = async (v: string) => {
        setLang(v);
        if (!state.selection() || languageGate.locked()) return;
        await cmd.applyAttrs({ language: v });
    };

    return (
        <div class="nge-statusbar" role="status">
            <div class="nge-statusbar__group">
                <PageCounter pageInView={props.pageInView} />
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
                <label class="nge-statusbar__field">
                    <Icon name="language" size={16} />
                    <select
                        class="nge-select nge-statusbar__select"
                        aria-label={t('Language')}
                        disabled={languageGate.locked()}
                        title={languageGate.title(t('Language of the selected text'))}
                        value={lang()}
                        {...choiceList((value) => void applyLanguage(value))}
                    >
                        {LANGUAGES.map((l) => (
                            <option value={l.value}>{t(l.label)}</option>
                        ))}
                    </select>
                </label>
                <SettingsMenu />
                <ZoomControls />
            </div>
        </div>
    );
};
