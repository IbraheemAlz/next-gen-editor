/**
 * paragraphForm — issue #1214: the Paragraph dialog as data. Pure, unit-tested;
 * `ParagraphFields.tsx` draws it.
 *
 * A field shows what all the paragraphs have in common; where they differ it is
 * EMPTY (a box half ticked). What is left as it opened sends nothing, and an
 * emptied box is an untouched one: it changes nothing. "Use the style's
 * settings" shows those instead; whatever then still says what the style says
 * goes back to it. Everything OK changes goes in ONE patch: one undo step.
 */
import type {
    Alignment,
    Direction,
    LineDistance,
    ParagraphPropertiesPatch,
    ParagraphSetting,
    ParagraphValues,
} from '@nge/core';
import { t } from './language';
import { measureText, PT_PER_INCH, typedLength, type MeasureUnit } from './measure';
import type { Mixed } from './tablePropertiesForm';
import { typedDecimal } from './typedNumber';

export type { Mixed };
/** What the first line does, seen from the others. */
export type Special = 'none' | 'first' | 'hanging';
export type LineKind = 'single' | 'one-and-half' | 'double' | 'at-least' | 'exactly' | 'multiple';
export type Flag = Mixed<'yes' | 'no'>;

export interface ParagraphForm {
    /** By the side of the page. */
    align: Mixed<Alignment>;
    direction: Mixed<Direction>;
    /** `0` = body text, else the level in the outline. */
    level: string;
    start: string;
    end: string;
    special: Mixed<Special>;
    by: string;
    before: string;
    after: string;
    line: Mixed<LineKind>;
    at: string;
    contextual: Flag;
    widows: Flag;
    keepNext: Flag;
    keepLines: Flag;
    breakBefore: Flag;
    noNumbers: Flag;
    noHyphens: Flag;
}

/** The boxes one types a number into. */
export type NumberField = 'start' | 'end' | 'by' | 'before' | 'after' | 'at';

/** Indents count in the ruler's unit. */
export const INDENT_UNIT: MeasureUnit = 'in';
const MAX_PT = 22 * PT_PER_INCH;
const MIN_LINE_PT = 0.7;
const MIN_LINES = 0.06;
const MAX_LINES = 132;

/** What the box beside a choice starts with, as in Word: half an inch, 12 pt,
 *  three lines. */
const FIRST_LINE = '0.5';
const LINE_START: Partial<Record<LineKind, string>> = {
    'at-least': '12',
    exactly: '12',
    multiple: '3',
};
const LINES: Partial<Record<LineKind, number>> = { single: 1, 'one-and-half': 1.5, double: 2 };

/** The unit behind the box beside "Line spacing", if it has one. */
export const lineUnit = (kind: Mixed<LineKind>): 'pt' | 'lines' | undefined =>
    kind === 'multiple' ? 'lines' : kind === 'at-least' || kind === 'exactly' ? 'pt' : undefined;

const flag = (v: boolean | undefined): Flag => (v === undefined ? '' : v ? 'yes' : 'no');
const inches = (pt: number | undefined) => (pt === undefined ? '' : measureText(pt, INDENT_UNIT));
const points = (pt: number | undefined) => (pt === undefined ? '' : measureText(pt, 'pt'));

function firstLine(pt: number | undefined): Pick<ParagraphForm, 'special' | 'by'> {
    if (pt === undefined) return { special: '', by: '' };
    if (pt === 0) return { special: 'none', by: '' };
    return { special: pt > 0 ? 'first' : 'hanging', by: inches(Math.abs(pt)) };
}

function lineOf(line: LineDistance | undefined): Pick<ParagraphForm, 'line' | 'at'> {
    if (line === undefined) return { line: '', at: '' };
    if (line.rule !== 'MULTIPLE') {
        return { line: line.rule === 'EXACTLY' ? 'exactly' : 'at-least', at: points(line.pt) };
    }
    for (const kind of ['single', 'one-and-half', 'double'] as const) {
        if (Math.abs(line.lines - (LINES[kind] ?? 0)) < 0.002) return { line: kind, at: '' };
    }
    return { line: 'multiple', at: String(Math.round(line.lines * 100) / 100) };
}

