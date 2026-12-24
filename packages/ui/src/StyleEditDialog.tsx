/**
 * StyleEditDialog — modal editor for a style DEFINITION (issue #21 §5;
 * issue #801: a character style's too, which has no paragraph fields).
 * Where `StylesDropdown` assigns a style to the caret paragraph or the
 * selected text (`Command::ApplyStyle` / `ApplyCharacterStyle`), this
 * dialog mutates the
 * `<w:style>` entry itself via `Command::ModifyStyle` — the engine
 * re-cascades every dependent paragraph immediately and regenerates
 * `styles.xml` on the next save.
 *
 * Patch semantics: every field starts BLANK ("Leave unchanged", or what the
 * gallery knows the style has, in grey) and
 * only touched fields enter the payload. tsify-next renders
 * `Option<T>` as `T | undefined` with REQUIRED keys, so under
 * `exactOptionalPropertyTypes` the builders below set EVERY key of
 * `BridgeSpanStylePatch` / `BridgeParaPropertiesPatch` /
 * `BridgeStyleProperties` explicitly — untouched fields to
 * `undefined` (the same discipline as `emptyPatch()` in @nge/core).
 * A half with no touched field is sent as `undefined` wholesale.
 *
 * Issue #430 — bold, italic and the size have a set for Latin text and one
 * for the complex scripts; one box says which of them the dialog changes.
 *
 * Failure path: the engine resolves `Event::Error` (e.g. unknown
 * style id) as a normal RPC reply, not a rejection — the message is
 * rendered inline and the dialog stays open.
 */
import { createSignal, createEffect, createUniqueId, For, Show, type Component } from 'solid-js';
import {
    createEditorCommands,
    tEngine,
    type Alignment,
    type BridgeParaPropertiesPatch,
    type BridgeSpanStylePatch,
    type BridgeStyleProperties,
    type Color,
    type FontSlot,
    type StylePreview,
} from '@nge/core';
import { t } from './language';
import { measureText } from './measure';
import { Dialog } from './Dialog';
import { createAnswer } from './dialogAnswer';
import { effectsPatch, effectsProblem, UNTOUCHED_EFFECTS, type EffectsDraft } from './fontEffects';
import { CharacterSpacing } from './FontEffectsSection';
import { MAX_PT, MIN_PT } from './fontSlots';
import { NumberField } from './NumberField';
import { AUTOMATIC_COLOR, fromHex } from './pagePalette';
import { MAX_SPACING_PT, SPACING_STEP_PT } from './spacingPt';
import { TriCheckbox } from './TriCheckbox';
import './StyleEditDialog.css';

/** Small fixed swatch row — the discrete-palette discipline from
 *  ColorPickers.tsx (one dispatch per commit, no continuous wheel). */
const TEXT_SWATCHES: string[] = [
    '#000000', '#666666', '#980000', '#ff0000',
    '#ff9900', '#38761d', '#1155cc', '#9900ff',
];

/** The text colour chosen: a swatch, or `'automatic'` (issue #1070). */
const colorOf = (chosen: string): Color | undefined =>
    chosen === 'automatic' ? AUTOMATIC_COLOR : fromHex(chosen);

/** Per-field "back to Leave unchanged" affordance — only rendered
 *  once the field is touched, so blank state stays visually quiet. */
const ResetButton: Component<{
    when: boolean;
    field: string;
    onReset: () => void;
}> = (props) => (
    <Show when={props.when}>
        <button
            class="nge-style-edit__reset"
            type="button"
            aria-label={t('Reset {field} to "Leave unchanged"', { field: props.field })}
            title={t('Reset to "Leave unchanged"')}
            onClick={props.onReset}
        >
            <span aria-hidden="true">↺</span>
        </button>
    </Show>
);

/** One of the style's space before / after rows (issue #815). */
const SpacingField: Component<{
    side: 'before' | 'after';
    value: number | undefined;
    onChange: (pt: number | undefined) => void;
}> = (props) => {
    const id = () => `nge-style-edit-space-${props.side}`;
    return (
        <div class="nge-form__row">
            <label class="nge-form__label" for={id()}>
                {t(props.side === 'before' ? 'Spacing before (pt)' : 'Spacing after (pt)')}
            </label>
            <div class="nge-form__inline">
                <NumberField
                    id={id()}
                    class="nge-form__input nge-style-edit__size"
                    min={0}
                    max={MAX_SPACING_PT}
                    step={SPACING_STEP_PT}
                    placeholder={t('Leave unchanged')}
                    value={props.value}
                    onNumber={(pt) => props.onChange(Number.isFinite(pt) ? pt : undefined)}
                />
                <ResetButton
                    when={props.value !== undefined}
                    field={t(props.side === 'before' ? 'spacing before' : 'spacing after')}
                    onReset={() => props.onChange(undefined)}
                />
            </div>
        </div>
    );
};

