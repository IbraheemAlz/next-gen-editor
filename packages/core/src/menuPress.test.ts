import { describe, expect, it } from 'vitest';
import { forMenu } from './menuPress';

describe('the press for the menu (issue #1239)', () => {
    it('is the right button, on a Mac Control with the first one too', () => {
        for (const apple of [false, true]) {
            expect(forMenu({ button: 2, ctrlKey: false }, apple)).toBe(true);
            expect(forMenu({ button: 2, ctrlKey: true }, apple)).toBe(true);
            expect(forMenu({ button: 0, ctrlKey: false }, apple)).toBe(false);
            expect(forMenu({ button: 1, ctrlKey: true }, apple)).toBe(false);
            expect(forMenu({ button: 0, ctrlKey: true }, apple)).toBe(apple);
        }
    });
});
