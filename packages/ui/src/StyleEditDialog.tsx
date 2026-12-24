/**
 * StyleEditDialog — Word's "Modify Style" (issues #21 / #801 / #1348): the
 * definition of a paragraph or character style. `StylesDropdown` asks the
 * engine what the style says (`getStyleProperties`), what it has from the
 * styles it is based on included, and opens the dialog with it; what is changed
 * goes out as one command, one undo step, and shows wherever the document uses
 * the style. What the boxes mean is the pure `styleForm.ts`. A style can be
 * based on any but itself and those based on it (issue #1300).
 *
 * It is the Font dialog for both sets of a run (issue #430), a row of colours,
 * and for a paragraph style the Paragraph dialog.
 */
import { createSignal, createUniqueId, For, Show, type Component } from 'solid-js';
import {
    createEditorCommands,
    createEditorState,
    tEngine,
    useFontRegistry,
    type StyleGalleryEntry,
    type StyleReport,
} from '@nge/core';
import { Dialog } from './Dialog';
import { createAnswer } from './dialogAnswer';
import { SLOTS, SlotSection } from './FontDialog';
import type { EffectsDraft } from './fontEffects';
import { CharacterSpacing } from './FontEffectsSection';
import { slotFromTheme } from './fontSourceMarkers';
import type { SlotDraft } from './fontSlots';
import { t } from './language';
import { ParagraphFields } from './ParagraphFields';
import {
    AUTOMATIC,
    basesOf,
    fontsPicked,
    openStyle,
    styleChange,
    withNow,
    type StyleForm,
} from './styleForm';
import { TriCheckbox } from './TriCheckbox';
import './StyleEditDialog.css';

/** Small fixed swatch row — the discrete-palette discipline from
 *  ColorPickers.tsx (one dispatch per commit, no continuous wheel). */
const TEXT_SWATCHES: readonly string[] = [
    '#000000', '#666666', '#980000', '#ff0000',
    '#ff9900', '#38761d', '#1155cc', '#9900ff',
];

const ID = 'nge-style-edit';
const SLOT_ID = { latin: `${ID}-latin`, complex_script: `${ID}-cs` } as const;

export interface StyleEditDialogProps {
    /** What the engine says of the style, asked for as the dialog opens. */
    style: StyleReport;
    onClose: () => void;
}

