/* Issue #1214 — the Paragraph dialog's rules: what differs opens empty, an
 * untouched field sends nothing, one OK is one patch. */
import { describe, expect, it } from 'vitest';
import type { ParagraphValues } from '@nge/core';
import {
    openForm,
    patchFrom,
    styleForm,
    withAt,
    withBy,
    withDirection,
    withLine,
    withSpecial,
    type ParagraphForm,
} from './paragraphForm';

const plain: ParagraphValues = {
    align: 'Left',
    direction: 'Ltr',
    outline_level: 0,
    start_pt: 0,
    end_pt: 0,
    left_pt: 0,
    right_pt: 0,
    first_line_pt: 0,
    before_pt: 0,
    after_pt: 8,
    line: { rule: 'MULTIPLE', lines: 278 / 240 },
    contextual_spacing: false,
    widow_control: true,
    keep_next: false,
    keep_lines: false,
    page_break_before: false,
    suppress_line_numbers: false,
    suppress_hyphens: false,
};

/** What OK sends after `change`, over paragraphs that show `values`. */
function sent(change: (f: ParagraphForm) => Partial<ParagraphForm>, values = plain) {
    const opened = openForm(values);
    return patchFrom(opened, { ...opened, ...change(opened) }, false);
}
const only = (set: ParagraphValues) => ({ patch: { set, from_style: [] } });

