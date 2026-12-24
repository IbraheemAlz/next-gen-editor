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
    type BridgeSpanStylePatch,
    type BridgeStyleProperties,
    type FontSlot,
    type SlotFormatPatch,
    type StyleGalleryEntry,
    type StyleReport,
} from '@nge/core';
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

/** The colour that goes by what is behind the text (issue #1070). */
export const AUTOMATIC = 'automatic';

export interface StyleForm {
    name: string;
    latin: SlotDraft;
    complex_script: SlotDraft;
    /** `#rrggbb` or `AUTOMATIC`; `undefined`: the paragraph's. */
    color: string | undefined;
    effects: EffectsDraft;
    /** Absent for a character style. */
    paragraph: ParagraphForm | undefined;
    /** The id of the style it is based on; empty: on none. */
    based_on: string;
    /** The id of the style of the next paragraph; a character style has none. */
    next: string | undefined;
}

export function openStyle(style: StyleReport): StyleForm {
    const { attrs, silent, slot_formats } = style;
    const effects = effectsSeed(attrs, undefined);
    return {
        name: tEngine(style.name),
        latin: slotSeed(slot_formats.latin),
        complex_script: slotSeed(slot_formats.complex_script),
        color: silent?.color ? undefined : attrs.color_automatic ? AUTOMATIC : toHex(attrs.color),
        effects: {
            hidden: silent?.hidden ? 'mixed' : effects.hidden,
            scale: silent?.scale ? undefined : effects.scale,
            spacing: silent?.spacing ? undefined : effects.spacing,
            position: silent?.position ? undefined : effects.position,
        },
        paragraph: style.paragraph && openForm(style.paragraph),
        based_on: style.based_on?.id ?? '',
        next: style.next?.id,
    };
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
    const or = <K extends 'scale' | 'spacing' | 'position'>(key: K): EffectsDraft[K] =>
        now[key] === undefined && was[key] !== undefined ? NO_EFFECTS[key] : now[key];
    return { ...now, scale: or('scale'), spacing: or('spacing'), position: or('position') };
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
export type StyleBox = 'name' | 'latin-size' | 'cs-size' | `paragraph-${NumberField}`;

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

    /* The colour and the effects are for all text: they stand with the first
       set. */
    const latin = slotPatch(opened.latin, form.latin);
    const complex = slotPatch(opened.complex_script, form.complex_script);
    const alike = slotFormats(latin, complex).every(([slot]) => slot === 'Both');
    const first = inSlot(alike ? 'Both' : 'Latin', latin, nameOf);
    const second = alike ? undefined : inSlot('ComplexScript', complex, nameOf);
    const changed = effectsPatch(opened.effects, effects);
    const { color } = form;
    const run_props = said({
        ...first,
        color:
            color === undefined || color === opened.color
                ? undefined
                : color === AUTOMATIC
                  ? AUTOMATIC_COLOR
                  : fromHex(color),
        ...(changed ? { effects: changed } : {}),
    });
    const complex_script = said(second);
    const display_name = name === opened.name ? undefined : name;
    const settings = paragraph?.patch;
    const moved = form.based_on !== opened.based_on;
    const next = form.next === opened.next ? undefined : form.next;
    if (
        !run_props &&
        !complex_script &&
        !settings &&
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
        },
    };
}
