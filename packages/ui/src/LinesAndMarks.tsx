/**
 * LinesAndMarks — what Word's Font dialog has under "All text": the line under
 * the letters, its colour, and the emphasis mark on each of them (issues
 * #1208 / #912). The style dialog has them too.
 */
import type { Component } from 'solid-js';
import type { EmphasisMark, UnderlineStyle } from '@nge/core';
import { AUTOMATIC_LINE, type EffectsDraft } from './fontEffects';
import { t } from './language';
import { EMPHASIS_MARKS, UNDERLINE_STYLES } from './letterLooks';
import { OpenSelect } from './OpenSelect';
import { Swatches, TEXT_SWATCHES } from './Swatches';
import './FontDialog.css';

const LINES = [{ value: 'None', label: 'None' }, ...UNDERLINE_STYLES];

export const LinesAndMarks: Component<{
    id: string;
    /** A literal where the section is used, `tools/parity` reads it there. */
    'data-nge-command': 'APPLY_FORMATTING_PATCHES' | 'MODIFY_STYLE';
    underline: UnderlineStyle | undefined;
    onUnderline: (line: UnderlineStyle | undefined) => void;
    /** The colour the dialog opened with. */
    opened: string | undefined;
    draft: EffectsDraft;
    onChange: (patch: Partial<EffectsDraft>) => void;
    /** The words for a field that is left as it is (`OpenSelect`). */
    unset?: string | undefined;
}> = (props) => (
    <>
        <div class="nge-font-dialog__pair">
            <OpenSelect
                id={`${props.id}-underline`}
                label={t('Underline')}
                {...{ 'data-nge-command': props['data-nge-command'] }}
                field="underline"
                options={LINES}
                unset={props.unset}
                value={props.underline}
                onPick={(line) => props.onUnderline(line as UnderlineStyle | undefined)}
            />
            <OpenSelect
                id={`${props.id}-mark`}
                label={t('Emphasis mark')}
                {...{ 'data-nge-command': props['data-nge-command'] }}
                field="emphasis"
                options={EMPHASIS_MARKS}
                unset={props.unset}
                value={props.draft.mark}
                onPick={(mark) => props.onChange({ mark: mark as EmphasisMark | undefined })}
            />
        </div>
        {/* A colour is for a line, and said with it. */}
        <Swatches
            id={`${props.id}-line-color`}
            label={t('Underline colour')}
            {...{ 'data-nge-command': props['data-nge-command'] }}
            none={{ value: AUTOMATIC_LINE, label: t('Automatic') }}
            colors={TEXT_SWATCHES}
            opened={props.opened}
            value={props.draft.line}
            disabled={
                props.underline === 'None' || (!!props.unset && props.underline === undefined)
            }
            onPick={(line) => props.onChange({ line })}
        />
    </>
);
