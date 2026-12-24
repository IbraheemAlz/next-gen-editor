import { describe, expect, it, vi } from 'vitest';
import { leaveQuestion, mustAskBeforeLeaving, unsavedState } from './leaveDocument';

/* Issue #399 - New / Close / Open ask before unsaved changes are lost. */

describe('unsavedState', () => {
    it('believes a "no" only when nothing is under way', () => {
        expect(unsavedState({ hasUnsavedChanges: false, writesInFlight: 0 })).toBe('clean');
        expect(unsavedState({ hasUnsavedChanges: false })).toBe('clean');
        expect(unsavedState({ hasUnsavedChanges: false, writesInFlight: 2 })).toBe('pending');
    });

    it('believes a "yes" at once', () => {
        expect(unsavedState({ hasUnsavedChanges: true, writesInFlight: 3 })).toBe('unsaved');
    });

    it('says so when the client keeps no record', () => {
        expect(unsavedState({})).toBe('unknown');
    });
});

describe('mustAskBeforeLeaving', () => {
    it('answers at once when the document is saved or known to be unsaved', async () => {
        const settle = vi.fn(() => Promise.resolve());
        expect(await mustAskBeforeLeaving({ hasUnsavedChanges: false }, settle)).toBe(false);
        expect(await mustAskBeforeLeaving({ hasUnsavedChanges: true }, settle)).toBe(true);
        expect(await mustAskBeforeLeaving({}, settle)).toBe(true);
        expect(settle).not.toHaveBeenCalled();
    });

    it('waits for a key press whose reply has not arrived, and then asks', async () => {
        const client = { hasUnsavedChanges: false, writesInFlight: 1 };
        const settle = vi.fn(() => {
            client.hasUnsavedChanges = true;
            client.writesInFlight = 0;
            return Promise.resolve();
        });
        expect(await mustAskBeforeLeaving(client, settle)).toBe(true);
        expect(settle).toHaveBeenCalledTimes(1);
    });

    it('does not ask when what was under way changed nothing (a click)', async () => {
        const client = { hasUnsavedChanges: false, writesInFlight: 1 };
        const settle = () => {
            client.writesInFlight = 0;
            return Promise.resolve();
        };
        expect(await mustAskBeforeLeaving(client, settle)).toBe(false);
    });

    it('asks when it never gets quiet', async () => {
        const settle = vi.fn(() => Promise.resolve());
        expect(
            await mustAskBeforeLeaving({ hasUnsavedChanges: false, writesInFlight: 1 }, settle),
        ).toBe(true);
        expect(settle.mock.calls.length).toBeLessThan(10);
    });

    it('asks when the engine cannot answer', async () => {
        expect(
            await mustAskBeforeLeaving({ hasUnsavedChanges: false, writesInFlight: 1 }, () =>
                Promise.reject(new Error('worker restarted')),
            ),
        ).toBe(true);
    });
});

describe('leaveQuestion', () => {
    it('names the document and what happens to it', () => {
        expect(leaveQuestion('new', 'report.docx')).toBe(
            '“report.docx” has changes that are not saved. The new document takes its place in ' +
                'this window. If you don’t save, the changes are lost.',
        );
        expect(leaveQuestion('close', 'report.docx')).toContain('Closing it leaves an empty document');
        expect(leaveQuestion('open', 'report.docx')).toContain('The file you open takes its place');
    });

    it('works without a name, and without certainty', () => {
        expect(leaveQuestion('close', undefined)).toMatch(/^This document has changes/);
        expect(leaveQuestion('close', undefined, false)).toMatch(/^This document may have changes/);
    });
});
