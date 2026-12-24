/**
 * FontDialog — Word's Font dialog for the two OOXML script slots
 * (issue #420): a "Latin text" section (`<w:sz>`, `<w:b>`, `<w:i>`,
 * `w:ascii` / `w:hAnsi`) and a "Complex scripts" section (`<w:szCs>`,
 * `<w:bCs>`, `<w:iCs>`, `w:cs` — Arabic, Hebrew, Thai, …), each with its
 * own family, size, bold and italic.
 *
 * The toolbar (`FontPickers`, `TextFormatButtons`) keeps writing BOTH
 * slots, as Word's ribbon does; this dialog is how an Arabic document
 * gets "14 pt Arabic next to 11 pt Latin" in one run.
 *
 * Seed: every time the dialog opens it reads the caret run's RESOLVED
 * values per slot from `createEditorState()` — `slotFormats()` (family
 * id / size / bold / italic, issue #420) and `resolvedFontLatin()` /
 * `resolvedFontCs()` + `fontSource()` (the display name and whether a
 * theme supplied it, issue #423). A family the font registry does not
 * ship (a theme's Calibri) shows by name as a disabled placeholder; it
 * is kept unless the user picks a registry font. Issue #430 — a value the
 * selected text does not agree on is an empty box or an undecided check
 * mark (`fontSlots.ts`).
 *
 * Apply: per slot, only the fields the user changed go out, as ONE
 * `APPLY_FORMATTING` with that slot (`cmd.setSlotFormat`), or one for
 * both when both are given the same — at most two undo steps, and a mixed
 * selection keeps every attribute nobody touched. A changed family is loaded just in time first
 * (`registry.ensureFont`). The range is the engine's live selection; a
 * collapsed caret arms the formatting for the next keystroke. An
 * `Event::Error` reply is shown inline and the dialog stays open.
 *
 * Issues #857 / #855 — below them, for text of every script: the Hidden
 * box and Word's "Advanced" values the engine lays out (scale, spacing,
 * position; `FontEffectsSection`). Their changes ride on the Latin
 * section's command, so the dialog stays at two undo steps at most.
 *
 * Modal via the shared `<Dialog>` primitive (solid-js/web `<Portal>`).
 * Every control carries `data-nge-command="APPLY_FORMATTING"` (the
 * issue #342 parity matrix) and `data-nge-font-slot` for tests.
 */
import {
    createEffect,
    createSignal,
    createUniqueId,
    For,
    Show,
    untrack,
    type Component,
} from 'solid-js';
import { createStore } from 'solid-js/store';
import {
    createEditorCommands,
    createEditorState,
    useFontRegistry,
    type FontSlot,
    type SlotFormatPatch,
} from '@nge/core';
import { Dialog } from './Dialog';
import { refusalText } from './ErrorToast';
import { effectsPatch, effectsProblem, effectsSeed, NO_EFFECTS } from './fontEffects';
import { FontEffectsSection } from './FontEffectsSection';
import {
    MAX_PT,
    MIN_PT,
    roundPt,
    sizeProblem,
    slotCommands,
    slotPatch,
    slotSeed,
    type SlotDraft,
} from './fontSlots';
import { FontOptions } from './FontOptions';
import { slotFromTheme } from './fontSourceMarkers';
import { t } from './language';
import { NumberField } from './NumberField';
import { TriCheckbox } from './TriCheckbox';
import './FontDialog.css';

type SlotKey = 'latin' | 'complex_script';

export interface SlotSeed extends SlotDraft {
    /** Display name of the resolved family (the placeholder's label). */
    name: string;
    /** The resolved family comes from the document theme. */
    fromTheme: boolean;
}

/** The two sets of a run; the style dialog has them too (issue #1348). */
export const SLOTS: ReadonlyArray<{
    key: SlotKey;
    slot: FontSlot;
    legend: string;
    /** The name of its Bold and Italic boxes. */
    style: string;
    hint: string;
    /** Element-id stem. */
    id: string;
}> = [
    {
        key: 'latin',
        slot: 'Latin',
        legend: 'Latin text',
        style: 'Latin text style',
        hint: 'Latin, Greek, Cyrillic and other non-complex scripts.',
        id: 'nge-font-dialog-latin',
    },
    {
        key: 'complex_script',
        slot: 'ComplexScript',
        legend: 'Complex scripts',
        style: 'Complex scripts style',
        hint: 'Arabic, Hebrew, Thai and other complex scripts.',
        id: 'nge-font-dialog-cs',
    },
];

const EMPTY: SlotSeed = {
    family: '',
    name: '',
    fromTheme: false,
    size: 12,
    bold: false,
    italic: false,
};

export interface FontDialogProps {
    open: boolean;
    onClose: () => void;
}

