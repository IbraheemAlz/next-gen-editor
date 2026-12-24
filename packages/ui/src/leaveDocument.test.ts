import { describe, expect, it, vi } from 'vitest';
import {
    createLeaveFlow,
    leaveQuestion,
    mustAskBeforeLeaving,
    unsavedState,
    type LeaveQuestion,
} from './leaveDocument';
import type { PickedFile } from './fileAccess';
import type { SaveOutcome } from './saveFlow';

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

    it('takes a scroll that goes on for no change, once the engine has caught up', async () => {
        const client = { hasUnsavedChanges: false, writesInFlight: 9, editsInFlight: 0 };
        const settle = vi.fn(() => Promise.resolve());
        expect(await mustAskBeforeLeaving(client, settle)).toBe(false);
        expect(settle, 'a new password was among them').toHaveBeenCalledTimes(1);
        client.editsInFlight = 1;
        expect(await mustAskBeforeLeaving(client, settle), 'a key').toBe(true);
    });

    it('asks when the engine cannot answer', async () => {
        expect(
            await mustAskBeforeLeaving({ hasUnsavedChanges: false, writesInFlight: 1 }, () =>
                Promise.reject(new Error('worker restarted')),
            ),
        ).toBe(true);
    });
});

const SAVED: SaveOutcome = { kind: 'saved', file: 'Report.docx', repaired: false };
const FULL: SaveOutcome = {
    kind: 'not-saved',
    why: 'Not saved: the disk is full.',
    elsewhere: true,
};
const DROPPED: PickedFile = { file: { name: 'b.docx' } as File };

/** A document with unsaved changes and saves that answer when told to. */
function leaveRig(over: { mustAsk?: () => Promise<boolean> } = {}) {
    const saves: ((outcome: SaveOutcome) => void)[] = [];
    /** Whether each save was asked to go to another place. */
    const asked: boolean[] = [];
    const replace = vi.fn(() => Promise.resolve());
    const say = vi.fn();
    let shown: LeaveQuestion | undefined;
    const flow = createLeaveFlow({
        mustAsk: over.mustAsk ?? (() => Promise.resolve(true)),
        save: (as) => {
            asked.push(as);
            return new Promise((resolve) => saves.push(resolve));
        },
        replace,
        say,
        onQuestion: (q) => (shown = q),
    });
    return { flow, saves, asked, replace, say, shown: () => shown };
}

