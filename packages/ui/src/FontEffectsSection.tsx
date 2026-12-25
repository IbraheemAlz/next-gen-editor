/**
 * FontEffectsSection — the Font dialog's "Effects" and "Character spacing"
 * parts (issues #857 / #855): the Hidden box, and Word's "Advanced" page as
 * far as the engine lays it out (scale, spacing, position). They apply to
 * text of every script, unlike the dialog's two slot sections. Kerning and
 * emphasis marks are kept in the file but not laid out yet, so the dialog
 * does not offer them.
 */
import { createEffect, For, Show, type Component } from 'solid-js';
import {
    FIRST_POSITION_PT,
    FIRST_SPACING_PT,
    MAX_OFFSET_PT,
    MAX_SCALE_PCT,
    MIN_SCALE_PCT,
    withWay,
    type EffectsDraft,
    type Offset,
    type Way,
} from './fontEffects';
import { t } from './language';
import { NumberField } from './NumberField';
import './FontDialog.css';

export const FontEffectsSection: Component<{
    draft: EffectsDraft;
    onChange: (patch: Partial<EffectsDraft>) => void;
}> = (props) => {
    let hiddenEl: HTMLInputElement | undefined;
    createEffect(() => {
        const { hidden } = props.draft;
        if (!hiddenEl) return;
        hiddenEl.indeterminate = hidden === 'mixed';
        hiddenEl.checked = hidden === true;
    });
    return (
        <fieldset class="nge-font-dialog__slot">
            <legend class="nge-font-dialog__legend">{t('Effects and character spacing')}</legend>
            <label class="nge-font-dialog__check">
                <input
                    ref={hiddenEl}
                    type="checkbox"
                    aria-describedby="nge-font-dialog-hidden-hint"
                    data-nge-command="APPLY_FORMATTING_PATCHES"
                    data-nge-field="hidden"
                    onChange={(e) => props.onChange({ hidden: e.currentTarget.checked })}
                />
                <span class="nge-font-dialog__check-label">{t('Hidden')}</span>
            </label>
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

/** Scale, spacing and position; the style dialog (issue #917) has them too. */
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
);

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