export const FontDialog: Component<FontDialogProps> = (props) => {
    const cmd = createEditorCommands();
    const state = createEditorState();
    const registry = useFontRegistry();
    const form = createUniqueId();

    const [drafts, setDrafts] = createStore<Record<SlotKey, SlotDraft>>({
        latin: { ...EMPTY },
        complex_script: { ...EMPTY },
    });
    /* What the dialog opened with — the baseline "changed" is measured
       against, and the placeholder / theme marker's source. */
    const [seeds, setSeeds] = createSignal<Record<SlotKey, SlotSeed>>({
        latin: { ...EMPTY },
        complex_script: { ...EMPTY },
    });
    const [effects, setEffects] = createSignal(NO_EFFECTS);
    const [effectsWere, setEffectsWere] = createSignal(NO_EFFECTS);
    const [busy, setBusy] = createSignal(false);
    const [error, setError] = createSignal<string | null>(null);

    const seedOf = (key: SlotKey): SlotSeed => {
        const format = state.slotFormats()?.[key];
        if (!format) return { ...EMPTY };
        const name = key === 'latin' ? state.resolvedFontLatin() : state.resolvedFontCs();
        return {
            ...slotSeed(format),
            name: name ?? format.font_family,
            fromTheme: slotFromTheme(state.fontSource(), key),
        };
    };

    /* Re-seed on every OPEN only: a SELECTION_CHANGED arriving while the
       dialog is up must not clobber the user's edits. */
    createEffect(() => {
        if (!props.open) return;
        untrack(() => {
            const next = { latin: seedOf('latin'), complex_script: seedOf('complex_script') };
            setSeeds(next);
            setDrafts('latin', { ...next.latin });
            setDrafts('complex_script', { ...next.complex_script });
            const shown = effectsSeed(state.attrsAtCaret(), state.attrsMixed());
            setEffectsWere(shown);
            setEffects(shown);
            setError(null);
        });
    });

    const inRegistry = (id: string | undefined) => id !== undefined && registry.offers(id);

    const patchFor = (key: SlotKey): SlotFormatPatch => {
        const patch = slotPatch(seeds()[key], drafts[key]);
        const changed = key === 'latin' && effectsPatch(effectsWere(), effects());
        if (changed) patch.effects = changed;
        return patch;
    };

    const apply = async () => {
        for (const { key, legend } of SLOTS) {
            const refused = sizeProblem(seeds()[key], drafts[key]);
            if (refused !== null) {
                setError(`${t(legend)}: ${refused}`);
                return;
            }
        }
        const problem = effectsProblem(effects());
        if (problem !== null) {
            setError(problem);
            return;
        }
        setBusy(true);
        setError(null);
        try {
            for (const [slot, patch] of slotCommands(patchFor('latin'), patchFor('complex_script'))) {
                if (Object.keys(patch).length === 0) continue;
                if (patch.fontFamily !== undefined) {
                    await registry.ensureFont(patch.fontFamily);
                    patch.fontFamily = registry.nameOf(patch.fontFamily);
                }
                const evt = await cmd.setSlotFormat(slot, patch);
                if (evt.type === 'ERROR') throw new Error(refusalText(evt));
            }
            props.onClose();
        } catch (e) {
            setError(e instanceof Error ? e.message : String(e));
        } finally {
            setBusy(false);
        }
    };

    return (
        <Dialog
            open={props.open}
            title={t('Font')}
            description={t(
                'Format Latin text and complex-script text (Arabic, Hebrew, …) separately. The toolbar changes both.',
            )}
            onClose={props.onClose}
            size="lg"
            footer={
                <>
                    <button class="nge-btn" type="button" onClick={props.onClose}>
                        {t('Cancel')}
                    </button>
                    <button
                        class="nge-btn nge-btn--primary"
                        type="submit"
                        form={form}
                        disabled={busy()}
                        data-nge-command="APPLY_FORMATTING"
                    >
                        {t('Apply')}
                    </button>
                </>
            }
        >
            <form
                id={form}
                class="nge-form nge-font-dialog"
                noValidate
                onSubmit={(e) => {
                    e.preventDefault();
                    void apply();
                }}
            >
                <div class="nge-font-dialog__slots">
                    <For each={SLOTS}>
                        {(s) => (
                            <SlotSection
                                legend={s.legend}
                                style={s.style}
                                hint={s.hint}
                                id={s.id}
                                slot={s.slot}
                                data-nge-command="APPLY_FORMATTING"
                                draft={drafts[s.key]}
                                placeholder={!inRegistry(seeds()[s.key].family)}
                                seed={seeds()[s.key]}
                                onFamily={(v) => setDrafts(s.key, 'family', v)}
                                onSize={(v) => setDrafts(s.key, 'size', v)}
                                onBold={(v) => setDrafts(s.key, 'bold', v)}
                                onItalic={(v) => setDrafts(s.key, 'italic', v)}
                            />
                        )}
                    </For>
                </div>
                <FontEffectsSection
                    draft={effects()}
                    onChange={(patch) => setEffects((e) => ({ ...e, ...patch }))}
                />
                <Show when={error()}>
                    <div class="nge-form__hint nge-font-dialog__error" role="alert">
                        {error()}
                    </div>
                </Show>
            </form>
        </Dialog>
    );
};

