/**
 * TabStopFields — the tab stops in "Edit style" (issue #1375): one row for each
 * with where it stands, how the text stands at it and what fills the gap in
 * front of it. Whoever opens it holds the stops; the rules are `tabStopForm.ts`.
 */
import { Index, Show, type Component } from 'solid-js';
import type { BridgeTabKind, BridgeTabLeader, BridgeTabStop } from '@nge/core';
import { Choice } from './FormFields';
import { t } from './language';
import { measureLabel } from './measure';
import { MeasureField } from './MeasureField';
import { INDENT_UNIT } from './paragraphForm';
import { MAX_TAB_PT, MAX_TAB_STOPS, withNewStop } from './tabStopForm';
import './ParagraphFields.css';
import './TabStopFields.css';

export interface TabStopFieldsProps {
    /** `<id>-<row>-at` is the box of a position. */
    id: string;
    stops: readonly BridgeTabStop[];
    onChange: (stops: BridgeTabStop[]) => void;
    /** What a box does not take was typed; it shows the old value again. */
    onRefused: (why: string) => void;
}

/** As the ruler calls them. */
const KINDS: readonly (readonly [BridgeTabKind, string])[] = [
    ['Left', 'Left'],
    ['Center', 'Center'],
    ['Right', 'Right'],
    ['Decimal', 'Decimal'],
    ['Bar', 'Bar'],
];
const LEADERS: readonly (readonly [BridgeTabLeader, string])[] = [
    ['None', 'None'],
    ['Dot', 'Dots'],
    ['Hyphen', 'Dashes'],
    ['Underscore', 'Line'],
    ['Heavy', 'Thick line'],
    ['MiddleDot', 'Dots at mid-height'],
];
const worded = <T extends string>(labels: readonly (readonly [T, string])[]) =>
    labels.map(([value, name]) => [value, t(name)] as const);

export const TabStopFields: Component<TabStopFieldsProps> = (props) => {
    const box = (row: number, part: 'at' | 'remove') => `${props.id}-${row}-${part}`;
    const addId = () => `${props.id}-add`;
    const focus = (id: string) => document.getElementById(id)?.focus();
    const set = (row: number, patch: Partial<BridgeTabStop>) =>
        props.onChange(props.stops.map((stop, i) => (i === row ? { ...stop, ...patch } : stop)));
    const add = (): void => {
        props.onChange(withNewStop(props.stops));
        focus(box(props.stops.length - 1, 'at'));
    };
    const remove = (row: number): void => {
        props.onChange(props.stops.filter((_, i) => i !== row));
        const last = props.stops.length - 1;
        focus(last < 0 ? addId() : box(Math.min(row, last), 'remove'));
    };
    return (
        <fieldset class="nge-paragraph__section" data-nge-field="tab-stops">
            <legend class="nge-form__label">{t('Tab stops')}</legend>
            <Show
                when={props.stops.length > 0}
                fallback={
                    <p class="nge-form__hint">
                        {t('None: the Tab key goes to the next automatic stop.')}
                    </p>
                }
            >
                {/* Each box says it by itself, with the number of its row. */}
                <div
                    class="nge-tab-stops__row nge-tab-stops__head nge-form__hint"
                    aria-hidden="true"
                >
                    <span>{t('Position')}</span>
                    <span>{t('Alignment')}</span>
                    <span>{t('Leader')}</span>
                </div>
                <div class="nge-tab-stops" role="list">
                    <Index each={props.stops}>
                        {(stop, row) => (
                            <div class="nge-tab-stops__row" role="listitem">
                                <span class="nge-form__inline">
                                    <MeasureField
                                        id={box(row, 'at')}
                                        label={t('Position of tab stop {n}', { n: row + 1 })}
                                        unit={INDENT_UNIT}
                                        min={-MAX_TAB_PT}
                                        max={MAX_TAB_PT}
                                        value={stop().position_pt}
                                        onCommit={(position_pt) => set(row, { position_pt })}
                                        onReject={() =>
                                            props.onRefused(
                                                t('Enter a position up to {max}.', {
                                                    max: measureLabel(MAX_TAB_PT, INDENT_UNIT),
                                                }),
                                            )
                                        }
                                    />
                                    <span class="nge-form__hint">{t(INDENT_UNIT)}</span>
                                </span>
                                <Choice
                                    label={t('Alignment of tab stop {n}', { n: row + 1 })}
                                    value={stop().kind}
                                    options={worded(KINDS)}
                                    onChange={(kind) => set(row, { kind })}
                                />
                                <Choice
                                    label={t('Leader of tab stop {n}', { n: row + 1 })}
                                    value={stop().leader ?? 'None'}
                                    options={worded(LEADERS)}
                                    onChange={(leader) => set(row, { leader })}
                                />
                                <button
                                    id={box(row, 'remove')}
                                    class="nge-btn nge-btn--sm"
                                    type="button"
                                    aria-label={t('Remove tab stop {n}', { n: row + 1 })}
                                    onClick={() => remove(row)}
                                >
                                    {t('Remove')}
                                </button>
                            </div>
                        )}
                    </Index>
                </div>
            </Show>
            <button
                id={addId()}
                class="nge-btn nge-btn--sm"
                type="button"
                data-nge-command="MODIFY_STYLE"
                disabled={props.stops.length >= MAX_TAB_STOPS}
                onClick={add}
            >
                {t('Add tab stop')}
            </button>
        </fieldset>
    );
};
