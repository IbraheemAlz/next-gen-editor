/* Issues #445 / #446 - a password lives in the page's memory: the log only names
 * it, and a replay gets it back as long as the page still knows it. */
import { describe, expect, it } from 'vitest';
import type { LoggedCommand, RecoveryCandidate } from './event-log';
import {
    KnownPasswords,
    passwordIdNow,
    passwordOf,
    recoveredPasswordId,
    withPasswords,
} from './file-passwords';
import type { Command } from './types';

const open = (password?: string): Command => ({
    type: 'OPEN_DOCUMENT',
    bytes: new Uint8Array([1]),
    format: 'docx',
    name: undefined,
    ...(password === undefined ? {} : { password }),
});
const insert: Command = { type: 'INSERT_TEXT', text: 'a' } as Command;

const base = (seq: number, more: Partial<RecoveryCandidate> = {}): RecoveryCandidate => ({
    seq,
    snapshot: new Uint8Array(seq === 0 ? [] : [seq]),
    ...more,
});

describe('passwordOf', () => {
    it('is what an open or a new password brings, and nothing for an empty one', () => {
        expect(passwordOf(open('one'))).toBe('one');
        expect(passwordOf({ type: 'SET_DOCUMENT_PASSWORD', password: 'two' })).toBe('two');
        expect(passwordOf(open())).toBeUndefined();
        expect(passwordOf(open(''))).toBeUndefined();
        expect(passwordOf({ type: 'SET_DOCUMENT_PASSWORD' })).toBeUndefined();
        expect(passwordOf(insert)).toBeUndefined();
    });
});

describe('KnownPasswords', () => {
    it('keeps each one under an id of its own, until it is refused', () => {
        const known = new KnownPasswords();
        const first = known.sent(open('one'))!;
        const second = known.sent({ type: 'SET_DOCUMENT_PASSWORD', password: 'one' })!;
        expect(first).not.toBe(second);
        expect(known.sent(insert)).toBeUndefined();
        expect([...known.all()]).toEqual([
            [first, 'one'],
            [second, 'one'],
        ]);
        known.refused(first);
        expect([...known.all().keys()]).toEqual([second]);
    });
});

describe('passwordIdNow', () => {
    it('follows the document, not the commands', () => {
        /* An ordinary command leaves it. */
        expect(passwordIdNow('a', 'Set', undefined)).toBe('a');
        /* Another password, another document with one. */
        expect(passwordIdNow('a', 'Set', 'b')).toBe('b');
        /* Removed, or a document without one: also when the open brought a
         * password that the file did not need. */
        expect(passwordIdNow('a', 'None', undefined)).toBeUndefined();
        expect(passwordIdNow('a', 'None', 'b')).toBeUndefined();
        /* A replay that no longer knows it still says which one it was. */
        expect(passwordIdNow('a', 'Forgotten', undefined)).toBe('a');
    });
});

describe('withPasswords', () => {
    const rows: LoggedCommand[] = [
        { seq: 1, cmd: insert },
        { seq: 2, cmd: open(), passwordId: 'a' },
        { seq: 3, cmd: insert },
        { seq: 4, cmd: { type: 'SET_DOCUMENT_PASSWORD', withheld: true }, passwordId: 'b' },
    ];

    it('gives every row the password the page still knows', () => {
        const known = new Map([
            ['a', 'one'],
            ['b', 'two'],
        ]);
        const log = withPasswords({ candidates: [base(3), base(0)], commands: rows }, known);
        expect(log.commands.map((r) => r.cmd)).toEqual([
            insert,
            open('one'),
            insert,
            { type: 'SET_DOCUMENT_PASSWORD', password: 'two' },
        ]);
        expect(log.candidates).toEqual([base(3), base(0)]);
        /* The log itself stays without them. */
        expect(JSON.stringify(rows)).not.toContain('one');
    });

    it('after a reload: what was typed into the protected document never lands in another one', () => {
        const log = withPasswords(
            { candidates: [base(3), base(1), base(0)], commands: rows },
            new Map(),
        );
        /* The snapshot behind the open holds the document and keeps its tail;
         * a base in front of it cannot open the file any more. */
        expect(log.candidates.map((c) => c.tailComplete)).toEqual([undefined, false, false]);
        /* The row still says that there is a password, so a save asks for it. */
        expect(log.commands[3]!.cmd).toEqual({ type: 'SET_DOCUMENT_PASSWORD', withheld: true });
        expect(withPasswords(log, undefined).commands).toEqual(log.commands);
    });

    it('leaves a log without passwords alone', () => {
        const commands = [{ seq: 1, cmd: open() }];
        const log = withPasswords({ candidates: [base(0)], commands }, new Map([['a', 'one']]));
        expect(log).toEqual({ candidates: [base(0)], commands });
    });
});

describe('recoveredPasswordId', () => {
    const rows: LoggedCommand[] = [
        { seq: 5, cmd: open(), passwordId: 'b' },
        { seq: 6, cmd: insert },
    ];

    it('is the last one replayed, else the one of the snapshot', () => {
        expect(recoveredPasswordId(base(4, { passwordId: 'a' }), rows)).toBe('b');
        expect(recoveredPasswordId(base(5, { passwordId: 'a' }), rows)).toBe('a');
        expect(recoveredPasswordId(base(5), rows)).toBeUndefined();
    });

    it('is the one of the snapshot when the tail is not replayed', () => {
        const alone = base(4, { passwordId: 'a', tailComplete: false });
        expect(recoveredPasswordId(alone, rows)).toBe('a');
    });
});
