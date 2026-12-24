/* Which refusals the toast, the File menu's banner and the screen-reader
 * announcement leave alone. */
import { describe, expect, it } from 'vitest';
import { isShownByItsControl } from './errorOwners';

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
        const footnote = { message: 'x', command: 'INSERT_FOOTNOTE', kind: 'InTableCell' } as const;
        expect(isShownByItsControl(footnote)).toBe(false);
    });
});
