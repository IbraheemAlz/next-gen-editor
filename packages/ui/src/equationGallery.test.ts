/* Issue #898 - the gallery's table: names, places, elements. That every
 * `linear` builds up is tested in Rust (`math_edit_tests.rs`). */
import { describe, expect, it } from 'vitest';
import {
    childrenOf,
    EQUATIONS,
    PLACE,
    STRUCTURES,
    VARIANTS,
    type Look,
} from './equationGallery';

const signs = (look: Look): string[] =>
    typeof look === 'string' ? [look] : childrenOf(look).flatMap(signs);
const tags = (look: Look): string[] =>
    typeof look === 'string' ? [] : [look[0], ...childrenOf(look).flatMap(tags)];
const places = (text: string) => text.split(PLACE).length - 1;

/** The elements of MathML Core a look uses, and how many children one takes. */
const TAKES: Readonly<Record<string, number | undefined>> = {
    mfrac: 2,
    msup: 2,
    msub: 2,
    msubsup: 3,
    mover: 2,
    munder: 2,
    munderover: 3,
    mroot: 2,
    msqrt: 1,
    mprescripts: 0,
    mrow: undefined,
    mtable: undefined,
    mtr: undefined,
    mtd: 1,
    mmultiscripts: undefined,
};

const wellFormed = (look: Look): boolean => {
    if (typeof look === 'string') return true;
    const children = childrenOf(look);
    const [tag = '', variant] = look[0].split('.');
    const takes = TAKES[tag];
    return (
        tag in TAKES &&
        (variant === undefined || variant in VARIANTS) &&
        (takes === undefined || takes === children.length) &&
        children.every(wellFormed)
    );
};

describe('the gallery of equations', () => {
    const all = [...EQUATIONS, ...STRUCTURES.flatMap((group) => group.items)];

    it('names every entry once', () => {
        for (const items of [EQUATIONS, ...STRUCTURES.map((group) => group.items)]) {
            expect(new Set(items.map((item) => item.name)).size).toBe(items.length);
        }
        expect(new Set(STRUCTURES.map((group) => group.id)).size).toBe(STRUCTURES.length);
    });

    it('draws as many empty places as it puts in', () => {
        for (const item of all) {
            expect(signs(item.look).filter((sign) => sign === PLACE), item.name).toHaveLength(
                places(item.linear),
            );
        }
    });

    it('draws with elements every browser knows', () => {
        for (const { name, look } of [...all, ...STRUCTURES]) {
            expect(wellFormed(look), `${name}: ${tags(look).join(' ')}`).toBe(true);
        }
    });
});