const triLabel = (v: boolean | undefined, now: boolean | undefined): string => {
    if (v !== undefined) return t(v ? 'On' : 'Off');
    if (now === undefined) return t('Leave unchanged');
    return t(now ? 'Leave unchanged (on)' : 'Leave unchanged (off)');
};

/** An on/off property of the style's text. */
const TriRow: Component<{
    id: string;
    label: string;
    hint?: string;
    /** What the style has, where that is known. */
    now?: boolean | undefined;
    value: boolean | undefined;
    onChange: (v: boolean | undefined) => void;
}> = (props) => (
    <div class="nge-form__row">
        <label class="nge-form__label" for={`nge-style-edit-${props.id}`}>
            {props.label}
        </label>
        <div class="nge-form__inline">
            <TriCheckbox
                id={`nge-style-edit-${props.id}`}
                class="nge-style-edit__check"
                value={props.value}
                onValue={props.onChange}
            />
            <span class="nge-style-edit__state">{triLabel(props.value, props.now)}</span>
            <ResetButton
                when={props.value !== undefined}
                field={props.label.toLowerCase()}
                onReset={() => props.onChange(undefined)}
            />
        </div>
        <Show when={props.hint}>
            <p class="nge-form__hint nge-style-edit__hint">{props.hint}</p>
        </Show>
    </div>
);

export interface StyleEditDialogProps {
    open: boolean;
    /** The `<w:style>` id to mutate (e.g. `Heading1`). */
    styleId: string;
    /** Human label for the title bar; falls back to the id. */
    styleLabel?: string | undefined;
    /** Issue #801 — a character style: text formatting only. */
    character?: boolean | undefined;
    /** What its text looks like now: the blank boxes say it. */
    now?: StylePreview | undefined;
    onClose: () => void;
}

