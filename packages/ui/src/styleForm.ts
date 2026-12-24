/**
 * "Edit style" without its DOM (issue #1348): what its boxes open with, the
 * style as the engine tells it, and what of them goes out. What nobody changed
 * is not sent, so OK without a change writes nothing, and a value the style has
 * from the one it is based on stays that one's.
 *
 * A character style leaves most of the look to the paragraph its text is in:
 * an empty box, an undecided check mark (as in the Font dialog over text that
 * does not agree, `fontSlots.ts`).
 */
import {
    tEngine,
    type BridgeCellBorders,
    type BridgeSpanStylePatch,
    type BridgeStyleProperties,
    type BridgeTabStop,
    type Color,
    type FontSlot,
    type SlotFormatPatch,
    type StyleGalleryEntry,
    type StyleReport,
    type StyleSilence,
    type UnderlineStyle,
    type VerticalScript,
} from '@nge/core';
import { bordersChange, NO_BORDERS } from './borderDraft';
import {
    effectsPatch,
    effectsProblem,
    effectsSeed,
    NO_EFFECTS,
    type EffectsDraft,
} from './fontEffects';
import { sizeProblem, slotFormats, slotPatch, slotSeed, type SlotDraft } from './fontSlots';
import { t } from './language';
import { AUTOMATIC_COLOR, fromHex, toHex } from './pagePalette';
import { openForm, patchFrom, type NumberField, type ParagraphForm } from './paragraphForm';
import { stopsChange } from './tabStopForm';

/** The colour that goes by what is behind the text (issue #1070). */
export const AUTOMATIC = 'automatic';
/** Nothing behind the text, though the style beneath may have a colour there. */
export const NO_COLOR = 'none';

export interface StyleForm {
    name: string;
    latin: SlotDraft;
    complex_script: SlotDraft;
    /** `#rrggbb` or `AUTOMATIC`; `undefined`: the paragraph's. */
    color: string | undefined;
    /** What lies behind the text, `#rrggbb` or `NO_COLOR`; `undefined` here and
     *  below: the paragraph's (issue #1375). */
    behind: string | undefined;
    underline: UnderlineStyle | undefined;
    strike: boolean | undefined;
    caps: boolean | undefined;
    small_caps: boolean | undefined;
    script: VerticalScript | undefined;
    /** Of its Latin and of its complex-script text. */
    language: string | undefined;
    language_cs: string | undefined;
    effects: EffectsDraft;
    /** Absent for a character style. */
    paragraph: ParagraphForm | undefined;
    /** Those of its paragraphs, like the lines around them; a character style
     *  has none. */
    tab_stops: readonly BridgeTabStop[];
    borders: BridgeCellBorders;
    /** The id of the style it is based on; empty: on none. */
    based_on: string;
    /** The id of the style of the next paragraph; a character style has none. */
    next: string | undefined;
}

export function openStyle(style: StyleReport): StyleForm {
    const { attrs, silent, slot_formats } = style;
    const effects = effectsSeed(attrs, undefined);
    const said = <V>(of: keyof StyleSilence, value: V): V | undefined =>
        silent?.[of] ? undefined : value;
    return {
        name: tEngine(style.name),
        latin: slotSeed(slot_formats.latin),
        complex_script: slotSeed(slot_formats.complex_script),
        color: said('color', attrs.color_automatic ? AUTOMATIC : toHex(attrs.color)),
        behind: said('behind', attrs.bg_color ? toHex(attrs.bg_color) : NO_COLOR),
        underline: said('underline', attrs.underline),
        strike: said('strike', attrs.strike),
        caps: said('caps', attrs.caps),
        small_caps: said('small_caps', attrs.small_caps),
        script: said('script', attrs.script),
        language: said('language', attrs.language),
        language_cs: said('language_cs', style.language_cs),
        effects: {
            hidden: silent?.hidden ? 'mixed' : effects.hidden,
            scale: silent?.scale ? undefined : effects.scale,
            spacing: silent?.spacing ? undefined : effects.spacing,
            position: silent?.position ? undefined : effects.position,
            double_strike: silent?.double_strike ? undefined : effects.double_strike,
            line: silent?.underline_color ? undefined : effects.line,
            mark: silent?.emphasis ? undefined : effects.mark,
            kerning: silent?.kerning ? undefined : effects.kerning,
            ligatures: silent?.ligatures ? undefined : effects.ligatures,
        },
        paragraph: style.paragraph && openForm(style.paragraph),
        tab_stops: style.tab_stops,
        borders: style.borders ?? NO_BORDERS,
        based_on: style.based_on?.id ?? '',
        next: style.next?.id,
    };
}

