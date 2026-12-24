import { describe, expect, it } from 'vitest';
import { entrance, getsKeysBack, type Choice, type Holder } from './focusTrap';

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

describe('getsKeysBack (issue #1444)', () => {
    const holder = (tagName: string, more: Partial<Holder> & { below?: boolean } = {}): Holder => ({
        tagName,
        isContentEditable: false,
        closest: () => (more.below ? {} : null),
        ...more,
    });

    it('is no for what opened the dialog: a button, a list, a check box, nobody', () => {
        for (const opener of [
            holder('BUTTON', { type: 'submit' }),
            holder('SELECT', { type: 'select-one' }),
            holder('INPUT', { type: 'checkbox' }),
            holder('BODY'),
        ]) {
            expect(getsKeysBack(opener), opener.tagName).toBe(false);
        }
    });

    it('is yes for a box somebody was writing in, the document among them', () => {
        for (const box of [
            holder('TEXTAREA'),
            holder('INPUT', { type: 'text' }),
            holder('INPUT', { type: 'number' }),
            holder('DIV', { isContentEditable: true }),
        ]) {
            expect(getsKeysBack(box), box.tagName).toBe(true);
        }
    });

    it('is yes for a button of a dialog that stands below', () => {
        expect(getsKeysBack(holder('BUTTON', { type: 'button', below: true }))).toBe(true);
    });
});