export const StyleEditDialog: Component<StyleEditDialogProps> = (props) => {
    const cmd = createEditorCommands();

    /* Every field's zero state means "leave untouched". */
    const [displayName, setDisplayName] = createSignal('');
    const [bold, setBold] = createSignal<boolean | undefined>(undefined);
    const [italic, setItalic] = createSignal<boolean | undefined>(undefined);
    const [fontSize, setFontSize] = createSignal<number | undefined>(undefined);
    const [fontSlot, setFontSlot] = createSignal<FontSlot>('Both');
    const [colorHex, setColorHex] = createSignal<string | undefined>(undefined);
    const [alignment, setAlignment] = createSignal<Alignment | ''>('');
    const [lineSpacing, setLineSpacing] = createSignal<'' | '1' | '1.15' | '1.5' | '2'>('');
    /* Issue #815 — the style's space before / after, in points. */
    const [spaceBefore, setSpaceBefore] = createSignal<number | undefined>(undefined);
    const [spaceAfter, setSpaceAfter] = createSignal<number | undefined>(undefined);
    /* Issue #917 — hidden, and the characters' scale, spacing, position. */
    const [effects, setEffects] = createSignal(UNTOUCHED_EFFECTS);
    const changeEffects = (patch: Partial<EffectsDraft>) =>
        setEffects((e) => ({ ...e, ...patch }));
    const formId = createUniqueId();
    const answer = createAnswer(() => props.onClose());

    /* Re-blank every field each time the dialog reopens — the patch
     * always starts from "change nothing". */
    createEffect(() => {
        if (!props.open) return;
        setDisplayName('');
        setBold(undefined);
        setItalic(undefined);
        setFontSize(undefined);
        setFontSlot('Both');
        setColorHex(undefined);
        setAlignment('');
        setLineSpacing('');
        setSpaceBefore(undefined);
        setSpaceAfter(undefined);
        setEffects(UNTOUCHED_EFFECTS);
        answer.say('');
    });

    const effectsChange = () => effectsPatch(UNTOUCHED_EFFECTS, effects());

    const runTouched = () =>
        bold() !== undefined ||
        italic() !== undefined ||
        fontSize() !== undefined ||
        colorHex() !== undefined ||
        effectsChange() !== undefined;

    const paraTouched = () =>
        alignment() !== '' ||
        lineSpacing() !== '' ||
        spaceBefore() !== undefined ||
        spaceAfter() !== undefined;

    const touched = () =>
        runTouched() || paraTouched() || displayName().trim() !== '';

    /** Assemble the sparse payload — only touched halves materialize;
     *  inside a touched half every key is set explicitly (untouched
     *  fields to `undefined`) per exactOptionalPropertyTypes. */
    const buildProperties = (): BridgeStyleProperties => {
        const hex = colorHex();
        const change = effectsChange();
        const run_props: BridgeSpanStylePatch | undefined = runTouched()
            ? {
                  bold: bold(),
                  italic: italic(),
                  underline: undefined,
                  strike: undefined,
                  font_size: fontSize(),
                  color: hex !== undefined ? colorOf(hex) : undefined,
                  bg_color: undefined,
                  font_family: undefined,
                  caps: undefined,
                  small_caps: undefined,
                  font_slot: fontSlot(),
                  ...(change ? { effects: change } : {}),
              }
            : undefined;

        const align = alignment();
        const spacing = lineSpacing();
        const para_props: BridgeParaPropertiesPatch | undefined = paraTouched()
            ? {
                  alignment: align === '' ? undefined : align,
                  direction: undefined,
                  line_spacing_multiplier:
                      spacing === '' ? undefined : parseFloat(spacing),
                  indent_start_pt: undefined,
                  indent_end_pt: undefined,
                  first_line_pt: undefined,
                  space_before_pt: spaceBefore(),
                  space_after_pt: spaceAfter(),
                  shading: undefined,
              }
            : undefined;

        const name = displayName().trim();
        return {
            para_props,
            run_props,
            based_on: undefined,
            clear_based_on: undefined,
            display_name: name === '' ? undefined : name,
        };
    };

    /** The gallery knows the size of Latin text. */
    const sizeNow = (): string => {
        const pt = fontSlot() === 'ComplexScript' ? undefined : props.now?.font_size_pt;
        return pt === undefined ? t('Leave unchanged') : measureText(pt, 'pt');
    };

    const problemIn = (): string | null => {
        const outside = (pt: number | undefined, min: number, max: number): boolean =>
            pt !== undefined && (pt < min || pt > max);
        if (outside(fontSize(), MIN_PT, MAX_PT)) {
            return t('Font size must be between {min} and {max} pt.', { min: MIN_PT, max: MAX_PT });
        }
        if ([spaceBefore(), spaceAfter()].some((pt) => outside(pt, 0, MAX_SPACING_PT))) {
            return t('Spacing must be between 0 and {max} pt.', { max: MAX_SPACING_PT });
        }
        return effectsProblem(effects());
    };

    const apply = () => {
        const problem = problemIn();
        if (problem) answer.say(problem);
        else void answer.send(() => cmd.modifyStyle(props.styleId, buildProperties()));
    };

    return (
        <Dialog
            open={props.open}
            title={t('Edit style — {name}', { name: tEngine(props.styleLabel ?? props.styleId) })}
            description={t(
                'Blank fields are left unchanged. Applied changes show wherever the document uses this style.',
            )}
            onClose={props.onClose}
            size="md"
            footer={
                <>
                    <button class="nge-btn" type="button" onClick={props.onClose}>
                        {t('Cancel')}
                    </button>
                    <button
                        class="nge-btn nge-btn--primary"
                        type="submit"
                        form={formId}
                        disabled={!touched() || answer.busy()}
                        title={
                            touched()
                                ? t('Modify the "{name}" definition', { name: props.styleId })
                                : t('Every field is "Leave unchanged" — nothing to apply')
                        }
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
                    <label class="nge-form__label" for="nge-style-edit-name">
                        {t('Display name')}
                    </label>
                    <input
                        id="nge-style-edit-name"
                        class="nge-form__input"
                        type="text"
                        autofocus
                        placeholder={tEngine(props.styleLabel ?? props.styleId)}
                        value={displayName()}
                        onInput={(e) => setDisplayName(e.currentTarget.value)}
                    />
                </div>

                <TriRow
                    id="bold"
                    label={t('Bold')}
                    now={props.now?.bold}
                    value={bold()}
                    onChange={setBold}
                />

                <TriRow
                    id="italic"
                    label={t('Italic')}
                    now={props.now?.italic}
                    value={italic()}
                    onChange={setItalic}
                />

                <TriRow
                    id="hidden"
                    label={t('Hidden')}
                    hint={t('Hidden text stays in the document but is not shown, printed or copied.')}
                    value={effects().hidden === 'mixed' ? undefined : effects().hidden === true}
                    onChange={(v) => changeEffects({ hidden: v ?? 'mixed' })}
                />

                <div class="nge-form__row">
                    <label class="nge-form__label" for="nge-style-edit-size">
                        {t('Font size (pt)')}
                    </label>
                    <div class="nge-form__inline">
                        <NumberField
                            id="nge-style-edit-size"
                            class="nge-form__input nge-style-edit__size"
                            min={MIN_PT}
                            max={MAX_PT}
                            step={0.5}
                            placeholder={sizeNow()}
                            value={fontSize()}
                            onNumber={(pt) => setFontSize(Number.isFinite(pt) ? pt : undefined)}
                        />
                        <ResetButton
                            when={fontSize() !== undefined}
                            field={t('font size')}
                            onReset={() => setFontSize(undefined)}
                        />
                    </div>
                </div>

                <div class="nge-form__row">
                    <label class="nge-form__label" for="nge-style-edit-script">
                        {t('For text in')}
                    </label>
                    <select
                        id="nge-style-edit-script"
                        class="nge-form__select"
                        title={t(
                            'Bold, italic and the size are kept apart for Latin text and for the complex scripts',
                        )}
                        value={fontSlot()}
                        onChange={(e) => setFontSlot(e.currentTarget.value as FontSlot)}
                    >
                        <option value="Both">{t('All scripts')}</option>
                        <option value="Latin">{t('Latin script')}</option>
                        <option value="ComplexScript">{t('Complex scripts (Arabic, Hebrew, …)')}</option>
                    </select>
                </div>

                <div class="nge-form__row">
                    <span class="nge-form__label" id="nge-style-edit-color-label">
                        {t('Text colour')}
                    </span>
                    <div class="nge-form__inline">
                        <div
                            class="nge-style-edit__swatches"
                            role="group"
                            aria-labelledby="nge-style-edit-color-label"
                        >
                            <button
                                class="nge-btn nge-btn--sm"
                                type="button"
                                aria-pressed={colorHex() === 'automatic'}
                                data-active={colorHex() === 'automatic'}
                                onClick={() =>
                                    setColorHex(
                                        colorHex() === 'automatic' ? undefined : 'automatic',
                                    )
                                }
                            >
                                {t('Automatic')}
                            </button>
                            <For each={TEXT_SWATCHES}>
                                {(sw) => (
                                    <button
                                        class="nge-style-edit__swatch"
                                        type="button"
                                        aria-label={sw}
                                        aria-pressed={colorHex() === sw}
                                        title={sw}
                                        style={{ background: sw }}
                                        data-active={colorHex() === sw}
                                        onClick={() =>
                                            setColorHex(
                                                colorHex() === sw ? undefined : sw,
                                            )
                                        }
                                    />
                                )}
                            </For>
                        </div>
                        <Show when={colorHex() === undefined}>
                            <span class="nge-style-edit__state">{t('Leave unchanged')}</span>
                        </Show>
                        <ResetButton
                            when={colorHex() !== undefined}
                            field={t('text colour')}
                            onReset={() => setColorHex(undefined)}
                        />
                    </div>
                </div>

                <CharacterSpacing
                    id="nge-style-edit"
                    data-nge-command="MODIFY_STYLE"
                    unset={t('Leave unchanged')}
                    draft={effects()}
                    onChange={changeEffects}
                />

                <Show when={!props.character}>
                    <div class="nge-form__row">
                        <label class="nge-form__label" for="nge-style-edit-align">
                            {t('Alignment')}
                        </label>
                        <select
                            id="nge-style-edit-align"
                            class="nge-form__select"
                            value={alignment()}
                            onChange={(e) =>
                                setAlignment(e.currentTarget.value as Alignment | '')
                            }
                        >
                            <option value="">{t('Leave unchanged')}</option>
                            <option value="Start">{t('Start')}</option>
                            <option value="Center">{t('Center')}</option>
                            <option value="End">{t('End')}</option>
                            <option value="Justify">{t('Justify')}</option>
                        </select>
                    </div>

                    <div class="nge-form__row">
                        <label class="nge-form__label" for="nge-style-edit-spacing">
                            {t('Line spacing')}
                        </label>
                        <select
                            id="nge-style-edit-spacing"
                            class="nge-form__select"
                            value={lineSpacing()}
                            onChange={(e) =>
                                setLineSpacing(
                                    e.currentTarget.value as
                                        | ''
                                        | '1'
                                        | '1.15'
                                        | '1.5'
                                        | '2',
                                )
                            }
                        >
                            <option value="">{t('Leave unchanged')}</option>
                            <option value="1">{t('Single (1.0)')}</option>
                            <option value="1.15">1.15</option>
                            <option value="1.5">1.5</option>
                            <option value="2">{t('Double (2.0)')}</option>
                        </select>
                    </div>

                    <SpacingField side="before" value={spaceBefore()} onChange={setSpaceBefore} />

                    <SpacingField side="after" value={spaceAfter()} onChange={setSpaceAfter} />
                </Show>

                <Show when={answer.problem()}>
                    <div class="nge-form__hint nge-style-edit__error" role="alert">
                        {answer.problem()}
                    </div>
                </Show>
            </form>
        </Dialog>
    );
};
