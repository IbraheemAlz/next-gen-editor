import { describe, expect, it } from 'vitest';
import { entrance, type Choice } from './focusTrap';

const form = {};
const choice = (name: string, checked = false, of: unknown = form): Choice => ({
    name,
    form: of,
    checked,
});

describe('entrance', () => {
    it('is the chosen one, whichever of the group the keys come to', () => {
        const group = [choice('kind'), choice('kind', true), choice('kind')];
        for (const c of group) expect(entrance(c, group)).toBe(group[1]);
    });

    it('is the first one while nothing is chosen', () => {
        const group = [choice('kind'), choice('kind')];
        expect(entrance(group[1]!, group)).toBe(group[0]);
    });

    it('keeps two groups apart, by their name and by their form', () => {
        const kind = choice('kind');
        const others = [choice('place', true), choice('kind', true, {})];
        expect(entrance(kind, [...others, kind])).toBe(kind);
    });

    it('takes a button without a name for one of its own', () => {
        const alone = choice('');
        expect(entrance(alone, [choice('', true), alone])).toBe(alone);
    });
});
