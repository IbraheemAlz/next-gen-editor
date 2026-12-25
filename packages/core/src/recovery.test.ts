/* Issue #332 - `recoveryNotices()` and friends (#315 / #333 / #388 / #390)
 * for every `RecoveryReport` shape the engine client can produce. Pure
 * functions: no engine, no DOM. */
import { describe, expect, it } from 'vitest';
import {
    checkpointNotices,
    openElsewhereNotice,
    previousSessionNotice,
    recoveryDegraded,
    rendererNotice,
    recoveredWhole,
    recoveryNotices,
} from './recovery';
import type { PreviousSessionInfo, RecoveryReport } from './types';

/** A recovery that lost nothing. */
const clean: RecoveryReport = {
    restored: true,
    appliedCommands: 0,
    renderer: 'canvas2d',
    rendererDowngrade: undefined,
    rendererDowngraded: false,
    snapshotFallbacks: 0,
    logTruncated: false,
    packageFallbacks: 0,
    packageLost: false,
    pinnedBase: false,
    tailDropped: false,
    baseSnapshotAt: undefined,
};
const report = (o: Partial<RecoveryReport>): RecoveryReport => ({ ...clean, ...o });
const kinds = (r: RecoveryReport | undefined): string[] =>
    recoveryNotices(r, { formatTime: () => 'T' }).map((n) => n.kind);
const fmt = { formatTime: (ms: number): string => `t${ms}` };

