/**
 * StyleEditDialog — Word's "Modify Style" (issues #21 / #801 / #1348): the
 * definition of a paragraph or character style. `StylesDropdown` asks the
 * engine what the style says (`getStyleProperties`), what it has from the
 * styles it is based on included, and opens the dialog with it; what is changed
 * goes out as one command, one undo step, and shows wherever the document uses
 * the style. What the boxes mean is the pure `styleForm.ts`. A style can be
 * based on any but itself and those based on it (issue #1300), and only one of
 * the user's own takes another name (issue #1400).
 *
 * It is the Font dialog for both sets of a run (issue #430), with the language of
 * each, the colours, lines and capitals the ribbon has (issue #1375), and for a
 * paragraph style the Paragraph dialog, its tab stops and the lines around it.
 */
import { createSignal, createUniqueId, For, Show, type Component } from 'solid-js';
import {
    createEditorCommands,
    createEditorState,
    tEngine,
    useFontRegistry,
    type StyleGalleryEntry,
    type StyleReport,
    type UnderlineStyle,
} from '@nge/core';
import { NO_EDGES } from './borderDraft';
import { HIGHLIGHT_SWATCHES } from './ColorPickers';
import { Dialog } from './Dialog';
import { createAnswer } from './dialogAnswer';
import { SLOTS, SlotSection } from './FontDialog';
import type { EffectsDraft } from './fontEffects';
import { CharacterSpacing } from './FontEffectsSection';
import { slotFromTheme } from './fontSourceMarkers';
import type { SlotDraft } from './fontSlots';
import { interfaceLanguage, t } from './language';
import { languagesFor, type LanguageSet } from './languages';
import { ParagraphBorderEditor } from './ParagraphBorderEditor';
import { ParagraphFields } from './ParagraphFields';
import {
    AUTOMATIC,
    basesOf,
    fontsPicked,
    isTicked,
    LETTER_BOXES,
    NO_COLOR,
    openStyle,
    styleChange,
    tick,
    withNow,
    type StyleForm,
} from './styleForm';
import { TabStopFields } from './TabStopFields';
import { TriCheckbox } from './TriCheckbox';
import { UNDERLINE_STYLES } from './UnderlineStyleDropdown';
import './StyleEditDialog.css';

/** Small fixed swatch row — the discrete-palette discipline from
 *  ColorPickers.tsx (one dispatch per commit, no continuous wheel). */
const TEXT_SWATCHES: readonly string[] = [
    '#000000', '#666666', '#980000', '#ff0000',
    '#ff9900', '#38761d', '#1155cc', '#9900ff',
];