/** The check boxes for the letters, in the order of Word's. */
export const LETTER_BOXES = [
    { box: 'strike', label: 'Strikethrough' },
    { box: 'double_strike', label: 'Double strikethrough' },
    { box: 'Superscript', label: 'Superscript' },
    { box: 'Subscript', label: 'Subscript' },
    { box: 'small_caps', label: 'Small caps' },
    { box: 'caps', label: 'All caps' },
] as const;
export type LetterBox = (typeof LETTER_BOXES)[number]['box'];

type Letters = Pick<StyleForm, 'strike' | 'caps' | 'small_caps' | 'script' | 'effects'>;

export const isTicked = (form: Letters, box: LetterBox): boolean | undefined =>
    box === 'Superscript' || box === 'Subscript'
        ? form.script && form.script === box
        : box === 'double_strike'
          ? form.effects.double_strike
          : form[box];

/** What a click on `box` says: raised and lowered are one value, one line goes
 *  through the text or two, and capitals are either all large or small ones
 *  too. */
export function tick(form: Letters, box: LetterBox, on: boolean): Partial<Letters> {
    switch (box) {
        case 'Superscript':
        case 'Subscript':
            return { script: on ? box : 'Normal' };
        case 'caps':
            return { caps: on, ...(on && form.small_caps ? { small_caps: false } : {}) };
        case 'small_caps':
            return { small_caps: on, ...(on && form.caps ? { caps: false } : {}) };
        case 'strike':
            return {
                strike: on,
                ...(on && form.effects.double_strike
                    ? { effects: { ...form.effects, double_strike: false } }
                    : {}),
            };
        case 'double_strike':
            return {
                effects: { ...form.effects, double_strike: on },
                ...(on && form.strike ? { strike: false } : {}),
            };
    }
}

/** A style to choose. */
type Choice = Pick<StyleGalleryEntry, 'id' | 'name'>;

/** The styles `style` can be based on: of its own kind, and neither itself nor
 *  one that is based on it. */
export const basesOf = (
    style: Pick<StyleReport, 'id' | 'heirs' | 'based_on'>,
    styles: readonly Choice[],
): Choice[] =>
    withNow(
        styles.filter(({ id }) => id !== style.id && !style.heirs.includes(id)),
        style.based_on,
    );

/** `styles`, with the one that is chosen `now` where the menu leaves it out. */
export const withNow = (styles: readonly Choice[], now: Choice | undefined): Choice[] =>
    now === undefined || styles.some(({ id }) => id === now.id) ? [...styles] : [now, ...styles];

/** What `now` says: a value taken back to "as in the paragraph" is the plain
 *  one, a style has no way to say nothing any more. */
function plain(was: EffectsDraft, now: EffectsDraft): EffectsDraft {
    const or = <K extends keyof EffectsDraft>(key: K): EffectsDraft[K] =>
        now[key] === undefined && was[key] !== undefined ? NO_EFFECTS[key] : now[key];
    return {
        ...now,
        scale: or('scale'),
        spacing: or('spacing'),
        position: or('position'),
        mark: or('mark'),
        ligatures: or('ligatures'),
    };
}

const NOTHING: BridgeSpanStylePatch = {
    bold: undefined,
    italic: undefined,
    underline: undefined,
    strike: undefined,
    font_size: undefined,
    color: undefined,
    bg_color: undefined,
    font_family: undefined,
    caps: undefined,
    small_caps: undefined,
};

const inSlot = (
    slot: FontSlot,
    set: SlotFormatPatch,
    nameOf: (font: string) => string,
): BridgeSpanStylePatch => ({
    ...NOTHING,
    bold: set.bold,
    italic: set.italic,
    font_size: set.fontSize,
    font_family: set.fontFamily === undefined ? undefined : nameOf(set.fontFamily),
    font_slot: slot,
});

/** `patch`, unless all it says is which script it is about. */
const said = (patch: BridgeSpanStylePatch | undefined): BridgeSpanStylePatch | undefined =>
    patch &&
    Object.entries(patch).some(([key, value]) => key !== 'font_slot' && value !== undefined)
        ? patch
        : undefined;

