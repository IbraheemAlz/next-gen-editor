import { createRoot } from 'solid-js';
import { describe, expect, it, vi } from 'vitest';
import {
    createFocusTrap,
    entrance,
    getsKeysBack,
    type Choice,
    type Holder,
} from './focusTrap';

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

/* The document's text input stands at the caret. A dialog opened from the ribbon
 * finds the focus on it, also while one looks at another page (issue #510). */
describe('a dialog that closes', () => {
    it('gives the keys back and leaves the view where it is', () => {
        class Box {
            tagName = 'TEXTAREA';
            isContentEditable = false;
            closest = (): null => null;
            focus = vi.fn();
        }
        const input = new Box();
        vi.stubGlobal('HTMLElement', Box);
        vi.stubGlobal('window', new EventTarget());
        vi.stubGlobal('document', { activeElement: input, querySelector: () => null });
        const close = createRoot((dispose) => {
            createFocusTrap({ active: () => true, container: () => undefined });
            return dispose;
        });
        expect(input.focus).not.toHaveBeenCalled();
        close();
        expect(input.focus).toHaveBeenCalledExactlyOnceWith({ preventScroll: true });
    });
});