export const SlotSection: Component<{
    legend: string;
    style: string;
    hint: string;
    id: string;
    slot: FontSlot;
    /** What the fields are sent with: a literal where the section is used,
     *  `tools/parity` reads it there. */
    'data-nge-command': 'APPLY_FORMATTING' | 'MODIFY_STYLE';
    draft: SlotDraft;
    seed: SlotSeed;
    /** The seed family is not a registry font: offer it as a disabled
     *  placeholder option so the select can show it. */
    placeholder: boolean;
    onFamily: (id: string) => void;
    onSize: (pt: number) => void;
    onBold: (v: boolean) => void;
    onItalic: (v: boolean) => void;
}> = (props) => {
    /* The select's value is synced in a user effect, after the option
       list rendered (a `value` binding could run first). */
    const registry = useFontRegistry();
    let familyEl: HTMLSelectElement | undefined;
    createEffect(() => {
        const id = props.draft.family;
        registry.fonts();
        registry.groups();
        void props.placeholder;
        void props.seed.family;
        if (!familyEl) return;
        /* Nothing selected: any font of the list is a choice. */
        if (id === undefined) familyEl.selectedIndex = -1;
        else if (familyEl.value !== id) familyEl.value = id;
    });
    const themeMarker = () =>
        props.seed.fromTheme &&
        props.seed.family !== undefined &&
        props.draft.family === props.seed.family;
    return (
        <fieldset class="nge-font-dialog__slot" data-nge-font-slot={props.slot}>
            <legend class="nge-font-dialog__legend">{t(props.legend)}</legend>
            <p class="nge-form__hint nge-font-dialog__hint">{t(props.hint)}</p>
            <div class="nge-font-dialog__field">
                <label class="nge-form__label" for={`${props.id}-family`}>
                    {t('Font')}
                </label>
                <div class="nge-font-dialog__family">
                    <select
                        ref={familyEl}
                        id={`${props.id}-family`}
                        class="nge-form__select"
                        {...{ 'data-nge-command': props['data-nge-command'] }}
                        data-nge-font-slot={props.slot}
                        data-nge-field="family"
                        onChange={(e) => props.onFamily(e.currentTarget.value)}
                    >
                        <Show when={props.placeholder && props.seed.family}>
                            <option value={props.seed.family} disabled>
                                {props.seed.name}
                            </option>
                        </Show>
                        <FontOptions />
                    </select>
                    <Show when={themeMarker()}>
                        <span
                            class="nge-font-dialog__source"
                            title={t('This font comes from the document theme')}
                        >
                            {t('(theme)')}
                        </span>
                    </Show>
                </div>
            </div>
            <div class="nge-font-dialog__field">
                <label class="nge-form__label" for={`${props.id}-size`}>
                    {t('Size (pt)')}
                </label>
                <NumberField
                    id={`${props.id}-size`}
                    class="nge-form__input nge-font-dialog__size"
                    min={MIN_PT}
                    max={MAX_PT}
                    step="0.5"
                    value={props.draft.size}
                    {...{ 'data-nge-command': props['data-nge-command'] }}
                    data-nge-font-slot={props.slot}
                    data-nge-field="size"
                    onNumber={(pt) => props.onSize(roundPt(pt))}
                />
            </div>
            <div class="nge-font-dialog__styles" role="group" aria-label={t(props.style)}>
                <label class="nge-font-dialog__check">
                    <TriCheckbox
                        value={props.draft.bold}
                        {...{ 'data-nge-command': props['data-nge-command'] }}
                        data-nge-font-slot={props.slot}
                        data-nge-field="bold"
                        onValue={props.onBold}
                    />
                    <span class="nge-font-dialog__check-label nge-font-dialog__check-label--bold">
                        {t('Bold')}
                    </span>
                </label>
                <label class="nge-font-dialog__check">
                    <TriCheckbox
                        value={props.draft.italic}
                        {...{ 'data-nge-command': props['data-nge-command'] }}
                        data-nge-font-slot={props.slot}
                        data-nge-field="italic"
                        onValue={props.onItalic}
                    />
                    <span class="nge-font-dialog__check-label nge-font-dialog__check-label--italic">
                        {t('Italic')}
                    </span>
                </label>
            </div>
        </fieldset>
    );
};