export function openForm(v: ParagraphValues): ParagraphForm {
    return {
        align: v.align ?? '',
        direction: v.direction ?? '',
        level: v.outline_level === undefined ? '' : String(v.outline_level),
        start: inches(v.start_pt),
        end: inches(v.end_pt),
        ...firstLine(v.first_line_pt),
        before: points(v.before_pt),
        after: points(v.after_pt),
        ...lineOf(v.line),
        contextual: flag(v.contextual_spacing),
        widows: flag(v.widow_control),
        keepNext: flag(v.keep_next),
        keepLines: flag(v.keep_lines),
        breakBefore: flag(v.page_break_before),
        noNumbers: flag(v.suppress_line_numbers),
        noHyphens: flag(v.suppress_hyphens),
    };
}

const turned = (align: Mixed<Alignment>): Mixed<Alignment> =>
    align === 'Left' ? 'Right' : align === 'Right' ? 'Left' : align;

/** The text reads the other way: what stood at its start still does, so it
 *  changes sides. */
export function withDirection(
    f: ParagraphForm,
    direction: Direction,
): Pick<ParagraphForm, 'direction' | 'align'> {
    const turns = f.direction !== '' && f.direction !== direction;
    return { direction, align: turns ? turned(f.align) : f.align };
}

export const withSpecial = (
    f: ParagraphForm,
    special: Special,
): Pick<ParagraphForm, 'special' | 'by'> => ({
    special,
    by: special === 'none' ? '' : f.by === '' ? FIRST_LINE : f.by,
});

/** A number beside "none" is a first line's. */
export const withBy = (f: ParagraphForm, by: string): Pick<ParagraphForm, 'special' | 'by'> => ({
    special: by !== '' && (f.special === 'none' || f.special === '') ? 'first' : f.special,
    by,
});

export const withLine = (
    f: ParagraphForm,
    line: LineKind,
): Pick<ParagraphForm, 'line' | 'at'> => ({
    line,
    at: lineUnit(line) === lineUnit(f.line) ? f.at : (LINE_START[line] ?? ''),
});

/** A number beside "Single" and its like is a multiple. */
export const withAt = (f: ParagraphForm, at: string): Pick<ParagraphForm, 'line' | 'at'> => ({
    line: at !== '' && lineUnit(f.line) === undefined ? 'multiple' : f.line,
    at,
});

/** What the paragraphs would show without settings of their own. The way they
 *  read is theirs: an Arabic paragraph does not turn around (clearing the
 *  formatting leaves it alone too). */
export function styleForm(style: ParagraphValues, now: ParagraphForm): ParagraphForm {
    const form = openForm(style);
    const { direction } = now;
    const sided = form.align === 'Left' || form.align === 'Right';
    if (sided && direction !== form.direction) {
        form.align = direction === '' || form.direction === '' ? '' : turned(form.align);
    }
    return { ...form, direction };
}

/** What a message calls the box it is about. */
const BOX: Readonly<Record<NumberField, string>> = {
    start: 'Before text',
    end: 'After text',
    by: 'By',
    before: 'Before',
    after: 'After',
    at: 'Line spacing',
};

/** What a box holds, in points or lines, or why it holds nothing usable. */
type Typed = number | { error: string; field: NumberField };

function typed(field: NumberField, raw: string, min: number, unit: MeasureUnit): Typed {
    const value = typedLength(raw, unit);
    if (value >= min - 0.001 && value <= MAX_PT + 0.001) return value;
    const [least, most] = [measureText(min, unit), measureText(MAX_PT, unit)];
    const range = { what: t(BOX[field]), min: least, max: most };
    return {
        field,
        error: t(
            unit === 'in'
                ? '{what}: type a number from {min} to {max} inches.'
                : '{what}: type a number from {min} to {max} pt.',
            range,
        ),
    };
}

function typedLines(raw: string): Typed {
    const lines = typedDecimal(raw);
    if (lines >= MIN_LINES && lines <= MAX_LINES) return lines;
    const range = { what: t(BOX.at), min: MIN_LINES, max: MAX_LINES };
    return { field: 'at', error: t('{what}: type a number from {min} to {max} lines.', range) };
}

/** Every setting but the direction (see [`styleForm`]), and what of the form
 *  says it. */
