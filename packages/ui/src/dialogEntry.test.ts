/* Issue #1164 — which presses in a dialog count as an entry, so that a slip beside
 * it does not throw them away. */
import { describe, expect, it } from 'vitest';
import { choosesSomething } from './dialogEntry';

/** An element that is, or stands in, what these selectors name. */
const within = (...names: string[]): Pick<Element, 'closest'> => ({
    closest: (selector: string) =>
        selector.split(', ').some((part) => names.includes(part)) ? ({} as Element) : null,
});

describe('choosesSomething', () => {
    it('a swatch, an edge, an entry of a list', () => {
        expect(choosesSomething(within('button'))).toBe(true);
        expect(choosesSomething(within('button', '[role="radio"]'))).toBe(true);
        expect(choosesSomething(within('[role="option"]'))).toBe(true);
    });

    it('not the words between, a tab, or what opens a list', () => {
        expect(choosesSomething(within())).toBe(false);
        expect(choosesSomething(within('button', '[role="tab"]'))).toBe(false);
        expect(choosesSomething(within('button', '[aria-haspopup]'))).toBe(false);
        expect(choosesSomething(within('button', '[aria-expanded]'))).toBe(false);
    });
});