describe('createLeaveFlow', () => {
    it('replaces a saved document without a question, with the dropped file', async () => {
        const r = leaveRig({ mustAsk: () => Promise.resolve(false) });
        await r.flow.request('open', DROPPED);
        expect(r.replace).toHaveBeenCalledWith('open', DROPPED);
        expect(r.shown()).toBeUndefined();
    });

    it('Save: replaces the document once it is saved, and not before', async () => {
        const r = leaveRig();
        await r.flow.request('new');
        expect(r.shown()).toEqual({ reason: 'new', saving: false });
        const done = r.flow.save();
        expect(r.shown()).toEqual({ reason: 'new', saving: true });
        /* A second click is the same save. */
        await r.flow.save();
        expect(r.saves).toHaveLength(1);
        expect(r.replace).not.toHaveBeenCalled();
        r.saves[0]!(SAVED);
        await done;
        expect(r.shown()).toBeUndefined();
        expect(r.replace).toHaveBeenCalledWith('new', undefined);
    });

    it('a save answers its own question, not the same one asked again', async () => {
        const r = leaveRig();
        await r.flow.request('new');
        const first = r.flow.save();
        r.flow.cancel();
        /* The user types on, then File > New once more. */
        await r.flow.request('new');
        r.saves[0]!(SAVED);
        await first;
        expect(r.replace, 'what was typed meanwhile is in no file').not.toHaveBeenCalled();
        expect(r.shown(), 'the second question waits for its answer').toEqual({
            reason: 'new',
            saving: false,
        });
        const second = r.flow.save();
        r.saves[1]!(SAVED);
        await second;
        expect(r.replace).toHaveBeenCalledTimes(1);
    });

    it('a save that fails is said in the box, and the document stays', async () => {
        const r = leaveRig();
        await r.flow.request('close');
        const done = r.flow.save();
        r.saves[0]!(FULL);
        await done;
        expect(r.shown()).toEqual({
            reason: 'close',
            saving: false,
            error: 'Not saved: the disk is full.',
            elsewhere: true,
        });
        const again = r.flow.save(true);
        expect(r.asked, 'Save as… is offered then, and asks for a place').toEqual([false, true]);
        expect(r.shown(), 'the old error goes').toEqual({ reason: 'close', saving: true });
        r.saves[1]!({ kind: 'not-saved', why: 'You chose no place for it.' });
        await again;
        expect(r.shown()?.error, 'a cancelled box is no save').toBe('You chose no place for it.');
        expect(r.shown()?.elsewhere).toBeUndefined();
        expect(r.replace).not.toHaveBeenCalled();
        expect(r.say).not.toHaveBeenCalled();
    });

    it('a save that fails after Cancel is said outside the box', async () => {
        const r = leaveRig();
        await r.flow.request('new');
        const done = r.flow.save();
        r.flow.cancel();
        r.saves[0]!(FULL);
        await done;
        expect(r.say).toHaveBeenCalledWith('Not saved: the disk is full.');
        expect(r.shown()).toBeUndefined();
    });

    it('a save that had to repair the file keeps the document, so that this is read', async () => {
        const r = leaveRig();
        await r.flow.request('new');
        const done = r.flow.save();
        r.saves[0]!({ ...SAVED, repaired: true });
        await done;
        expect(r.shown()).toBeUndefined();
        expect(r.replace).not.toHaveBeenCalled();
    });

    it("Don't save replaces it at once, with the file that was dropped", async () => {
        const r = leaveRig();
        await r.flow.request('open', DROPPED);
        const done = r.flow.discard();
        /* In the same task: the file picker needs the click it came from. */
        expect(r.replace).toHaveBeenCalledWith('open', DROPPED);
        await done;
        expect(r.shown()).toBeUndefined();
        await r.flow.discard();
        expect(r.replace).toHaveBeenCalledTimes(1);
    });
});

/* Issue #1436 - reading a file takes its time (a share, a stick, a cloud drive). */
describe('a file that is still being read', () => {
    const OTHER: PickedFile = { file: { name: 'c.docx' } as File };

    it('the file picked last wins, however long the first one takes', async () => {
        const r = leaveRig({ mustAsk: () => Promise.resolve(false) });
        const first = r.flow.turn(DROPPED);
        const second = r.flow.turn(OTHER);
        expect(await second()).toBe(true);
        expect(await first()).toBe(false);
        expect(r.shown()).toBeUndefined();
    });

    it('File > New meanwhile wins too', async () => {
        const r = leaveRig({ mustAsk: () => Promise.resolve(false) });
        const first = r.flow.turn(DROPPED);
        await r.flow.request('new');
        expect(await first()).toBe(false);
    });

    it('what changed meanwhile is asked about, and the file waits for the answer', async () => {
        let changed = false;
        const r = leaveRig({ mustAsk: () => Promise.resolve(changed) });
        await r.flow.request('open', DROPPED);
        const mayGo = r.flow.turn(DROPPED);
        changed = true;
        expect(await mayGo()).toBe(false);
        expect(r.shown()).toEqual({ reason: 'open', saving: false });
        await r.flow.discard();
        expect(r.replace).toHaveBeenLastCalledWith('open', DROPPED);
        /* Answered: nobody is asked twice about the same document. */
        expect(await r.flow.turn(DROPPED)()).toBe(true);
        expect(r.shown()).toBeUndefined();
    });

    it('a question meanwhile is about the document on the page, so that one stays', async () => {
        const r = leaveRig();
        await r.flow.request('open', DROPPED);
        await r.flow.discard();
        const mayGo = r.flow.turn(DROPPED);
        await r.flow.request('new');
        expect(await mayGo()).toBe(false);
        expect(r.shown()).toEqual({ reason: 'new', saving: false });
        r.flow.cancel();
        expect(await mayGo(), 'Cancel keeps it').toBe(false);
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