/** The box a refused value stands in: the end of its id. */
export type StyleBox =
    | 'name'
    | 'latin-size'
    | 'cs-size'
    | `paragraph-${NumberField}`
    | `tab-${number}-at`;

export type StyleAnswer =
    /** `undefined`: nothing was changed. */
    { properties: BridgeStyleProperties | undefined } | { error: string; box?: StyleBox };

/** The fonts picked, whose files the style needs. */
export function fontsPicked(opened: StyleForm, form: StyleForm): string[] {
    return (['latin', 'complex_script'] as const).flatMap(
        (key) => slotPatch(opened[key], form[key]).fontFamily ?? [],
    );
}

/** What OK sends: what differs from `opened`, all of it in one change. */
export function styleChange(
    opened: StyleForm,
    form: StyleForm,
    nameOf: (font: string) => string,
): StyleAnswer {
    const name = form.name.trim();
    if (name === '') return { error: t('Type a name for the style.'), box: 'name' };
    for (const [key, legend, box] of [
        ['latin', 'Latin text', 'latin-size'],
        ['complex_script', 'Complex scripts', 'cs-size'],
    ] as const) {
        const refused = sizeProblem(opened[key], form[key]);
        if (refused !== null) return { error: `${t(legend)}: ${refused}`, box };
    }
    const effects = plain(opened.effects, form.effects);
    const refused = effectsProblem(effects, opened.effects);
    if (refused !== null) return { error: refused };
    const paragraph =
        opened.paragraph && form.paragraph && patchFrom(opened.paragraph, form.paragraph, false);
    if (paragraph && 'error' in paragraph) {
        return { error: paragraph.error, box: `paragraph-${paragraph.field}` };
    }
    const tabs = stopsChange(opened.tab_stops, form.tab_stops);
    if ('error' in tabs) return { error: tabs.error, box: `tab-${tabs.row}-at` };
    const borders = bordersChange(opened.borders, form.borders);

    /* What is said once for all text stands with the first set. */
    const latin = slotPatch(opened.latin, form.latin);
    const complex = slotPatch(opened.complex_script, form.complex_script);
    const alike = slotFormats(latin, complex).every(([slot]) => slot === 'Both');
    const first = inSlot(alike ? 'Both' : 'Latin', latin, nameOf);
    const second = inSlot('ComplexScript', alike ? {} : complex, nameOf);
    const changed = effectsPatch(opened.effects, effects);
    const newly = <K extends keyof Letters | 'underline' | 'language' | 'language_cs'>(
        key: K,
    ): StyleForm[K] | undefined => (form[key] === opened[key] ? undefined : form[key]);
    /* A language goes to the text of its script, whichever patch says it: one
       patch says one. */
    const speaks = (language: string | undefined) => (language === undefined ? {} : { language });
    const picked = (key: 'color' | 'behind'): Color | undefined => {
        const color = form[key];
        if (color === undefined || color === opened[key]) return undefined;
        return color === AUTOMATIC || color === NO_COLOR ? AUTOMATIC_COLOR : fromHex(color);
    };
    const script = newly('script');
    const run_props = said({
        ...first,
        color: picked('color'),
        bg_color: picked('behind'),
        underline: newly('underline'),
        strike: newly('strike'),
        caps: newly('caps'),
        small_caps: newly('small_caps'),
        ...(script === undefined ? {} : { script }),
        ...(changed ? { effects: changed } : {}),
        ...speaks(newly('language')),
    });
    const complex_script = said({ ...second, ...speaks(newly('language_cs')) });
    const display_name = name === opened.name ? undefined : name;
    const settings = paragraph?.patch;
    const moved = form.based_on !== opened.based_on;
    const next = form.next === opened.next ? undefined : form.next;
    if (
        !run_props &&
        !complex_script &&
        !settings &&
        !tabs.stops &&
        !borders &&
        !moved &&
        next === undefined &&
        display_name === undefined
    ) {
        return { properties: undefined };
    }
    return {
        properties: {
            para_props: undefined,
            run_props,
            based_on: moved && form.based_on !== '' ? form.based_on : undefined,
            clear_based_on: moved && form.based_on === '' ? true : undefined,
            display_name,
            ...(next === undefined ? {} : { next }),
            ...(complex_script ? { complex_script } : {}),
            ...(settings ? { paragraph: settings } : {}),
            ...(tabs.stops ? { tab_stops: tabs.stops } : {}),
            ...(borders ? { borders } : {}),
        },
    };
}
