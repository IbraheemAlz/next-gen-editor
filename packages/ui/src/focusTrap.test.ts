import { createRoot } from 'solid-js';
import { describe, expect, it, vi } from 'vitest';
import {
    createFocusTrap,
    entrance,
    getsKeysBack,
    lendKeys,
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
class Box {
    tagName = 'TEXTAREA';
    isContentEditable = false;
    /** The document's text input, or a box of the page. */
    constructor(private readonly input = true) {}
    closest = (selector: string): object | null =>
        this.input && selector.includes('nge-hidden-input') ? this : null;
    focus = vi.fn(() => {
        page.activeElement = this;
    });
}
const page = { activeElement: undefined as Box | undefined, querySelector: () => null };

/** A dialog opened from `holder`, with the focus in a box of its own. */
function dialogOver(holder: Box, behind?: () => () => void) {
    vi.stubGlobal('HTMLElement', Box);
    vi.stubGlobal('HTMLInputElement', class {});
    vi.stubGlobal('window', new EventTarget());
    vi.stubGlobal('document', page);
    page.activeElement = holder;
    const own = new Box(false);
    const root = {
        querySelectorAll: () => [],
        contains: (at: unknown) => at === own,
    } as unknown as HTMLElement;
    const close = createRoot((dispose) => {
        createFocusTrap({
            active: () => true,
            container: () => root,
            ...(behind && { behind }),
        });
        return dispose;
    });
    page.activeElement = own;
    return { own, close };
}

/* Issue #1493 - from its OK until the engine has answered. */
describe('the keys of a dialog that waits for its answer', () => {
    it('are the text\'s behind it, and come back when it has to stay', () => {
        const input = new Box();
        const given = vi.fn();
        const behind = vi.fn(() => {
            input.focus();
            return given;
        });
        const { own, close } = dialogOver(input, behind);
        const giveBack = lendKeys();
        expect(behind).toHaveBeenCalledOnce();
        expect(page.activeElement).toBe(input);
        giveBack(false);
        expect(given).toHaveBeenLastCalledWith(false);
        expect(page.activeElement).toBe(own);

        const again = lendKeys();
        close();
        again(true);
        expect(given).toHaveBeenLastCalledWith(true);
        expect(page.activeElement).toBe(input);
        lendKeys()(true);
        expect(behind, 'it is closed').toHaveBeenCalledTimes(2);
    });

    it('stay when they go elsewhere behind it, or nobody takes them', () => {
        const behind = vi.fn(() => () => undefined);
        for (const [holder, takes] of [
            [new Box(false), behind],
            [new Box(), undefined],
        ] as const) {
            const { own, close } = dialogOver(holder, takes);
            lendKeys()(false);
            expect(page.activeElement === own).toBe(true);
            close();
        }
        expect(behind).not.toHaveBeenCalled();
    });
});

describe('a dialog that closes', () => {
    it('gives the keys back and leaves the view where it is', () => {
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