export const StyleEditDialog: Component<StyleEditDialogProps> = (props) => {
    const cmd = createEditorCommands();
    const state = createEditorState();
    const registry = useFontRegistry();
    const formId = createUniqueId();
    const answer = createAnswer(() => props.onClose());
    /* The dialog is mounted for one style and one opening. */
    const opened = openStyle(props.style);
    const [form, setForm] = createSignal<StyleForm>(opened);
    const change = (patch: Partial<StyleForm>): void => {
        answer.say('');
        setForm((now) => ({ ...now, ...patch }));
    };
    const changeSlot = (key: 'latin' | 'complex_script', patch: Partial<SlotDraft>): void => {
        const set = { ...form()[key], ...patch };
        change(key === 'latin' ? { latin: set } : { complex_script: set });
    };
    const changeEffects = (patch: Partial<EffectsDraft>): void =>
        change({ effects: { ...form().effects, ...patch } });

    /** Its own colour first where the row has none like it. */
    const swatches = (): readonly string[] => {
        const own = opened.color;
        const known = own === undefined || own === AUTOMATIC || TEXT_SWATCHES.includes(own);
        return known ? TEXT_SWATCHES : [own, ...TEXT_SWATCHES];
    };
    const ofCharacters = (): boolean => props.style.paragraph === undefined;
    const styles = (): readonly StyleGalleryEntry[] =>
        (ofCharacters() ? state.characterStyleGallery() : state.styleGallery()) ?? [];
    const name = (): string => tEngine(props.style.name);

    const apply = (): void => {
        const now = form();
        const change = styleChange(opened, now, registry.nameOf);
        if ('error' in change) {
            answer.say(change.error);
            if (change.box) document.getElementById(`${ID}-${change.box}`)?.focus();
            return;
        }
        const { properties } = change;
        if (!properties) return props.onClose();
        void answer.send(() => {
            /* As from the ribbon: the file comes behind (issue #1349). */
            for (const font of fontsPicked(opened, now)) void registry.bringFont(font);
            return cmd.modifyStyle(props.style.id, properties);
        });
    };

    return (
        <Dialog
            open
            title={t('Edit style — {name}', { name: name() })}
            description={
                ofCharacters()
                    ? t(
                          'Changes show wherever the document uses this style. An empty box means that the text has it from its paragraph.',
                      )
                    : t('Changes show wherever the document uses this style.')
            }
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
                        form={formId}
                        disabled={answer.busy()}
                        title={t('Modify the "{name}" definition', { name: name() })}
                    >
                        {t('Apply')}
                    </button>
                </>
            }
        >
            <form
                id={formId}
                class="nge-form"
                noValidate
                onSubmit={(e) => {
                    e.preventDefault();
                    apply();
                }}
            >
                <div class="nge-form__row">
                    <label class="nge-form__label" for={`${ID}-name`}>
                        {t('Display name')}
                    </label>
                    <input
                        id={`${ID}-name`}
                        class="nge-form__input"
                        type="text"
                        dir="auto"
                        autofocus
                        autocomplete="off"
                        spellcheck={false}
                        value={form().name}
                        onInput={(e) => change({ name: e.currentTarget.value })}
                    />
                </div>
                <div class="nge-form__row">
                    <label class="nge-form__label" for={`${ID}-based-on`}>
                        {t('Based on')}
                    </label>
                    <select
                        id={`${ID}-based-on`}
                        class="nge-form__select"
                        data-nge-command="MODIFY_STYLE"
                        onChange={(e) => change({ based_on: e.currentTarget.value })}
                    >
                        <option value="" selected={form().based_on === ''}>
                            {t('(no style)')}
                        </option>
                        <For each={basesOf(props.style, styles())}>
                            {(style) => (
                                <option
                                    value={style.id}
                                    dir="auto"
                                    selected={form().based_on === style.id}
                                >
                                    {tEngine(style.name)}
                                </option>
                            )}
                        </For>
                    </select>
                </div>
                <Show when={!ofCharacters()}>
                    <div class="nge-form__row">
                        <label class="nge-form__label" for={`${ID}-next`}>
                            {t('Next paragraph')}
                        </label>
                        <select
                            id={`${ID}-next`}
                            class="nge-form__select"
                            data-nge-command="MODIFY_STYLE"
                            onChange={(e) => change({ next: e.currentTarget.value })}
                        >
                            <For each={withNow(styles(), props.style.next)}>
                                {(style) => (
                                    <option
                                        value={style.id}
                                        dir="auto"
                                        selected={form().next === style.id}
                                    >
                                        {tEngine(style.name)}
                                    </option>
                                )}
                            </For>
                        </select>
                    </div>
                </Show>

                <div class="nge-font-dialog__slots">
                    <For each={SLOTS}>
                        {(s) => (
                            <SlotSection
                                legend={s.legend}
                                style={s.style}
                                hint={s.hint}
                                id={SLOT_ID[s.key]}
                                slot={s.slot}
                                data-nge-command="MODIFY_STYLE"
                                draft={form()[s.key]}
                                seed={{
                                    ...opened[s.key],
                                    name:
                                        s.key === 'latin'
                                            ? props.style.font_latin
                                            : props.style.font_cs,
                                    fromTheme: slotFromTheme(props.style.font_source, s.key),
                                }}
                                placeholder={!registry.offers(opened[s.key].family ?? '')}
                                onFamily={(family) => changeSlot(s.key, { family })}
                                onSize={(size) => changeSlot(s.key, { size })}
                                onBold={(bold) => changeSlot(s.key, { bold })}
                                onItalic={(italic) => changeSlot(s.key, { italic })}
                            />
                        )}
                    </For>
                </div>

                <div class="nge-form__row">
                    <span class="nge-form__label" id={`${ID}-color-label`}>
                        {t('Text colour')}
                    </span>
                    <div
                        class="nge-style-edit__swatches"
                        role="group"
                        aria-labelledby={`${ID}-color-label`}
                    >
                        <button
                            class="nge-btn nge-btn--sm"
                            type="button"
                            aria-pressed={form().color === AUTOMATIC}
                            data-active={form().color === AUTOMATIC}
                            data-nge-command="MODIFY_STYLE"
                            onClick={() => change({ color: AUTOMATIC })}
                        >
                            {t('Automatic')}
                        </button>
                        <For each={swatches()}>
                            {(sw) => (
                                <button
                                    class="nge-style-edit__swatch"
                                    type="button"
                                    aria-label={sw}
                                    aria-pressed={form().color === sw}
                                    title={sw}
                                    style={{ background: sw }}
                                    data-active={form().color === sw}
                                    onClick={() => change({ color: sw })}
                                />
                            )}
                        </For>
                    </div>
                </div>

                <fieldset class="nge-font-dialog__slot">
                    <legend class="nge-font-dialog__legend">
                        {t('Effects and character spacing')}
                    </legend>
                    <label class="nge-font-dialog__check">
                        <TriCheckbox
                            value={
                                form().effects.hidden === 'mixed'
                                    ? undefined
                                    : form().effects.hidden === true
                            }
                            aria-describedby={`${ID}-hidden-hint`}
                            data-nge-command="MODIFY_STYLE"
                            data-nge-field="hidden"
                            onValue={(hidden) => changeEffects({ hidden })}
                        />
                        <span class="nge-font-dialog__check-label">{t('Hidden')}</span>
                    </label>
                    <p id={`${ID}-hidden-hint`} class="nge-form__hint nge-font-dialog__hint">
                        {t('Hidden text stays in the document but is not shown, printed or copied.')}
                    </p>
                    <CharacterSpacing
                        id={ID}
                        data-nge-command="MODIFY_STYLE"
                        {...(ofCharacters() ? { unset: t('As in the paragraph') } : {})}
                        draft={form().effects}
                        onChange={changeEffects}
                    />
                </fieldset>

                <Show when={form().paragraph}>
                    {(paragraph) => (
                        <ParagraphFields
                            id={`${ID}-paragraph`}
                            form={paragraph()}
                            onChange={(patch) => change({ paragraph: { ...paragraph(), ...patch } })}
                        />
                    )}
                </Show>

                <p class="nge-form__message" role="alert">
                    {answer.problem()}
                </p>
            </form>
        </Dialog>
    );
};
