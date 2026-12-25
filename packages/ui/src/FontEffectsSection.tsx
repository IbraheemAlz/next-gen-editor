/**
 * FontEffectsSection — the Font dialog's part for text of every script, unlike
 * its two slot sections: the lines under and through the text and the marks on
 * it (issues #1208 / #912), the Hidden box (issue #857), and Word's "Advanced"
 * page (issues #855 / #912): scale, spacing, position, kerning, ligatures.
 */
import { createEffect, For, Show, type Component } from 'solid-js';
import type { UnderlineStyle } from '@nge/core';
import {
    FIRST_KERNING_PT,
    FIRST_POSITION_PT,
    FIRST_SPACING_PT,
    MAX_KERNING_PT,
    MAX_OFFSET_PT,
    MAX_SCALE_PCT,
    MIN_SCALE_PCT,
    withWay,
    type EffectsDraft,
    type Offset,
    type Way,
} from './fontEffects';
import { t } from './language';
import { LIGATURES, type LigatureChoice } from './letterLooks';
import { LinesAndMarks } from './LinesAndMarks';
import { NumberField } from './NumberField';
import { OpenSelect } from './OpenSelect';
import { TriCheckbox } from './TriCheckbox';
import './FontDialog.css';

/** The line under the text and the single one through it: beside the effects
 *  on the wire. */
export interface TextLinesDraft {
    underline: UnderlineStyle | undefined;
    strike: boolean | undefined;
}

export const FontEffectsSection: Component<{
    draft: EffectsDraft;
    /** What the dialog opened with. */
    opened: EffectsDraft;
    onChange: (patch: Partial<EffectsDraft>) => void;
    lines: TextLinesDraft;
    onLines: (patch: Partial<TextLinesDraft>) => void;
}> = (props) => {
    /* One line through the text or two: one box takes the other's tick. */
    const strike = (on: boolean) => {
        props.onLines({ strike: on });
        if (on && props.draft.double_strike !== false) props.onChange({ double_strike: false });
    };
    const doubleStrike = (on: boolean) => {
        props.onChange({ double_strike: on });
        if (on && props.lines.strike !== false) props.onLines({ strike: false });
    };
    return (
        <fieldset class="nge-font-dialog__slot">
            <legend class="nge-font-dialog__legend">{t('Effects and character spacing')}</legend>
            <LinesAndMarks
                id="nge-font-dialog"
                data-nge-command="APPLY_FORMATTING_PATCHES"
                underline={props.lines.underline}
                onUnderline={(underline) => props.onLines({ underline })}
                opened={props.opened.line}
                draft={props.draft}
                onChange={props.onChange}
            />
            <div class="nge-font-dialog__styles">
                <label class="nge-font-dialog__check">
                    <TriCheckbox
                        value={props.lines.strike}
                        data-nge-command="APPLY_FORMATTING_PATCHES"
                        data-nge-field="strike"
                        onValue={strike}
                    />
                    <span class="nge-font-dialog__check-label">{t('Strikethrough')}</span>
                </label>
                <label class="nge-font-dialog__check">
                    <TriCheckbox
                        value={props.draft.double_strike}
                        data-nge-command="APPLY_FORMATTING_PATCHES"
                        data-nge-field="double-strike"
                        onValue={doubleStrike}
                    />
                    <span class="nge-font-dialog__check-label">{t('Double strikethrough')}</span>
                </label>
                <label class="nge-font-dialog__check">
                    <TriCheckbox
                        value={props.draft.hidden === 'mixed' ? undefined : props.draft.hidden}
                        aria-describedby="nge-font-dialog-hidden-hint"
                        data-nge-command="APPLY_FORMATTING_PATCHES"
                        data-nge-field="hidden"
                        onValue={(hidden) => props.onChange({ hidden })}
                    />
                    <span class="nge-font-dialog__check-label">{t('Hidden')}</span>
                </label>
            </div>
            <p id="nge-font-dialog-hidden-hint" class="nge-form__hint nge-font-dialog__hint">
                {t(
                    'Hidden text stays in the document but is not shown, printed or copied. View > Hidden Text shows it on the page: select it there and clear this box to bring it back.',
                )}
            </p>
            <CharacterSpacing
                id="nge-font-dialog"
                data-nge-command="APPLY_FORMATTING_PATCHES"
                draft={props.draft}
                onChange={props.onChange}
            />
        </fieldset>
    );
};

/** Scale, spacing, position, kerning and ligatures; the style dialog (issue
 *  #917) has them too. */
