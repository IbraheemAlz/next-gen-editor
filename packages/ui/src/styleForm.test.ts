import { describe, expect, it } from 'vitest';
import type { BridgeSlotFormat, StyleReport } from '@nge/core';
import { NO_EFFECTS } from './fontEffects';
import {
    AUTOMATIC,
    basesOf,
    fontsPicked,
    isTicked,
    LETTER_BOXES,
    NO_COLOR,
    openStyle,
    styleChange,
    tick,
    type LetterBox,
    type StyleForm,
} from './styleForm';

const slot = (font_size: number, bold: boolean): BridgeSlotFormat =>
    ({ font_family: 'liberation', font_size, bold, italic: false }) as BridgeSlotFormat;

/** A heading: 16 and 18 pt, blue on yellow, in small capitals over two lines,
 *  letters 1 pt apart, 12 pt above, centred. */
const heading = {
    id: 'Heading1',
    name: 'Heading 1',
    own: false,
    attrs: {
        color: { r: 0x2f, g: 0x54, b: 0x96, a: 255 },
        color_automatic: false,
        bg_color: { r: 255, g: 255, b: 0, a: 255 },
        underline: 'Double',
        strike: false,
        caps: false,
        small_caps: true,
        script: 'Normal',
        language: 'en-US',
        effects: { hidden: false, spacing_pt: 1, scale_pct: 100, position_pt: 0 },
    },
    slot_formats: { latin: slot(16, true), complex_script: slot(18, false) },
    font_latin: 'Liberation Sans',
    font_cs: 'Liberation Sans',
    language_cs: 'ar-SA',
    based_on: { id: 'Normal', name: 'Normal' },
    next: { id: 'Heading1', name: 'Heading 1' },
    heirs: ['Chapter'],
    paragraph: {
        align: 'Center',
        direction: 'Ltr',
        outline_level: 1,
        start_pt: 0,
        end_pt: 0,
        first_line_pt: 0,
        before_pt: 12,
        after_pt: 0,
        line: { rule: 'MULTIPLE', lines: 1 },
        keep_next: true,
    },
    tab_stops: [{ position_pt: 468, kind: 'Right', leader: 'Dot' }],
    borders: { bottom: { style: 'Single', size_eighth_pt: 8, space_pt: 1, shadow: false } },
} as unknown as StyleReport;

/** A character style that says "bold" and nothing else. */
const strong = {
    ...heading,
    id: 'Strong',
    name: 'Strong',
    slot_formats: {
        latin: {
            ...slot(11, true),
            mixed: { font_family: true, font_size: true, bold: false, italic: true },
        },
        complex_script: {
            ...slot(11, true),
            mixed: { font_family: true, font_size: true, bold: false, italic: true },
        },
    },
    paragraph: undefined,
    tab_stops: [],
    borders: undefined,
    based_on: undefined,
    next: undefined,
    heirs: [],
    silent: {
        color: true,
        hidden: true,
        spacing: true,
        scale: true,
        position: true,
        underline: true,
        strike: true,
        caps: true,
        small_caps: true,
        script: true,
        behind: true,
        double_strike: true,
        underline_color: true,
        emphasis: true,
        kerning: true,
        ligatures: true,
        language: true,
        language_cs: false,
    },
} as unknown as StyleReport;

const change = (style: StyleReport, patch: Partial<StyleForm> = {}) => {
    const opened = openStyle(style);
    return styleChange(opened, { ...opened, ...patch }, (font) => `the font ${font}`);
};
const sent = (style: StyleReport, patch: Partial<StyleForm>) => {
    const answer = change(style, patch);
    if ('error' in answer || !answer.properties) throw new Error(JSON.stringify(answer));
    /* What stays as it is, left out. */
    return JSON.parse(JSON.stringify(answer.properties)) as Record<string, unknown>;
};
const refused = (style: StyleReport, patch: Partial<StyleForm>) => {
    const answer = change(style, patch);
    return 'error' in answer ? [answer.error, answer.box] : answer;
};

