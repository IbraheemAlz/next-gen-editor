/* Issue #938 - the names of the theme's colours. */
import { afterEach, describe, expect, it } from 'vitest';
import { setInterfaceLanguage, type ThemeSwatch } from '@nge/core';
import { colorWord, fromHex, STANDARD_COLORS, swatchName, themePalette } from './pagePalette';

const word = (hex: string): string => colorWord(fromHex(hex)!);

describe('colorWord', () => {
    it("names the colours of Word's older theme as Word does", () => {
        const theme = 'ffffff 000000 e7e6e6 44546a 4472c4 ed7d31 a5a5a5 ffc000 5b9bd5 70ad47';
        expect(theme.split(' ').map(word)).toEqual([
            'White',
            'Black',
            'Gray',
            'Blue-Gray',
            'Blue',
            'Orange',
            'Gray',
            'Gold',
            'Blue',
            'Green',
        ]);
    });

    it('and those of the current one', () => {
        const theme = '0e2841 156082 e97132 196b24 0f9ed5 a02b93 4ea72e';
        expect(theme.split(' ').map(word)).toEqual([
            'Dark Blue',
            'Dark Teal',
            'Orange',
            'Dark Green',
            'Teal',
            'Purple',
            'Green',
        ]);
        expect(['c00000', 'ff00ff', 'ffff00', 'fff2cc', 'ff0010'].map(word)).toEqual([
            'Red',
            'Purple',
            'Yellow',
            'Light Gold',
            'Red',
        ]);
    });
});

it('a shade is named after the colour at the top of its column', () => {
    const at = (slot: ThemeSwatch['theme']['slot'], shade: number, hex: string): ThemeSwatch => ({
        theme: { slot, shade },
        color: fromHex(hex)!,
    });
    const row = (shade: number, hex: string): ThemeSwatch[] => [
        at('Background1', shade, 'ffffff'),
        ...Array.from({ length: 9 }, () => at('Accent1', shade, hex)),
    ];
    const palette = themePalette([...row(0, '4472c4'), ...row(80, 'd9e2f3'), ...row(-25, '2f5496')]);
    const names = [0, 1, 11, 21].map((i) => palette[i]!.name);
    expect(names).toEqual([
        'White, Background 1',
        'Blue, Accent 1',
        'Blue, Accent 1, Lighter 80%',
        'Blue, Accent 1, Darker 25%',
    ]);
    expect(palette[11]).toMatchObject({ hex: '#d9e2f3', theme: { slot: 'Accent1', shade: 80 } });
});

/* `t` cannot tell which words a colour will be called by; this can. */
describe('swatchName, in Arabic (issue #454)', () => {
    afterEach(() => setInterfaceLanguage('en'));

    it('has a word for every colour, place and shade', () => {
        setInterfaceLanguage('ar');
        const steps = Array.from({ length: 18 }, (_, i) => i * 15);
        const words = new Set<string>(STANDARD_COLORS.map(({ name }) => name));
        for (const r of steps) {
            for (const g of steps) for (const b of steps) words.add(colorWord({ r, g, b, a: 255 }));
        }
        expect(words.size).toBeGreaterThan(30);
        const slots = ['Background1', 'Background2', 'Text1', 'Text2', 'Accent1', 'Accent2'] as const;
        const more = ['Accent3', 'Accent4', 'Accent5', 'Accent6'] as const;
        const names = [
            ...[...words].map((name) => swatchName({ hex: '', name })),
            ...[...slots, ...more].flatMap((slot) =>
                [0, 80, -25].map((shade) => swatchName({ hex: '', name: 'Red', theme: { slot, shade } })),
            ),
        ];
        expect(names.filter((name) => /[a-z]/i.test(name))).toEqual([]);
    });

    it('reads like the English one, piece by piece', () => {
        const blue = { hex: '', name: 'Blue, Accent 1, Lighter 80%' };
        const theme = { slot: 'Accent1', shade: 80 } as const;
        expect(swatchName({ ...blue, theme })).toBe('Blue, Accent 1, Lighter 80%');
        setInterfaceLanguage('ar');
        expect(swatchName({ ...blue, theme })).toBe('أزرق، تمييز 1، أفتح 80%');
    });
});
