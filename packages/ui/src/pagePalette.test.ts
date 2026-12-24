/* Issue #938 - the names of the theme's colours. */
import { describe, expect, it } from 'vitest';
import type { ThemeSwatch } from '@nge/core';
import { colorWord, fromHex, themePalette } from './pagePalette';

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