const SETTINGS: readonly (readonly [ParagraphSetting, ...(keyof ParagraphForm)[]])[] = [
    ['Align', 'align'],
    ['OutlineLevel', 'level'],
    ['StartIndent', 'start'],
    ['EndIndent', 'end'],
    ['FirstLine', 'special', 'by'],
    ['SpaceBefore', 'before'],
    ['SpaceAfter', 'after'],
    ['LineDistance', 'line', 'at'],
    ['ContextualSpacing', 'contextual'],
    ['WidowControl', 'widows'],
    ['KeepNext', 'keepNext'],
    ['KeepLines', 'keepLines'],
    ['PageBreakBefore', 'breakBefore'],
    ['SuppressLineNumbers', 'noNumbers'],
    ['SuppressHyphens', 'noHyphens'],
];

export type Answer =
    | { patch: ParagraphPropertiesPatch | undefined }
    | { error: string; field: NumberField };

/**
 * What OK sends: what differs from `opened`, `undefined` when nothing does.
 * `fromStyle`: `opened` is the style's ([`styleForm`]), so what does not differ
 * goes back to the style.
 */
export function patchFrom(opened: ParagraphForm, form: ParagraphForm, fromStyle: boolean): Answer {
    const set: ParagraphValues = {};
    const changed = (...keys: (keyof ParagraphForm)[]) => keys.some((k) => form[k] !== opened[k]);
    let wrong: { error: string; field: NumberField } | undefined;
    /** The box's number, if it was edited and not emptied. */
    const box = (field: NumberField, min: number, unit: MeasureUnit): number | undefined => {
        if (wrong || !changed(field) || form[field].trim() === '') return undefined;
        const value = typed(field, form[field], min, unit);
        if (typeof value === 'number') return value;
        wrong = value;
        return undefined;
    };
    const measure = (key: 'start_pt' | 'end_pt' | 'before_pt' | 'after_pt', value?: number) => {
        if (value !== undefined) set[key] = value;
    };

    if (changed('direction') && form.direction !== '') set.direction = form.direction;
    /* With a new direction the side goes along: every paragraph ends where the
       dialog shows it, whichever way it read before. */
    if (changed('align', 'direction') && form.align !== '') set.align = form.align;
    if (changed('level') && form.level !== '') set.outline_level = Number(form.level);
    measure('start_pt', box('start', -MAX_PT, INDENT_UNIT));
    measure('end_pt', box('end', -MAX_PT, INDENT_UNIT));

    if (form.special === 'none' && changed('special')) {
        set.first_line_pt = 0;
    } else if (!wrong && changed('special', 'by') && (changed('special') || form.by.trim() !== '')) {
        const by = typed('by', form.by, 0, INDENT_UNIT);
        if (typeof by === 'number') set.first_line_pt = form.special === 'hanging' ? -by : by;
        else wrong = by;
    }
    measure('before_pt', box('before', 0, 'pt'));
    measure('after_pt', box('after', 0, 'pt'));

    const unit = lineUnit(form.line);
    if (unit === undefined) {
        const lines = form.line === '' ? undefined : LINES[form.line];
        if (changed('line') && lines !== undefined) set.line = { rule: 'MULTIPLE', lines };
    } else if (!wrong && changed('line', 'at') && (changed('line') || form.at.trim() !== '')) {
        const at = unit === 'lines' ? typedLines(form.at) : typed('at', form.at, MIN_LINE_PT, 'pt');
        if (typeof at !== 'number') wrong = at;
        else if (unit === 'lines') set.line = { rule: 'MULTIPLE', lines: at };
        else set.line = { rule: form.line === 'exactly' ? 'EXACTLY' : 'AT_LEAST', pt: at };
    }

    const said = (key: keyof ParagraphForm) =>
        changed(key) && form[key] !== '' ? form[key] === 'yes' : undefined;
    const switches = {
        contextual_spacing: said('contextual'),
        widow_control: said('widows'),
        keep_next: said('keepNext'),
        keep_lines: said('keepLines'),
        page_break_before: said('breakBefore'),
        suppress_line_numbers: said('noNumbers'),
        suppress_hyphens: said('noHyphens'),
    };
    for (const [key, on] of Object.entries(switches)) {
        if (on !== undefined) set[key as keyof typeof switches] = on;
    }

    if (wrong) return wrong;
    const from_style = fromStyle
        ? SETTINGS.filter(([, ...keys]) => !changed(...keys)).map(([setting]) => setting)
        : [];
    const empty = from_style.length === 0 && Object.keys(set).length === 0;
    return { patch: empty ? undefined : { set, from_style } };
}
