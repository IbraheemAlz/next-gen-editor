import { describe, expect, it } from 'vitest';
import { previousSessionNotice, recoveredWhole } from './recovery';
import type { PreviousSessionInfo, RecoveryReport } from './types';

/* Issue #895 - may a save still write into the user's file after a recovery?
 * Issue #1022 - what the offer of a downloaded document says. */

const nothingLost: RecoveryReport = {
    restored: true,
    appliedCommands: 3,
    renderer: 'canvas2d',
    rendererDowngrade: undefined,
    rendererDowngraded: false,
    snapshotFallbacks: 1,
    logTruncated: false,
    packageFallbacks: 0,
    packageLost: false,
    pinnedBase: false,
    tailDropped: false,
    baseSnapshotAt: undefined,
};

describe('recoveredWhole', () => {
    it('yes, when the document came back as it was', () => {
        expect(recoveredWhole(nothingLost)).toBe(true);
        expect(recoveredWhole({ ...nothingLost, cause: 'renderer-retry' })).toBe(true);
        expect(
            recoveredWhole({
                ...nothingLost,
                rendererDowngraded: true,
                rendererDowngrade: { from: 'vello', to: 'canvas2d', consecutive_traps: 3 },
            } as RecoveryReport),
            'drawn another way, the same document',
        ).toBe(true);
    });

    it('no, when something of it is gone or changed', () => {
        const losses: Partial<RecoveryReport>[] = [
            { logTruncated: true },
            { tailDropped: true },
            { packageLost: true },
            { journalGap: 1 },
            { refusedCommands: 1 },
            { layoutDependentCommands: 1 },
            { boundsRepaired: 1 },
        ];
        for (const loss of losses) {
            expect(recoveredWhole({ ...nothingLost, ...loss }), JSON.stringify(loss)).toBe(false);
        }
    });

    it('no, when it is another document', () => {
        expect(recoveredWhole({ ...nothingLost, cause: 'session-restore' })).toBe(false);
    });
});

describe('the offer of a document that was only downloaded', () => {
    const info: PreviousSessionInfo = {
        id: 'a',
        archivedAt: 100,
        lastEditAt: 50,
        commandCount: 3,
        replaced: true,
    };
    const say = (list: PreviousSessionInfo[]) =>
        previousSessionNotice(list, { formatTime: (ms) => `t${ms}` })[0]!;

    it('says why it is offered, and does not call it unsaved', () => {
        const notice = say([info]);
        expect(notice.detail).toContain('last edit around t50');
        expect(notice.detail).toContain('If that download was cancelled');
        expect(notice.detail).not.toContain('unsaved');
    });

    it('among others is one of them', () => {
        const { replaced: _, ...unsaved } = { ...info, id: 'b' };
        expect(say([info, unsaved]).detail).toContain('2 earlier documents');
    });
});
