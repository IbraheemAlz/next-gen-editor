/**
 * ParagraphFields — what the Paragraph dialog asks (issue #1214), for
 * paragraphs and for a style alike: whoever opens it holds the form. What the
 * boxes mean is the pure `paragraphForm.ts`.
 *
 * One page in the parts of Word for the web (24 December 2026: General,
 * Indentation, Spacing, Pagination). Its dialog has no direction, outline level,
 * line numbers or hyphens; desktop Word has these.
 */
import { For, type Component, type ParentComponent } from 'solid-js';
import type { Alignment, Direction } from '@nge/core';
import { Choice, Flag, NumberBox } from './FormFields';
import { t } from './language';
import {
    INDENT_UNIT,
    lineUnit,
    withAt,
    withBy,
    withDirection,
    withLine,
    withSpecial,
    type LineKind,
    type ParagraphForm,
    type Special,
} from './paragraphForm';
import './ParagraphFields.css';

export interface ParagraphFieldsProps {
    /** `<id>-<field>` is the box of a number. */
    id: string;
    form: ParagraphForm;
    onChange: (change: Partial<ParagraphForm>) => void;
}

type Labels<T extends string> = readonly (readonly [T, string])[];

/** The last three draw Arabic letters out (Kashida), each more than the one in
 *  front of it (issue #1271). */
const ALIGNMENTS: Labels<Alignment> = [
    ['Left', 'Left'],
    ['Center', 'Centered'],
    ['Right', 'Right'],
    ['Justify', 'Justified'],
    ['Distribute', 'Distributed'],
    ['LowKashida', 'Justify Low'],
    ['MediumKashida', 'Justify Medium'],
    ['HighKashida', 'Justify High'],
];
const DIRECTIONS: Labels<Direction> = [
    ['Ltr', 'Left to right'],
    ['Rtl', 'Right to left'],
];
const SPECIALS: Labels<Special> = [
    ['none', '(none)'],
    ['first', 'First line'],
    ['hanging', 'Hanging'],
];
const LINE_KINDS: Labels<LineKind> = [
    ['single', 'Single'],
    ['one-and-half', '1.5 lines'],
    ['double', 'Double'],
    ['at-least', 'At least'],
    ['exactly', 'Exactly'],
    ['multiple', 'Multiple'],
];
type FlagField =
    | 'contextual'
    | 'keepNext'
    | 'widows'
    | 'keepLines'
    | 'breakBefore'
    | 'noNumbers'
    | 'noHyphens';
const SPACING: Labels<FlagField> = [
    ['contextual', "Don't add space between paragraphs of the same style"],
];
const PAGINATION: Labels<FlagField> = [
    ['keepNext', 'Keep with next'],
    ['widows', 'Widow/Orphan control'],
    ['keepLines', 'Keep lines together'],
    ['breakBefore', 'Page break before'],
];
const EXCEPTIONS: Labels<FlagField> = [
    ['noNumbers', 'Suppress line numbers'],
    ['noHyphens', "Don't hyphenate"],
];

const worded = <T extends string>(labels: Labels<T>): Labels<T> =>
    labels.map(([value, name]) => [value, t(name)] as const);

const levels = (): Labels<string> =>
    Array.from({ length: 10 }, (_, n) => [
        String(n),
        n === 0 ? t('Body text') : t('Level {n}', { n }),
    ]);

const Section: ParentComponent<{ name: string }> = (props) => (
    <fieldset class="nge-paragraph__section">
        <legend class="nge-form__label">{props.name}</legend>
        <div class="nge-paragraph__fields">{props.children}</div>
    </fieldset>
);

const Field: ParentComponent<{ name: string }> = (props) => (
    <div class="nge-paragraph__field">
        <span aria-hidden="true">{props.name}</span>
        {props.children}
    </div>
);

export const ParagraphFields: Component<ParagraphFieldsProps> = (props) => {
    const set = (change: Partial<ParagraphForm>) => props.onChange(change);
    const Flags: Component<{ of: Labels<FlagField> }> = (p) => (
        <For each={p.of}>
            {([field, name]) => (
                <Flag
                    label={t(name)}
                    value={props.form[field]}
                    onChange={(on) => set({ [field]: on })}
                />
            )}
        </For>
    );
    return (
        <>
            <Section name={t('General')}>
                <Field name={t('Alignment')}>
                    <Choice
                        autofocus
                        label={t('Alignment')}
                        value={props.form.align}
                        options={worded(ALIGNMENTS)}
                        onChange={(align) => set({ align })}
                    />
                </Field>
                <Field name={t('Direction')}>
                    <Choice
                        label={t('Direction')}
                        value={props.form.direction}
                        options={worded(DIRECTIONS)}
                        onChange={(way) => set(withDirection(props.form, way))}
                    />
                </Field>
                <Field name={t('Outline level')}>
                    <Choice
                        label={t('Outline level')}
                        value={props.form.level}
                        options={levels()}
                        onChange={(level) => set({ level })}
                    />
                </Field>
            </Section>
            <Section name={t('Indentation')}>
                <Field name={t('Before text')}>
                    <NumberBox
                        id={`${props.id}-start`}
                        label={t('Before text')}
                        unit={INDENT_UNIT}
                        value={props.form.start}
                        onInput={(start) => set({ start })}
                    />
                </Field>
                <Field name={t('After text')}>
                    <NumberBox
                        id={`${props.id}-end`}
                        label={t('After text')}
                        unit={INDENT_UNIT}
                        value={props.form.end}
                        onInput={(end) => set({ end })}
                    />
                </Field>
                <Field name={t('Special')}>
                    <Choice
                        label={t('Special')}
                        value={props.form.special}
                        options={worded(SPECIALS)}
                        onChange={(special) => set(withSpecial(props.form, special))}
                    />
                </Field>
                <Field name={t('By')}>
                    <NumberBox
                        id={`${props.id}-by`}
                        label={t('By')}
                        unit={INDENT_UNIT}
                        value={props.form.by}
                        onInput={(by) => set(withBy(props.form, by))}
                    />
                </Field>
            </Section>
            <Section name={t('Spacing')}>
                <Field name={t('Before')}>
                    <NumberBox
                        id={`${props.id}-before`}
                        label={t('Before')}
                        unit="pt"
                        value={props.form.before}
                        onInput={(before) => set({ before })}
                    />
                </Field>
                <Field name={t('After')}>
                    <NumberBox
                        id={`${props.id}-after`}
                        label={t('After')}
                        unit="pt"
                        value={props.form.after}
                        onInput={(after) => set({ after })}
                    />
                </Field>
                <Field name={t('Line spacing')}>
                    <Choice
                        label={t('Line spacing')}
                        value={props.form.line}
                        options={worded(LINE_KINDS)}
                        onChange={(line) => set(withLine(props.form, line))}
                    />
                </Field>
                <Field name={t('At')}>
                    <NumberBox
                        id={`${props.id}-at`}
                        label={t('At')}
                        unit={lineUnit(props.form.line) ?? 'lines'}
                        value={props.form.at}
                        onInput={(at) => set(withAt(props.form, at))}
                    />
                </Field>
                <div class="nge-paragraph__wide">
                    <Flags of={SPACING} />
                </div>
            </Section>
            <Section name={t('Pagination')}>
                <Flags of={PAGINATION} />
            </Section>
            <Section name={t('Formatting exceptions')}>
                <Flags of={EXCEPTIONS} />
            </Section>
        </>
    );
};