export const CharacterSpacing: Component<{
    id: string;
    /** What the fields are sent with: a literal where the section is used,
     *  `tools/parity` reads it there. */
    'data-nge-command': 'APPLY_FORMATTING_PATCHES' | 'MODIFY_STYLE';
    draft: EffectsDraft;
    onChange: (patch: Partial<EffectsDraft>) => void;
    /** The words for a field that is left as it is, a choice of its own then.
     *  Without them such a field is empty (issue #1344). */
    unset?: string;
}> = (props) => (
    <>
        <div class="nge-font-dialog__offsets">
            <div class="nge-font-dialog__field">
                <label class="nge-form__label" for={`${props.id}-scale`}>
                    {t('Scale (%)')}
                </label>
                <NumberField
                    id={`${props.id}-scale`}
                    class="nge-form__input nge-font-dialog__size"
                    min={MIN_SCALE_PCT}
                    max={MAX_SCALE_PCT}
                    step="1"
                    /* The box is too narrow for the words. */
                    placeholder={props.unset && '—'}
                    title={props.unset}
                    value={props.draft.scale}
                    {...{ 'data-nge-command': props['data-nge-command'] }}
                    data-nge-field="scale"
                    onNumber={(scale) =>
                        props.onChange({
                            scale: props.unset !== undefined && Number.isNaN(scale) ? undefined : scale,
                        })
                    }
                />
            </div>
            <OffsetField
                id={`${props.id}-spacing`}
                {...{ 'data-nge-command': props['data-nge-command'] }}
                field="spacing"
                label={t('Spacing')}
                by={t('Spacing: by (pt)')}
                ways={{ normal: 'Normal', more: 'Expanded', less: 'Condensed' }}
                first={FIRST_SPACING_PT}
                unset={props.unset}
                value={props.draft.spacing}
                onChange={(spacing) => props.onChange({ spacing })}
            />
            <OffsetField
                id={`${props.id}-position`}
                {...{ 'data-nge-command': props['data-nge-command'] }}
                field="position"
                label={t('Position')}
                by={t('Position: by (pt)')}
                ways={{ normal: 'Normal', more: 'Raised', less: 'Lowered' }}
                first={FIRST_POSITION_PT}
                unset={props.unset}
                value={props.draft.position}
                onChange={(position) => props.onChange({ position })}
            />
        </div>
        <div class="nge-font-dialog__pair">
            <KerningField
                id={`${props.id}-kerning`}
                {...{ 'data-nge-command': props['data-nge-command'] }}
                value={props.draft.kerning}
                onChange={(kerning) => props.onChange({ kerning })}
            />
            <OpenSelect
                id={`${props.id}-ligatures`}
                label={t('Ligatures')}
                {...{ 'data-nge-command': props['data-nge-command'] }}
                field="ligatures"
                options={LIGATURES}
                unset={props.unset}
                value={props.draft.ligatures}
                onPick={(kinds) => props.onChange({ ligatures: kinds as LigatureChoice | undefined })}
            />
        </div>
    </>
);

/** "Kerning for fonts [ ] points and above". */
const KerningField: Component<{
    id: string;
    'data-nge-command': string;
    value: number | undefined;
    onChange: (value: number) => void;
}> = (props) => {
    const on = () => (props.value === undefined ? undefined : props.value !== 0);
    return (
        <div class="nge-font-dialog__field">
            <label class="nge-font-dialog__check nge-form__label">
                <TriCheckbox
                    value={on()}
                    {...{ 'data-nge-command': props['data-nge-command'] }}
                    data-nge-field="kerning"
                    onValue={(on) => props.onChange(on ? FIRST_KERNING_PT : 0)}
                />
                <span>{t('Kerning for fonts of')}</span>
            </label>
            <div class="nge-font-dialog__family">
                <NumberField
                    id={props.id}
                    class="nge-form__input nge-font-dialog__by"
                    min={FIRST_KERNING_PT}
                    max={MAX_KERNING_PT}
                    step="0.5"
                    disabled={on() === false}
                    value={on() ? props.value : undefined}
                    aria-label={t('Kerning from (pt)')}
                    {...{ 'data-nge-command': props['data-nge-command'] }}
                    data-nge-field="kerning-from"
                    onNumber={props.onChange}
                />
                <span aria-hidden="true">{t('points and above')}</span>
            </div>
        </div>
    );
};

/** "Expanded by 1 pt": which way, and how far when it is not normal. */
const OffsetField: Component<{
    id: string;
    'data-nge-command': string;
    field: string;
    label: string;
    /** The name of the box that says how far. */
    by: string;
    ways: Record<Way, string>;
    first: number;
    unset: string | undefined;
    value: Offset | undefined;
    onChange: (value: Offset | undefined) => void;
}> = (props) => {
    let waysEl: HTMLSelectElement | undefined;
    const far = () => (props.value && props.value.way !== 'normal' ? props.value : undefined);
    /* Empty: every way is a choice, the first of the list too. */
    createEffect(() => {
        if (props.value === undefined && !props.unset && waysEl) waysEl.selectedIndex = -1;
    });
    return (
        <div class="nge-font-dialog__field">
            <label class="nge-form__label" for={props.id}>
                {props.label}
            </label>
            <div class="nge-font-dialog__family">
                <select
                    ref={waysEl}
                    id={props.id}
                    class="nge-form__select"
                    {...{ 'data-nge-command': props['data-nge-command'] }}
                    data-nge-field={props.field}
                    onChange={(e) => {
                        const way = e.currentTarget.value as Way | '';
                        props.onChange(
                            way === '' ? undefined : withWay(props.value, way, props.first),
                        );
                    }}
                >
                    <Show when={props.unset}>
                        <option value="" selected={props.value === undefined}>
                            {props.unset}
                        </option>
                    </Show>
                    <For each={['normal', 'more', 'less'] as const}>
                        {(way) => (
                            <option value={way} selected={props.value?.way === way}>
                                {t(props.ways[way])}
                            </option>
                        )}
                    </For>
                </select>
                <Show when={far()}>
                    {(value) => (
                        <NumberField
                            class="nge-form__input nge-font-dialog__by"
                            min={0}
                            max={MAX_OFFSET_PT}
                            step="0.1"
                            value={value().by}
                            aria-label={props.by}
                            {...{ 'data-nge-command': props['data-nge-command'] }}
                            data-nge-field={`${props.field}-by`}
                            onNumber={(by) => props.onChange({ way: value().way, by })}
                        />
                    )}
                </Show>
            </div>
        </div>
    );
};
