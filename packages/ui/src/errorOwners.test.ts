/* Which refusals the toast, the File menu's banner and the screen-reader
 * announcement leave alone. */
import { afterEach, describe, expect, it, vi } from 'vitest';
import { isShownByItsControl, saysItself, unlessSaid } from './errorOwners';

describe('isShownByItsControl', () => {
    it('leaves a refusal to the control that shows it', () => {
        expect(isShownByItsControl({ message: 'x', command: 'GO_TO_PAGE' })).toBe(true);
        expect(isShownByItsControl({ message: 'SetColumns: x' })).toBe(false);
    });

    /* Issue #1024 - its handles are gone, which says it. */
    it('says nothing about a click on a picture that is no longer there', () => {
        expect(isShownByItsControl({ message: 'x', command: 'SELECT_OBJECT' })).toBe(true);
    });

    /* Issue #1041 - Word for the web does nothing at all. */
    it('says nothing about a break in a table cell, and only there', () => {
        const refusal = { message: 'x', command: 'INSERT_PAGE_BREAK' };
        expect(isShownByItsControl({ ...refusal, kind: 'InTableCell' })).toBe(true);
        expect(isShownByItsControl({ ...refusal, kind: 'InStory' })).toBe(false);
        const textBox = { message: 'x', command: 'INSERT_TEXT_BOX', kind: 'InTableCell' } as const;
        expect(isShownByItsControl(textBox)).toBe(false);
    });
});

describe('a refusal is said once', () => {
    afterEach(() => vi.useRealTimers());

    /* The event reaches the toast before the dialog has its answer. */
    it('by the dialog that asked, and by nobody else', () => {
        vi.useFakeTimers();
        const toast = vi.fn();
        const refusal = { message: 'SetPageSetup: no room' };
        unlessSaid(refusal, toast);
        saysItself(refusal);
        vi.runAllTimers();
        expect(toast).not.toHaveBeenCalled();

        /* The same command of a button has no box of its own. */
        unlessSaid(refusal, toast);
        vi.runAllTimers();
        expect(toast).toHaveBeenCalledOnce();
    });
});