describe('recoveryNotices (#315)', () => {
    it('is silent for no recovery and for a recovery that lost nothing', () => {
        expect(recoveryNotices(undefined)).toEqual([]);
        expect(recoveryNotices(clean)).toEqual([]);
        expect(recoveryDegraded(undefined)).toBe(false);
        expect(recoveryDegraded(clean)).toBe(false);
    });

    it('stays silent when only the harmless counters moved', () => {
        // a fallback to an older snapshot that replayed its full tail, a
        // package fallback that found its package, a pinned base WITH its tail
        const r = report({
            snapshotFallbacks: 2,
            packageFallbacks: 1,
            pinnedBase: true,
            appliedCommands: 40,
            baseSnapshotAt: 1,
            cause: 'engine-reload',
            journalGap: 0,
        });
        expect(recoveryNotices(r)).toEqual([]);
        expect(recoveryDegraded(r)).toBe(false);
    });

    it('session-kept (#646): a previous unsaved session reopened in place says so, first', () => {
        const r = report({ cause: 'session-kept', packageLost: true });
        const [n, ...rest] = recoveryNotices(r);
        expect(n).toMatchObject({ kind: 'session-kept', title: 'Your unsaved changes were reopened' });
        expect(n!.detail).toMatch(/could not set them aside/);
        expect(rest.map((x) => x.kind)).toEqual(['package-lost']);
        expect(recoveryDegraded(report({ cause: 'session-kept' }))).toBe(true);
        /* Every other cause adds nothing on its own. */
        for (const cause of ['trap', 'renderer-retry', 'engine-reload', 'page-reload', 'session-restore'] as const) {
            expect(kinds(report({ cause }))).toEqual([]);
        }
    });

    it('log-truncated: the document is gone', () => {
        const [n, ...rest] = recoveryNotices(report({ restored: false, logTruncated: true }));
        expect(rest).toEqual([]);
        expect(n).toMatchObject({ kind: 'log-truncated' });
        expect(n?.title).toMatch(/could not be recovered/);
        expect(n?.action).toMatch(/last saved/);
    });

    it('tail-dropped: names the snapshot time when known, hedges when not', () => {
        const withTime = recoveryNotices(report({ tailDropped: true, baseSnapshotAt: 1234 }), fmt);
        expect(withTime).toHaveLength(1);
        expect(withTime[0]?.kind).toBe('tail-dropped');
        expect(withTime[0]?.title).toBe('Recovered an earlier version of your document');
        expect(withTime[0]?.detail).toContain('changes made after that were lost');
        expect(withTime[0]?.detail).toContain('as it was at t1234');
        const noTime = recoveryNotices(report({ tailDropped: true }), fmt);
        expect(noTime[0]?.detail).toContain('as it was at an earlier recovery point');
    });

    it('package-lost: points at Save As', () => {
        const [n] = recoveryNotices(report({ packageLost: true }));
        expect(n).toMatchObject({ kind: 'package-lost' });
        expect(n?.title).toBe('Parts of the original file could not be restored');
        expect(n?.action).toMatch(/Save As/);
    });

    it('journal-gap: only for a positive count, pluralised', () => {
        expect(kinds(report({ journalGap: 0 }))).toEqual([]);
        const one = recoveryNotices(report({ journalGap: 1 }));
        expect(one[0]?.kind).toBe('journal-gap');
        expect(one[0]?.detail).toContain('1 recent change ');
        const many = recoveryNotices(report({ journalGap: 3 }));
        expect(many[0]?.detail).toContain('3 recent changes ');
    });

    it('change-lost (#98): only for a positive count, pluralised', () => {
        expect(kinds(report({ lostCommands: 0, rescuedCommands: 12 }))).toEqual([]);
        const [one] = recoveryNotices(report({ lostCommands: 1 }));
        expect(one).toMatchObject({ kind: 'change-lost', title: 'Your last change was lost' });
        expect(one?.detail).toContain('before it had made it, ');
        const [many] = recoveryNotices(report({ lostCommands: 3 }));
        expect(many?.title).toBe('Your last 3 changes were lost');
    });

    it('change-lost (#1370): a page that went is no crash', () => {
        const detail = (cause: NonNullable<RecoveryReport['cause']>) =>
            recoveryNotices(report({ lostCommands: 1, cause })).find((n) => n.kind === 'change-lost')
                ?.detail;
        for (const cause of ['page-reload', 'session-restore', 'session-kept'] as const) {
            expect(detail(cause)).toMatch(/^The page was closed or reloaded before /);
        }
        for (const cause of ['trap', 'engine-reload'] as const) {
            expect(detail(cause)).toMatch(/^The editor crashed before /);
        }
    });

    it('bounds-repaired (#503): only for a positive count, pluralised, says what was clamped', () => {
        expect(kinds(report({ boundsRepaired: 0 }))).toEqual([]);
        const one = recoveryNotices(report({ boundsRepaired: 1 }));
        expect(one).toHaveLength(1);
        expect(one[0]?.kind).toBe('bounds-repaired');
        expect(one[0]?.detail).toContain('1 value outside Word’s limits was clamped');
        const many = recoveryNotices(report({ boundsRepaired: 7 }));
        expect(many[0]?.detail).toContain('7 values outside Word’s limits were clamped');
        expect(many[0]?.detail).toContain('1638 pt');
        expect(many[0]?.detail).toContain('22 in');
        /* Issue #686 - the count also covers offsets the restore repaired. */
        expect(many[0]?.detail).toContain('pointed outside their text');
        expect(many[0]?.action).not.toBe('');
    });

    it('commands-refused (#503): only for a positive count, pluralised', () => {
        expect(kinds(report({ refusedCommands: 0 }))).toEqual([]);
        const one = recoveryNotices(report({ refusedCommands: 1 }));
        expect(one[0]?.kind).toBe('commands-refused');
        expect(one[0]?.title).toBe('Some edits could not be replayed');
        expect(one[0]?.detail).toContain('1 logged edit outside Word’s limits was skipped');
        const many = recoveryNotices(report({ refusedCommands: 2 }));
        expect(many[0]?.detail).toContain('2 logged edits outside Word’s limits were skipped');
    });

    it('layout-dependent (#708): only for a positive count, pluralised', () => {
        expect(kinds(report({ layoutDependentCommands: 0 }))).toEqual([]);
        const one = recoveryNotices(report({ layoutDependentCommands: 1 }));
        expect(one[0]?.kind).toBe('layout-dependent');
        expect(one[0]?.title).toBe('Some edits may have been restored differently');
        expect(one[0]?.detail).toContain('1 logged edit depends on the page layout');
        expect(one[0]?.action).toContain('F9');
        const many = recoveryNotices(report({ layoutDependentCommands: 3 }));
        expect(many[0]?.detail).toContain('3 logged edits depend on the page layout');
    });

    it('skipped commands (#712) lost nothing: no notice', () => {
        expect(kinds(report({ skippedCommands: 4 }))).toEqual([]);
        expect(recoveryDegraded(report({ skippedCommands: 4 }))).toBe(false);
    });

    it('renderer-downgrade needs BOTH the flag and the descriptor', () => {
        const downgrade = {
            from: 'vello',
            to: 'canvas2d',
            reason: 'CRASH_LOOP' as const,
            consecutive_traps: 2,
        };
        // a later recovery re-sends the downgrade but did not trip it
        expect(kinds(report({ rendererDowngrade: downgrade }))).toEqual([]);
        expect(kinds(report({ rendererDowngraded: true }))).toEqual([]);
        const [n] = recoveryNotices(report({ rendererDowngraded: true, rendererDowngrade: downgrade }));
        expect(n?.kind).toBe('renderer-downgrade');
        /* Issue #271 - a tab that died counts, too: "failed", not "crashed". */
        expect(n?.detail).toContain('vello renderer failed 2 times');
        expect(n?.detail).toContain('draws with canvas2d');
        expect(n?.detail).toContain('Your document is intact');
    });

    /* Issue #331 */
    it('says when the GPU renderer was asked for and cannot be had', () => {
        expect(kinds(report({ rendererUnavailable: false }))).toEqual([]);
        const [n] = recoveryNotices(report({ rendererUnavailable: true, renderer: 'canvas2d' }));
        expect(n?.kind).toBe('renderer-unavailable');
        expect(n?.detail).toContain('no graphics adapter');
        expect(n?.detail).toContain('drawing with canvas2d');
    });

    it('says when a start was moved to the plain renderer, and only then', () => {
        const downgrade = {
            from: 'vello',
            to: 'canvas2d',
            reason: 'CRASH_LOOP' as const,
            consecutive_traps: 3,
        };
        expect(rendererNotice({ chosen: 'vello' }, downgrade), 'said by the recovery').toEqual([]);
        expect(rendererNotice({ chosen: 'vello', fallback: 'no-adapter' }, undefined)).toEqual([]);
        const [n] = rendererNotice({ chosen: 'vello', fallback: 'failed-before' }, downgrade);
        expect(n?.kind).toBe('renderer-downgrade');
        expect(n?.title).toBe('Running on the compatibility renderer');
        expect(n?.detail).toContain('had failed 3 times in a row');
        expect(n?.detail).toContain('started with canvas2d');
    });

    it('typed-elsewhere (#1464): says where it stands, and that nothing is lost by it', () => {
        const said = (typedElsewhere: 'click' | 'move'): string | undefined => {
            const [n, ...rest] = recoveryNotices(report({ typedElsewhere }));
            expect(rest).toEqual([]);
            expect(n?.kind).toBe('typed-elsewhere');
            return n?.detail;
        };
        expect(said('click')).toContain('where the cursor was before that click');
        expect(said('move')).not.toContain('click');
        /* So Save may go on writing into the same file (#895). */
        expect(recoveredWhole(report({ typedElsewhere: 'click' }))).toBe(true);
        expect(recoveredWhole(report({ typedElsewhere: 'click', lostCommands: 1 }))).toBe(false);
    });

    it('orders by severity when several apply, and every notice is complete', () => {
        const all = recoveryNotices(
            report({
                logTruncated: true,
                tailDropped: true,
                packageLost: true,
                journalGap: 2,
                lostCommands: 1,
                typedElsewhere: 'click',
                refusedCommands: 1,
                layoutDependentCommands: 2,
                boundsRepaired: 4,
                rendererDowngraded: true,
                rendererDowngrade: {
                    from: 'vello',
                    to: 'canvas2d',
                    reason: 'CRASH_LOOP',
                    consecutive_traps: 3,
                },
            }),
            fmt,
        );
        expect(all.map((n) => n.kind)).toEqual([
            'log-truncated',
            'tail-dropped',
            'package-lost',
            'journal-gap',
            'change-lost',
            'typed-elsewhere',
            'commands-refused',
            'layout-dependent',
            'bounds-repaired',
            'renderer-downgrade',
        ]);
        for (const n of all) {
            expect(n.title).not.toBe('');
            expect(n.detail).not.toBe('');
            expect(n.action).not.toBe('');
        }
        expect(recoveryDegraded(report({ logTruncated: true }))).toBe(true);
    });

    it.each([
        ['logTruncated', { logTruncated: true }],
        ['tailDropped', { tailDropped: true }],
        ['packageLost', { packageLost: true }],
        ['journalGap', { journalGap: 1 }],
        ['lostCommands', { lostCommands: 1 }],
        ['typedElsewhere', { typedElsewhere: 'move' }],
        ['boundsRepaired', { boundsRepaired: 1 }],
        ['refusedCommands', { refusedCommands: 1 }],
        ['layoutDependentCommands', { layoutDependentCommands: 1 }],
    ] as const)('%s alone yields exactly one notice and counts as degraded', (_name, o) => {
        expect(recoveryNotices(report(o))).toHaveLength(1);
        expect(recoveryDegraded(report(o))).toBe(true);
    });

    it('uses a locale time by default without throwing', () => {
        const [n] = recoveryNotices(report({ tailDropped: true, baseSnapshotAt: Date.UTC(2026, 0, 1) }));
        expect(n?.detail).toMatch(/as it was at \S+/);
    });
});