const ID = 'nge-style-edit';
const SLOT_ID = { latin: `${ID}-latin`, complex_script: `${ID}-cs` } as const;
const LANGUAGE_OF = { latin: 'language', complex_script: 'language_cs' } as const;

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

    const ofCharacters = (): boolean => props.style.paragraph === undefined;
    const styles = (): readonly StyleGalleryEntry[] =>
        (ofCharacters() ? state.characterStyleGallery() : state.styleGallery()) ?? [];
    const name = (): string => tEngine(props.style.name);

    const apply = (): void => {
        /* All of it in `send`: what a box refused on this very key is said, not
         * what else is wrong. */
        void answer.send(() => {
            const now = form();
            const change = styleChange(opened, now, registry.nameOf);
            if ('error' in change) {
                answer.say(change.error);
                if (change.box) document.getElementById(`${ID}-${change.box}`)?.focus();
                return false;
            }
            const { properties } = change;
            if (!properties) return undefined;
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
                        onPointerDown={answer.newPress}
                        onKeyDown={answer.newPress}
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
                onKeyDown={answer.newPress}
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
                        autofocus={props.style.own}
                        autocomplete="off"
                        spellcheck={false}
                        data-nge-command="MODIFY_STYLE"
                        disabled={!props.style.own}
                        aria-describedby={props.style.own ? undefined : `${ID}-name-hint`}
                        value={form().name}
                        onInput={(e) => change({ name: e.currentTarget.value })}
                    />
                </div>
                <Show when={!props.style.own}>
                    <p id={`${ID}-name-hint`} class="nge-form__hint">
                        {t(
                            'Word knows its built-in styles by their names, so this one keeps its name.',
                        )}
                    </p>
                </Show>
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
                            >
                                <LanguageField
                                    id={`${SLOT_ID[s.key]}-language`}
                                    set={s.key}
                                    opened={opened[LANGUAGE_OF[s.key]]}
                                    value={form()[LANGUAGE_OF[s.key]]}
                                    onPick={(tag) => change({ [LANGUAGE_OF[s.key]]: tag })}
                                />
                            </SlotSection>
                        )}
                    </For>
                </div>

                <Swatches
                    id={`${ID}-color`}
                    label={t('Text colour')}
                    none={{ value: AUTOMATIC, label: t('Automatic') }}
                    colors={TEXT_SWATCHES}
                    opened={opened.color}
                    value={form().color}
                    onPick={(color) => change({ color })}
                />
                <Swatches
                    id={`${ID}-behind`}
                    label={t('Highlight colour')}
                    none={{ value: NO_COLOR, label: t('No colour') }}
                    colors={HIGHLIGHT_SWATCHES}
                    opened={opened.behind}
                    value={form().behind}
                    onPick={(behind) => change({ behind })}
                />
                <div class="nge-form__row">
                    <label class="nge-form__label" for={`${ID}-underline`}>
                        {t('Underline')}
                    </label>
                    <select
                        id={`${ID}-underline`}
                        class="nge-form__select"
                        data-nge-command="MODIFY_STYLE"
                        onChange={(e) => {
                            const line = e.currentTarget.value as UnderlineStyle | '';
                            change({ underline: line === '' ? undefined : line });
                        }}
                    >
                        <Show when={opened.underline === undefined}>
                            <option value="" selected={form().underline === undefined}>
                                {t('As in the paragraph')}
                            </option>
                        </Show>
                        <option value="None" selected={form().underline === 'None'}>
                            {t('None')}
                        </option>
                        <For each={UNDERLINE_STYLES}>
                            {({ value, label }) => (
                                <option value={value} selected={form().underline === value}>
                                    {t(label)}
                                </option>
                            )}
                        </For>
                    </select>
                </div>

                <fieldset class="nge-font-dialog__slot">
                    <legend class="nge-font-dialog__legend">
                        {t('Effects and character spacing')}
                    </legend>
                    <div class="nge-font-dialog__styles nge-style-edit__letters">
                        <For each={LETTER_BOXES}>
                            {({ box, label }) => (
                                <label class="nge-font-dialog__check">
                                    <TriCheckbox
                                        value={isTicked(form(), box)}
                                        data-nge-command="MODIFY_STYLE"
                                        data-nge-field={box}
                                        onValue={(on) => change(tick(form(), box, on))}
                                    />
                                    <span class="nge-font-dialog__check-label">{t(label)}</span>
                                </label>
                            )}
                        </For>
                    </div>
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
                        <>
                            <ParagraphFields
                                id={`${ID}-paragraph`}
                                form={paragraph()}
                                onChange={(patch) =>
                                    change({ paragraph: { ...paragraph(), ...patch } })
                                }
                            />
                            <TabStopFields
                                id={`${ID}-tab`}
                                stops={form().tab_stops}
                                onChange={(tab_stops) => change({ tab_stops })}
                                onRefused={answer.refuse}
                            />
                            <fieldset class="nge-paragraph__section" data-nge-field="borders">
                                <legend class="nge-form__label">{t('Borders')}</legend>
                                <ParagraphBorderEditor
                                    value={form().borders}
                                    mixed={NO_EDGES}
                                    onChange={(borders) => change({ borders })}
                                    onRefused={answer.refuse}
                                />
                            </fieldset>
                        </>
                    )}
                </Show>

                <p class="nge-form__message" role="alert">
                    {answer.problem()}
                </p>
            </form>
        </Dialog>
    );
};

/** The language of the text of one set. */
const LanguageField: Component<{
    id: string;
    set: LanguageSet;
    opened: string | undefined;
    value: string | undefined;
    onPick: (tag: string | undefined) => void;
}> = (props) => (
    <div class="nge-font-dialog__field">
        <label class="nge-form__label" for={props.id}>
            {t('Language')}
        </label>
        <select
            id={props.id}
            class="nge-form__select"
            data-nge-command="MODIFY_STYLE"
            data-nge-field="language"
            onChange={(e) => props.onPick(e.currentTarget.value || undefined)}
        >
            <Show when={props.opened === undefined}>
                <option value="" selected={props.value === undefined}>
                    {t('As in the paragraph')}
                </option>
            </Show>
            <For each={languagesFor(props.opened, interfaceLanguage(), props.set)}>
                {(l) => (
                    <option value={l.value} selected={props.value === l.value}>
                        {t(l.label)}
                    </option>
                )}
            </For>
        </select>
    </div>
);

/** One of `colors`, the style's own first where they have none like it, or none
 *  of them: a button with words in front of the row. */
const Swatches: Component<{
    id: string;
    label: string;
    none: { value: string; label: string };
    colors: readonly string[];
    opened: string | undefined;
    value: string | undefined;
    onPick: (value: string) => void;
}> = (props) => {
    const colors = (): readonly string[] => {
        const own = props.opened;
        const known = own === undefined || own === props.none.value || props.colors.includes(own);
        return known ? props.colors : [own, ...props.colors];
    };
    return (
        <div class="nge-form__row">
            <span class="nge-form__label" id={`${props.id}-label`}>
                {props.label}
            </span>
            <div
                class="nge-style-edit__swatches"
                role="group"
                aria-labelledby={`${props.id}-label`}
            >
                <button
                    class="nge-btn nge-btn--sm"
                    type="button"
                    aria-pressed={props.value === props.none.value}
                    data-active={props.value === props.none.value}
                    data-nge-command="MODIFY_STYLE"
                    onClick={() => props.onPick(props.none.value)}
                >
                    {props.none.label}
                </button>
                <For each={colors()}>
                    {(color) => (
                        <button
                            class="nge-style-edit__swatch"
                            type="button"
                            aria-label={color}
                            aria-pressed={props.value === color}
                            title={color}
                            style={{ background: color }}
                            data-active={props.value === color}
                            onClick={() => props.onPick(color)}
                        />
                    )}
                </For>
            </div>
        </div>
    );
};
