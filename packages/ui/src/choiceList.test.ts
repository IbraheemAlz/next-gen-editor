/* Issue #1155 - when a list of the ribbon gives the keys back to the
 * document. What the browser really sends is in `choose-then-type.spec.ts`. */
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { choiceList } from './choiceList';
import { focusEditorInput } from './focus';

vi.mock('./focus', () => ({ focusEditorInput: vi.fn() }));
const back = vi.mocked(focusEditorInput);

const key = (name: string, more: Partial<KeyboardEvent> = {}) =>
    ({ key: name, altKey: false, preventDefault: vi.fn(), ...more }) as unknown as KeyboardEvent;

function list() {
    const choose = vi.fn();
    const on = choiceList(choose);
    const change = (value: string) =>
        on.onChange({ currentTarget: { value } as HTMLSelectElement });
    return { on, choose, change };
}

describe('choiceList (#1155)', () => {
    beforeEach(() => back.mockClear());
    afterEach(() => vi.unstubAllGlobals());

    it('a choice of an opened list ends in the document', () => {
        for (const open of ['pointer', ' ', 'F4', 'Alt+ArrowDown'] as const) {
            const { on, choose, change } = list();
            back.mockClear();
            on.onKeyDown(key('ArrowDown'));
            if (open === 'pointer') on.onPointerDown();
            else if (open === 'Alt+ArrowDown') on.onKeyDown(key('ArrowDown', { altKey: true }));
            else on.onKeyDown(key(open));
            expect(back, open).not.toHaveBeenCalled();
            change('b');
            expect(choose).toHaveBeenLastCalledWith('b', false);
            expect(back, open).toHaveBeenCalledTimes(1);
        }
    });

    it('steps of a closed one stay in it until Enter or Escape', () => {
        const { on, choose, change } = list();
        for (const step of ['ArrowDown', 'c', 'End']) {
            on.onKeyDown(key(step));
            change(step);
            on.onKeyUp(key(step));
        }
        expect(choose).toHaveBeenCalledTimes(3);
        expect(choose, 'only a step').toHaveBeenLastCalledWith('End', true);
        expect(back).not.toHaveBeenCalled();
        const enter = key('Enter');
        on.onKeyDown(enter);
        expect(enter.preventDefault, 'or it opens the list').toHaveBeenCalled();
        expect(back).toHaveBeenCalledTimes(1);
        on.onKeyDown(key('Escape'));
        expect(back).toHaveBeenCalledTimes(2);
    });

    it('an opened one that closes without a new choice, too', () => {
        const { on } = list();
        on.onPointerDown();
        on.onClick({ detail: 1 } as MouseEvent);
        expect(back, 'the click that opens it').not.toHaveBeenCalled();
        on.onClick({ detail: 0 } as MouseEvent);
        on.onKeyUp(key('Escape'));
        expect(back).toHaveBeenCalledTimes(2);
    });

    it('on a Mac an arrow key opens it', () => {
        vi.stubGlobal('navigator', { platform: 'MacIntel', userAgent: 'Mac OS X' });
        const { on, change } = list();
        on.onKeyDown(key('ArrowDown'));
        change('b');
        expect(back).toHaveBeenCalledTimes(1);
    });
});