describe('checkpointNotices (#333 / #390)', () => {
    it('is silent while checkpoints and the journal are fine', () => {
        expect(checkpointNotices(false)).toEqual([]);
        expect(checkpointNotices(false, false)).toEqual([]);
    });

    it('checkpoint-failing', () => {
        const [n, ...rest] = checkpointNotices(true);
        expect(rest).toEqual([]);
        expect(n?.kind).toBe('checkpoint-failing');
        expect(n?.title).toBe('Changes are not being checkpointed');
        expect(n?.action).toMatch(/Save/);
    });

    it('a failing journal is the worse case and wins over a failing checkpoint', () => {
        for (const checkpointFailing of [true, false]) {
            const ns = checkpointNotices(checkpointFailing, true);
            expect(ns.map((n) => n.kind)).toEqual(['journal-failing']);
        }
    });
});

describe('previousSessionNotice (#388)', () => {
    const info = (o: Partial<PreviousSessionInfo>): PreviousSessionInfo => ({
        id: 'a-1',
        archivedAt: 100,
        lastEditAt: 50,
        commandCount: 3,
        ...o,
    });

    it('is silent without a waiting session', () => {
        expect(previousSessionNotice(undefined)).toEqual([]);
    });

    it('offers recovery, citing the last edit time', () => {
        const [n] = previousSessionNotice(info({}), fmt);
        expect(n?.kind).toBe('previous-session');
        expect(n?.detail).toContain('last edit around t50');
    });

    it('falls back to the archive time when the last edit is unknown', () => {
        const [n] = previousSessionNotice(info({ lastEditAt: undefined }), fmt);
        expect(n?.detail).toContain('last edit around t100');
    });

    it('says how many older ones wait for a decision (#443)', () => {
        const detail = (waiting?: number) =>
            previousSessionNotice([info(waiting ? { waiting } : {}), info({})], fmt)[0]?.detail;
        expect(detail()).not.toContain('kept, too');
        expect(detail(1)).toContain(' An older one is kept, too, and offered when you have decided');
        expect(detail(4)).toContain(' 4 older ones are kept, too, ');
    });

    it('says how many older ones are gone, when any is (#653)', () => {
        const detail = (...gaveWay: number[]) =>
            previousSessionNotice(gaveWay.map((n) => info({ gaveWay: n })), fmt)[0]?.detail;
        expect(detail(0, 0, 0)).toBe('3 earlier documents were kept aside (the newest: last edit around t50).');
        expect(detail(1, 0, 0)).toContain(' An older one is gone: only the latest are kept.');
        expect(detail(1, 1, 0)).toContain(' 2 older ones are gone: only the latest are kept.');
    });
});

describe('openElsewhereNotice (#1058)', () => {
    it('names the file that another tab has open too', () => {
        expect(openElsewhereNotice(undefined)).toEqual([]);
        const [n] = openElsewhereNotice('Report.docx');
        expect(n?.kind).toBe('open-elsewhere');
        expect(n?.title).toBe('“Report.docx” is also open in another tab.');
    });
});
