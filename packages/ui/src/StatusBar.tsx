/**
 * StatusBar — pinned bottom strip with document stats + lifecycle
 * affordances. Sprint 8 (UI Edition) consolidates several pieces
 * that previously lived in disparate toolbar slots:
 *
 *   - Issue #850 — "Page 3 of 12", and the box behind it that goes to a
 *     page (`PageCounter`).
 *   - Live paragraph / word / character counts from `state.stats()`.
 *     Issue #788 — while text is selected the words read `3 of 104 words`
 *     (Word for the web), the first number from `state.selectionWords()`.
 *   - BCP-47 language tag picker (`en-US`, `ar-EG`, …) dispatching
 *     `Command::ApplyFormatting { patch.language }` against the
 *     current selection.
 *   - Zoom controls relocated from Sprint 1's toolbar to where they
 *     conventionally live in a word processor.
 *   - Issue #345 — the document's enforced editing restriction
 *     (`ProtectionBadge`), when it has one.
 *   - Active renderer indicator (`Canvas2D` / `Vello`) — read-only
 *     status; the `SettingsMenu` below offers the reload-to-switch
 *     affordance.
 *
 * Component is purely visual; mutations all go through the SDK
 * commands or the embedded `ZoomControls` / `SettingsMenu`.
 */
import {
    createEffect,
    createMemo,
    createSignal,
    on,
    onCleanup,
    type Accessor,
    type Component,
} from 'solid-js';
import { createEditorCommands, createEditorState } from '@nge/core';
import { PageCounter } from './PageCounter';
import { ZoomControls } from './ZoomControls';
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

export interface StatusBarProps {
    /** Stats polling cadence in ms. Default 1500. */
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
    /* Poll stats so the counts update as the user types. The DevHud
     * polls separately when visible; the cadences cooperate. */
    createEffect(() => {
        const ms = props.pollMs ?? 1500;
        let cancelled = false;
        const tick = async () => {
            if (!cancelled) await refresh();
        };
        void tick();
        const id = window.setInterval(tick, ms);
        onCleanup(() => {
            cancelled = true;
            window.clearInterval(id);
        });
    });

    /* Issue #788 — a selection made right after typing must not be compared
       with the total of a poll ago ("5 of 3 words"): one refresh when a
       selection appears, none while it grows. */
    const selecting = createMemo(() => state.selectionWords() !== undefined);
    createEffect(on(selecting, (yes) => void (yes && refresh()), { defer: true }));
    /** `104 words`, or `3 of 104 words` while words are selected. */
    const words = (): string => {
        const total = state.stats()?.word_count ?? '–';
        const selected = state.selectionWords();
        return selected ? `${selected} of ${total} words` : `${total} words`;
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
                {/* Phase 3 (#40) — 1-based "Sec i/n" from the caret's
                    SelectionChanged.section_geometry read-back. */}
                <span class="nge-statusbar__stat" title="Section (caret) / total sections">
                    Sec {(state.sectionGeometry()?.section_index ?? 0) + 1}/
                    {state.sectionGeometry()?.section_count ?? 1}
                </span>
                <span class="nge-statusbar__sep" aria-hidden="true">·</span>
                <span class="nge-statusbar__stat" title="Paragraphs">
                    ¶ {state.stats()?.paragraph_count ?? '–'}
                </span>
                <span class="nge-statusbar__sep" aria-hidden="true">·</span>
                <span
                    class="nge-statusbar__stat"
                    title="Words, without headers, footers, text boxes and tracked deletions"
                >
                    {words()}
                </span>
                <span class="nge-statusbar__sep" aria-hidden="true">·</span>
                <span class="nge-statusbar__stat" title="Characters (with spaces)">
                    {state.stats()?.character_count ?? '–'} chars
                </span>
                {/* Issue #345 — the enforced editing restriction, if any. */}
                <ProtectionBadge />
            </div>

            <div class="nge-statusbar__spacer" />

            <div class="nge-statusbar__group">
                <label class="nge-statusbar__field">
                    <span class="nge-statusbar__sublabel" aria-hidden="true">🌐</span>
                    <select
                        class="nge-statusbar__select"
                        aria-label="Language"
                        disabled={languageGate.locked()}
                        title={languageGate.title('Language')}
                        value={lang()}
                        onChange={(e) => void applyLanguage(e.currentTarget.value)}
                    >
                        {LANGUAGES.map((l) => (
                            <option value={l.value}>{l.label}</option>
                        ))}
                    </select>
                </label>

                <span class="nge-statusbar__renderer" title="Active renderer">
                    {state.renderer() === 'vello' ? '⚡ Vello' : '🎨 Canvas2D'}
                </span>

                <ZoomControls />

                <SettingsMenu />
            </div>
        </div>
    );
};
