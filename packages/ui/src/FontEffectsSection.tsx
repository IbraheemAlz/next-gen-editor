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
                    data-nge-command="APPLY_FORMATTING"
                    data-nge-field="hidden"
                    onChange={(e) => props.onChange({ hidden: e.currentTarget.checked })}
                />
                <span class="nge-font-dialog__check-label">{t('Hidden')}</span>
            </label>
            <p id="nge-font-dialog-hidden-hint" class="nge-form__hint nge-font-dialog__hint">
                {t(
                    'Hidden text stays in the document but is not shown, printed or copied. To bring it back, select the text around it and clear this box.',
                )}
            </p>
            <div class="nge-font-dialog__offsets">
                <div class="nge-font-dialog__field">
                    <label class="nge-form__label" for="nge-font-dialog-scale">
                        {t('Scale (%)')}
                    </label>
                    <NumberField
                        id="nge-font-dialog-scale"
                        class="nge-form__input nge-font-dialog__size"
                        min={MIN_SCALE_PCT}
                        max={MAX_SCALE_PCT}
                        step="1"
                        value={props.draft.scale}
                        data-nge-command="APPLY_FORMATTING"
                        data-nge-field="scale"
                        onNumber={(scale) => props.onChange({ scale })}
                    />
                </div>
                <OffsetField
                    id="nge-font-dialog-spacing"
                    field="spacing"
                    label={t('Spacing')}
                    by={t('Spacing: by (pt)')}
                    ways={{ normal: 'Normal', more: 'Expanded', less: 'Condensed' }}
                    first={FIRST_SPACING_PT}
                    value={props.draft.spacing}
                    onChange={(spacing) => props.onChange({ spacing })}
                />
                <OffsetField
                    id="nge-font-dialog-position"
                    field="position"
                    label={t('Position')}
                    by={t('Position: by (pt)')}
                    ways={{ normal: 'Normal', more: 'Raised', less: 'Lowered' }}
                    first={FIRST_POSITION_PT}
                    value={props.draft.position}
                    onChange={(position) => props.onChange({ position })}
                />
            </div>
        </fieldset>
    );
};

/** "Expanded by 1 pt": which way, and how far when it is not normal. */
const OffsetField: Component<{
    id: string;
    field: string;
    label: string;
    /** The name of the number beside it. */
    by: string;
    ways: Record<Way, string>;
    first: number;
    value: Offset;
    onChange: (value: Offset) => void;
}> = (props) => (
    <div class="nge-font-dialog__field">
        <label class="nge-form__label" for={props.id}>
            {props.label}
        </label>
        <div class="nge-font-dialog__family">
            <select
                id={props.id}
                class="nge-form__select"
                data-nge-command="APPLY_FORMATTING"
                data-nge-field={props.field}
                onChange={(e) =>
                    props.onChange(
                        withWay(props.value, e.currentTarget.value as Way, props.first),
                    )
                }
            >
                <For each={['normal', 'more', 'less'] as const}>
                    {(way) => (
                        <option value={way} selected={props.value.way === way}>
                            {t(props.ways[way])}
                        </option>
                    )}
                </For>
            </select>
            <Show when={props.value.way !== 'normal'}>
                <NumberField
                    class="nge-form__input nge-font-dialog__by"
                    min={0}
                    max={MAX_OFFSET_PT}
                    step="0.1"
                    value={props.value.by}
                    aria-label={props.by}
                    data-nge-command="APPLY_FORMATTING"
                    data-nge-field={`${props.field}-by`}
                    onNumber={(by) => props.onChange({ ...props.value, by })}
                />
            </Show>
        </div>
    </div>
);