describe('the boxes of "Edit style" (issue #1348)', () => {
    it('open with what the style has', () => {
        const form = openStyle(heading);
        expect(form.name).toBe('Heading 1');
        expect([form.latin.size, form.latin.bold]).toEqual([16, true]);
        expect([form.complex_script.size, form.complex_script.bold]).toEqual([18, false]);
        expect(form.color).toBe('#2f5496');
        expect(form.effects).toEqual({ ...NO_EFFECTS, spacing: { way: 'more', by: 1 } });
        expect(form.paragraph).toMatchObject({ align: 'Center', before: '12', keepNext: 'yes' });
        const plain = { ...heading, attrs: { ...heading.attrs, color_automatic: true } };
        expect(openStyle(plain).color).toBe(AUTOMATIC);
    });

    it('are empty where a character style leaves it to the paragraph', () => {
        const form = openStyle(strong);
        expect(form.latin).toMatchObject({ size: undefined, family: undefined, bold: true });
        expect(form.latin.italic).toBeUndefined();
        expect(form.color).toBeUndefined();
        expect(form.effects.hidden).toBe('mixed');
        expect(form.effects.scale).toBeUndefined();
        expect(form.paragraph).toBeUndefined();
    });

    it('send nothing when nothing was changed', () => {
        for (const style of [heading, strong]) {
            expect(change(style)).toEqual({ properties: undefined });
            expect(change(style, { name: ` ${style.name} ` })).toEqual({ properties: undefined });
        }
    });

    it('send what was changed, in one piece', () => {
        const { latin, complex_script, effects, paragraph } = openStyle(heading);
        expect(sent(heading, { complex_script: { ...complex_script, size: 22 } })).toEqual({
            complex_script: { font_size: 22, font_slot: 'ComplexScript' },
        });
        expect(
            sent(heading, {
                name: 'Chapter',
                latin: { ...latin, size: 20 },
                complex_script: { ...complex_script, bold: true },
                color: AUTOMATIC,
                effects: { ...effects, hidden: true },
                paragraph: { ...paragraph!, after: '6' },
            }),
        ).toEqual({
            display_name: 'Chapter',
            run_props: {
                font_size: 20,
                color: { r: 0, g: 0, b: 0, a: 0 },
                effects: { hidden: true },
                font_slot: 'Latin',
            },
            complex_script: { bold: true, font_slot: 'ComplexScript' },
            paragraph: { set: { after_pt: 6 }, from_style: [] },
        });
        expect(sent(heading, { color: '#ff0000' })).toEqual({
            run_props: { color: { r: 255, g: 0, b: 0, a: 255 }, font_slot: 'Both' },
        });
    });

    /** Which of the boxes for the letters are ticked. */
    const ticks = (form: StyleForm): (boolean | undefined)[] =>
        LETTER_BOXES.map(({ box }) => isTicked(form, box));

    it('say lines, capitals, height and the colour behind (issue #1375)', () => {
        const form = openStyle(heading);
        expect([form.behind, form.underline]).toEqual(['#ffff00', 'Double']);
        expect(ticks(form)).toEqual([false, false, false, false, true, false]);
        const bare = { ...heading, attrs: { ...heading.attrs, bg_color: undefined } };
        expect(openStyle(bare as StyleReport).behind).toBe(NO_COLOR);
        /* A character style that says nothing of them. */
        const silent = openStyle(strong);
        expect([silent.behind, silent.underline]).toEqual([undefined, undefined]);
        expect(ticks(silent)).toEqual(Array(6).fill(undefined));

        const click = (style: StyleReport, box: LetterBox, on: boolean) =>
            sent(style, tick(openStyle(style), box, on));
        const only = (said: object) => ({ run_props: { ...said, font_slot: 'Both' } });
        expect(click(heading, 'caps', true)).toEqual(only({ caps: true, small_caps: false }));
        expect(click(heading, 'small_caps', false)).toEqual(only({ small_caps: false }));
        expect(click(heading, 'Superscript', true)).toEqual(only({ script: 'Superscript' }));
        /* What the paragraph has stays the paragraph's. */
        expect(click(strong, 'caps', true)).toEqual(only({ caps: true }));
        expect(click(strong, 'Subscript', false)).toEqual(only({ script: 'Normal' }));
        expect(click(strong, 'strike', false)).toEqual(only({ strike: false }));
        const raised = { ...form, ...tick(form, 'Superscript', true) };
        expect(ticks({ ...raised, ...tick(raised, 'Subscript', true) })).toEqual([
            false, false, false, true, true, false,
        ]);
        /* One line goes through the text or two (issue #1208). */
        const twice = { effects: { double_strike: true } };
        expect(click(heading, 'double_strike', true)).toEqual(only(twice));
        const struck = { ...heading, attrs: { ...heading.attrs, strike: true } } as StyleReport;
        expect(click(struck, 'double_strike', true)).toEqual(only({ strike: false, ...twice }));
        const once = { ...form, ...tick(form, 'double_strike', true) };
        expect(ticks({ ...once, ...tick(once, 'strike', true) }).slice(0, 2)).toEqual([true, false]);

        expect(sent(heading, { behind: NO_COLOR, underline: 'None' })).toEqual(
            only({ bg_color: { r: 0, g: 0, b: 0, a: 0 }, underline: 'None' }),
        );
        expect(sent(strong, { behind: '#00ff00', underline: 'Wavy' })).toEqual(
            only({ bg_color: { r: 0, g: 255, b: 0, a: 255 }, underline: 'Wavy' }),
        );
    });

    /* Issues #1208 / #912. */
    it('say the colour of the line, marks, kerning and ligatures', () => {
        const { effects } = openStyle(heading);
        expect(effects).toMatchObject({ line: 'automatic', mark: 'None', kerning: 0 });
        const none = openStyle(strong).effects;
        expect([none.line, none.mark, none.kerning, none.ligatures]).toEqual(
            Array(4).fill(undefined),
        );
        const marked = { effects: { ...effects, mark: 'Dot', kerning: 8 } as const };
        expect(sent(heading, marked)).toEqual({
            run_props: { effects: { emphasis: 'Dot', kerning_from_pt: 8 }, font_slot: 'Both' },
        });
        expect(sent(strong, { effects: { ...none, mark: 'None' } })).toEqual({
            run_props: { effects: { emphasis: 'None' }, font_slot: 'Both' },
        });
        expect(refused(heading, { effects: { ...effects, kerning: 0.2 } })).toEqual([
            expect.stringContaining('Kerning'),
            undefined,
        ]);
    });

    it('say the language of each set by itself (issue #1375)', () => {
        const { complex_script } = openStyle(heading);
        const [en, eg] = ['en-GB', 'ar-EG'];
        expect(sent(heading, { language: en })).toEqual({
            run_props: { language: en, font_slot: 'Both' },
        });
        expect(sent(heading, { language_cs: eg })).toEqual({
            complex_script: { language: eg, font_slot: 'ComplexScript' },
        });
        /* Beside a size of one set, and of both. */
        const set = { ...complex_script, size: 20 };
        expect(sent(heading, { language: en, language_cs: eg, complex_script: set })).toEqual({
            run_props: { language: en, font_slot: 'Latin' },
            complex_script: { language: eg, font_size: 20, font_slot: 'ComplexScript' },
        });
        /* A character style may leave either to the paragraph. */
        const form = openStyle(strong);
        expect([form.language, form.language_cs]).toEqual([undefined, 'ar-SA']);
        expect(sent(strong, { language: en })).toEqual({
            run_props: { language: en, font_slot: 'Both' },
        });
    });

    it('say the tab stops there are to be, or which of them cannot stay (issue #1375)', () => {
        const [right] = openStyle(heading).tab_stops;
        const left = { position_pt: 72, kind: 'Left', leader: 'None' } as const;
        expect(sent(heading, { tab_stops: [right!, left] })).toEqual({ tab_stops: [left, right] });
        expect(sent(heading, { tab_stops: [] })).toEqual({ tab_stops: [] });
        expect(openStyle(strong).tab_stops).toEqual([]);
        expect(refused(heading, { tab_stops: [left, right!, left] })).toEqual([
            'Two tab stops are at the same position.',
            'tab-2-at',
        ]);
    });

    it('say the lines that look otherwise (issue #1375)', () => {
        const { borders } = openStyle(heading);
        const { bottom } = borders;
        expect(sent(heading, { borders: { ...borders, top: bottom, bottom: undefined } })).toEqual({
            borders: {
                lines: { top: bottom },
                edges: { top: true, left: false, bottom: true, right: false, between: false },
            },
        });
        expect(openStyle(strong).borders).toEqual({});
    });

    it('name a font by its name, in both sets with one value', () => {
        const opened = openStyle(heading);
        const patch = {
            latin: { ...opened.latin, family: 'cairo' },
            complex_script: { ...opened.complex_script, family: 'cairo' },
        };
        expect(fontsPicked(opened, { ...opened, ...patch })).toEqual(['cairo', 'cairo']);
        expect(sent(heading, patch)).toEqual({
            run_props: { font_family: 'the font cairo', font_slot: 'Both' },
        });
    });

    it('take any value for a change where a character style said none', () => {
        const { latin, effects } = openStyle(strong);
        expect(sent(strong, { latin: { ...latin, size: 11, italic: false } })).toEqual({
            run_props: { italic: false, font_size: 11, font_slot: 'Latin' },
        });
        expect(sent(strong, { effects: { ...effects, spacing: { way: 'normal', by: 0 } } })).toEqual(
            { run_props: { effects: { spacing_pt: 0 }, font_slot: 'Both' } },
        );
        /* What it did say goes back to the plain value. */
        const said = { ...strong, silent: { ...strong.silent!, spacing: false } } as StyleReport;
        const back = { ...openStyle(said).effects, spacing: undefined };
        expect(sent(said, { effects: back })).toEqual({
            run_props: { effects: { spacing_pt: 0 }, font_slot: 'Both' },
        });
    });

    it('refuse what the engine would, and name the box', () => {
        const { latin, complex_script, effects, paragraph } = openStyle(heading);
        expect(refused(heading, { name: '  ' })).toEqual(['Type a name for the style.', 'name']);
        expect(refused(heading, { latin: { ...latin, size: 0 } })).toEqual([
            'Latin text: size must be between 1 and 1638 pt.',
            'latin-size',
        ]);
        expect(refused(heading, { complex_script: { ...complex_script, size: NaN } })).toEqual([
            'Complex scripts: size must be between 1 and 1638 pt.',
            'cs-size',
        ]);
        expect(refused(heading, { effects: { ...effects, scale: 0 } })).toEqual([
            'Scale must be between 1 and 600 %.',
            undefined,
        ]);
        expect(refused(heading, { paragraph: { ...paragraph!, after: '2000' } })).toEqual([
            'After: type a number from 0 to 1584 pt.',
            'paragraph-after',
        ]);
    });

    it('change what the style is based on and what follows it', () => {
        expect(openStyle(heading)).toMatchObject({ based_on: 'Normal', next: 'Heading1' });
        expect(sent(heading, { based_on: 'Title', next: 'Normal' })).toEqual({
            based_on: 'Title',
            next: 'Normal',
        });
        expect(sent(heading, { based_on: '' })).toEqual({ clear_based_on: true });
        const menu = ['Normal', 'Title', 'Heading1', 'Chapter'].map((id) => ({ id, name: id }));
        const bases = (of: typeof menu) => basesOf(heading, of).map(({ id }) => id);
        expect(bases(menu)).toEqual(['Normal', 'Title']);
        /* Its base is there where the menu leaves it out. */
        expect(bases([])).toEqual(['Normal']);
    });
});