describe('the Paragraph dialog', () => {
    it('sends nothing for a dialog nobody touched', () => {
        expect(sent(() => ({}))).toEqual({ patch: undefined });
        expect(sent(() => ({}), {})).toEqual({ patch: undefined });
    });

    it('shows what the paragraphs share, and nothing where they differ', () => {
        expect(openForm(plain)).toMatchObject({
            align: 'Left',
            level: '0',
            start: '0',
            special: 'none',
            by: '',
            after: '8',
            line: 'multiple',
            at: '1.16',
            widows: 'yes',
            keepNext: 'no',
        });
        expect(new Set(Object.values(openForm({})))).toEqual(new Set(['']));
        expect(openForm({ first_line_pt: -18, line: { rule: 'EXACTLY', pt: 20 } })).toMatchObject({
            special: 'hanging',
            by: '0.25',
            line: 'exactly',
            at: '20',
        });
        expect(openForm({ line: { rule: 'MULTIPLE', lines: 1.5 } }).line).toBe('one-and-half');
    });

    it('changes one thing when one thing is changed', () => {
        expect(sent(() => ({ keepNext: 'yes' }))).toEqual(only({ keep_next: true }));
        expect(sent(() => ({ widows: 'no' }), {})).toEqual(only({ widow_control: false }));
        expect(sent(() => ({ level: '3' }))).toEqual(only({ outline_level: 3 }));
        expect(sent(() => ({ after: '0' }))).toEqual(only({ after_pt: 0 }));
        expect(sent((f) => withLine(f, 'double'))).toEqual(
            only({ line: { rule: 'MULTIPLE', lines: 2 } }),
        );
        expect(sent((f) => withSpecial(f, 'hanging'))).toEqual(only({ first_line_pt: -36 }));
    });

    it('reads a number the way people type it', () => {
        const start = (raw: string) => sent(() => ({ start: raw }));
        for (const [raw, pt] of [
            ['1', 72],
            ['-0,5', -36],
            ['١٫٥', 108],
            ['۲', 144],
            ['36 pt', 36],
            ['1"', 72],
        ] as const) {
            expect(start(raw)).toEqual(only({ start_pt: pt }));
        }
        for (const raw of ['2 cm', '20mm', '٢ سم', '20 مم']) {
            const answer = start(raw);
            const patch = 'patch' in answer ? answer.patch : undefined;
            expect(patch?.set?.start_pt).toBeCloseTo(56.69, 2);
        }
        expect(sent(() => ({ before: '12' }))).toEqual(only({ before_pt: 12 }));
        expect(sent(() => ({ before: '1 in' }))).toEqual(only({ before_pt: 72 }));
    });

    it('says what a box takes instead of guessing', () => {
        const wrong: [Partial<ParagraphForm>, string, string][] = [
            [{ start: 'abc' }, 'start', 'Before text: type a number from -22 to 22 inches.'],
            [{ end: '23' }, 'end', 'After text: type a number from -22 to 22 inches.'],
            [{ before: '-1' }, 'before', 'Before: type a number from 0 to 1584 pt.'],
            [{ after: '1,000' }, 'after', 'After: type a number from 0 to 1584 pt.'],
            [{ special: 'first', by: '' }, 'by', 'By: type a number from 0 to 22 inches.'],
            [{ line: 'exactly', at: '0' }, 'at', 'Line spacing: type a number from 0.7 to 1584 pt.'],
            [{ line: 'multiple', at: '133' }, 'at', 'Line spacing: type a number from 0.06 to 132 lines.'],
        ];
        for (const [change, field, error] of wrong) {
            expect(sent(() => change)).toEqual({ field, error });
        }
        /* The first box that is wrong is the one it names. */
        expect(sent(() => ({ end: 'x', after: 'y' }))).toMatchObject({ field: 'end' });
    });

    it('takes an emptied box for one nobody touched', () => {
        expect(sent(() => ({ start: '', after: ' ', at: '' }))).toEqual({ patch: undefined });
        expect(sent(() => ({ start: '', keepLines: 'yes' }))).toEqual(only({ keep_lines: true }));
    });

    it('fills in what a choice needs', () => {
        const f = openForm(plain);
        expect(withLine(f, 'exactly')).toEqual({ line: 'exactly', at: '12' });
        expect(withLine({ ...f, line: 'exactly', at: '20' }, 'at-least').at).toBe('20');
        expect(withLine(f, 'single').at).toBe('');
        expect(withAt({ ...f, line: 'double', at: '' }, '2.5').line).toBe('multiple');
        expect(withBy(f, '1')).toEqual({ special: 'first', by: '1' });
        expect(withBy({ ...f, special: 'hanging' }, '1').special).toBe('hanging');
        expect(withSpecial({ ...f, special: 'first', by: '1' }, 'none').by).toBe('');
    });

    it('turns the side with the direction', () => {
        const arabic = sent((f) => withDirection(f, 'Rtl'));
        expect(arabic).toEqual(only({ direction: 'Rtl', align: 'Right' }));
        const back = openForm(plain);
        const there = { ...back, ...withDirection(back, 'Rtl') };
        expect({ ...there, ...withDirection(there, 'Ltr') }).toEqual(back);
        expect(withDirection({ ...back, align: 'Center' }, 'Rtl').align).toBe('Center');
        /* Arabic and English at the right: they stay there. */
        const both = { ...plain, align: 'Right' as const };
        delete both.direction;
        expect(sent((f) => withDirection(f, 'Rtl'), both)).toEqual(
            only({ direction: 'Rtl', align: 'Right' }),
        );
    });

    it('gives back to the style what still says what the style says', () => {
        const style = { ...plain, after_pt: 6, keep_next: true };
        const opened = styleForm(style, openForm({ ...plain, start_pt: 36 }));
        expect(opened).toMatchObject({ start: '0', after: '6', keepNext: 'yes' });
        const all = patchFrom(opened, opened, true);
        const patch = 'patch' in all ? all.patch : undefined;
        expect(patch?.set).toEqual({});
        expect(patch?.from_style).toHaveLength(15);
        expect(patch?.from_style).not.toContain('Direction');

        const but = patchFrom(opened, { ...opened, after: '10' }, true);
        const own = 'patch' in but ? but.patch : undefined;
        expect(own?.set).toEqual({ after_pt: 10 });
        expect(own?.from_style).toHaveLength(14);
        expect(own?.from_style).not.toContain('SpaceAfter');
    });

    it('shows the side of the style for the way the paragraphs read', () => {
        const rtl = openForm({ ...plain, direction: 'Rtl', align: 'Center' });
        expect(styleForm(plain, rtl)).toMatchObject({ direction: 'Rtl', align: 'Right' });
        const { direction: _, ...mixed } = plain;
        expect(styleForm(plain, openForm(mixed))).toMatchObject({ direction: '', align: '' });
        expect(styleForm({ ...plain, align: 'Justify' }, rtl).align).toBe('Justify');
    });
});
